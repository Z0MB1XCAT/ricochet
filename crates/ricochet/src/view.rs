//! The window: its tabs, what is drawn in it, and what keys and the mouse do.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ricochet_core::alacritty::event::{Event as TermEvent, WindowSize};
use ricochet_core::alacritty::grid::{Dimensions, Scroll};
use ricochet_core::alacritty::index::{Column, Point, Side};
use ricochet_core::alacritty::selection::{Selection, SelectionType};
use ricochet_core::alacritty::term::{ClipboardType, TermMode, viewport_to_point};
use ricochet_core::alacritty::vte::ansi::Rgb;
use ricochet_core::{
    Backend, CursorKind, Link, Mode, Running, Search, Seek, ShellKind, Size, Tab, TabOptions,
    find_conpty, find_scripts, link_at,
};
use ricochet_platform::{Handoff, MenuItem};
use ricochet_render::{Device, Fonts, Frame, Metrics, Renderer};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::windows::{Color, IconExtWindows, WindowExtWindows};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{CursorIcon, Fullscreen, Icon, Window};

use crate::config::{Config, Store};
use crate::screen::Theme;
use crate::themes::PRESETS;
use crate::ui::{self, Label, Layout, Target};
use crate::{AnyError, Wake, keys, screen};

/// How often text is fitted again while the window is resized.
const REFIT: Duration = Duration::from_millis(50);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// The exit code of a program stopped with Ctrl+C.
const INTERRUPTED: u32 = 0xc000_013a;

/// What the first tab shows.
pub enum Start {
    /// `None` is the shell from the settings.
    Shell(Option<ShellKind>),
    Program(OsString),
    Handoff(Handoff),
}

/// A setting to change: section, name and new value, or none to remove it.
type Change = (Option<&'static str>, &'static str, Option<toml_edit::Value>);

/// What an item in the menu does.
#[derive(Clone, Copy)]
enum Action {
    NewTab(ShellKind),
    Find,
    ToggleAuto,
    Settings,
    Theme(&'static str),
    /// An index into the list shown.
    Font(usize),
    Points(f32),
    Cursor(&'static str),
    Padding(u8),
    /// The name and current value of a colour.
    Color(&'static str, u32),
}

struct Pane {
    id: u64,
    tab: Tab,
    size: Size,
    title: String,
    /// What the tab is called.
    label: String,
    wake_pending: Arc<AtomicBool>,
    /// Kept open after the program failed, so its last words can be read.
    ended: bool,
}

impl Pane {
    /// Names the tab after what runs in it, or the folder it is in.
    fn relabel(&mut self) {
        let shell = self.tab.shell();
        let title = match self.title.split_once(".exe - ") {
            // CMD puts the command behind its own path.
            Some((_, command)) => command,
            None if self.title.to_lowercase().ends_with(".exe") => "",
            None => &self.title,
        };
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if shell == ShellKind::Other {
            let file = self.title.rsplit('\\').next().unwrap_or_default();
            let name = if title.is_empty() { file.trim_end_matches(".exe") } else { &title };
            self.label = if name.is_empty() { shell.name().into() } else { name.into() };
            return;
        }
        let folder = self
            .tab
            .session()
            .cwd()
            .map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned());
        // At a prompt, titles are left over or only repeat the folder.
        let detail = if self.tab.is_busy() && !title.is_empty() && title != "Windows PowerShell" {
            Some(title)
        } else {
            folder
        };
        self.label = match detail {
            Some(detail) => format!("{}  {detail}", shell.name()),
            None => shell.name().into(),
        };
    }
}

pub struct View {
    // Before `window`, which it draws into. `None` until the driver has loaded.
    renderer: Option<Renderer>,
    metrics: Metrics,
    /// Never empty until the window closes.
    tabs: Vec<Pane>,
    active: usize,
    next_id: u64,
    window: Window,
    proxy: EventLoopProxy<Wake>,
    backend: Arc<Backend>,
    scripts: PathBuf,
    config: Config,
    store: Store,
    clipboard: Option<arboard::Clipboard>,
    frame: Frame,
    size: Size,
    focused: bool,
    modifiers: ModifiersState,
    mouse: PhysicalPosition<f64>,
    mouse_inside: bool,
    hover: Target,
    search: Option<Search>,
    /// Where the scrollbar was grabbed.
    dragging: Option<f32>,
    /// The link under the mouse, underlined.
    link: Option<Link>,
    /// The button held down, for dragging.
    held: Option<MouseButton>,
    last_click: Option<(Instant, Point<usize>)>,
    clicks: u8,
    wheel: f64,
    closed: bool,
    last_fit: Instant,
    last_resize: Instant,
    /// Whether `settle` will be called.
    settling: bool,
}

impl View {
    pub fn new(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<Wake>,
        start: Start,
        cwd: Option<PathBuf>,
    ) -> Result<Self, AnyError> {
        let mut store = Store::open();
        let (config, mistake) = match store.changed() {
            Some(Err(mistake)) => (Config::default(), Some(mistake)),
            Some(Ok(config)) => (config, None),
            None => (Config::default(), None),
        };
        let window = event_loop.create_window(
            Window::default_attributes()
                .with_title("Ricochet")
                .with_theme(Some(winit::window::Theme::Dark))
                .with_min_inner_size(LogicalSize::new(360.0, 160.0))
                .with_inner_size(LogicalSize::new(1000.0, 650.0)),
        )?;
        // Each place gets the icon drawn for its size, instead of a shrunken one.
        let icon = |size: f64| {
            let size = (size * window.scale_factor()).round() as u32;
            Icon::from_resource(1, Some(PhysicalSize::new(size, size))).ok()
        };
        window.set_window_icon(icon(16.0));
        window.set_taskbar_icon(icon(32.0));
        window.set_ime_allowed(true);
        let metrics = fonts(&window, &config)?.metrics();
        let size = grid_size(metrics, window.inner_size());
        let scripts = find_scripts()
            .ok_or("The `shell` folder is missing. It should be next to ricochet.exe.")?;
        let backend = Backend::load(find_conpty().as_deref())?;
        let focused = window.has_focus();
        let mut view = Self {
            renderer: None,
            metrics,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            window,
            proxy,
            backend,
            scripts,
            config,
            store,
            clipboard: arboard::Clipboard::new().ok(),
            frame: Frame::default(),
            size,
            focused,
            modifiers: ModifiersState::empty(),
            mouse: PhysicalPosition::default(),
            mouse_inside: false,
            hover: Target::Grid,
            search: None,
            dragging: None,
            link: None,
            held: None,
            last_click: None,
            clicks: 0,
            wheel: 0.0,
            closed: false,
            last_fit: Instant::now(),
            last_resize: Instant::now(),
            settling: false,
        };
        view.paint_title_bar();
        if matches!(start, Start::Handoff(_)) {
            view.window.focus_window();
        }
        view.add_tab(start, cwd)?;
        if let Some(mistake) = mistake {
            view.report(&format!(
                "The settings have a mistake, so the defaults are in use.\n\n{mistake}"
            ));
        }
        Ok(view)
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn start_drawing(&mut self, device: Device) -> Result<(), AnyError> {
        let size = self.window.inner_size();
        let fonts = fonts(&self.window, &self.config)?;
        let hwnd = hwnd(&self.window)?;
        let proxy = self.proxy.clone();
        self.renderer =
            Some(Renderer::new(device, hwnd, size.width, size.height, fonts, move || {
                drop(proxy.send_event(Wake::Frame));
            })?);
        self.draw_now()
    }

    fn layout(&self) -> Layout {
        let window = self.window.inner_size();
        let session = self.tab().session();
        let grid = session.term().grid();
        Layout {
            scale: self.window.scale_factor() as f32,
            width: window.width as f32,
            height: window.height as f32,
            tabs: self.tabs.len(),
            active: self.active,
            search: self.search.is_some(),
            scroll: ui::Scroll {
                offset: grid.display_offset(),
                history: grid.history_size(),
                rows: grid.screen_lines(),
            },
        }
    }

    /// Draws now, or as soon as the display can take another frame.
    pub fn draw(&mut self) -> Result<(), AnyError> {
        let may_draw = self.renderer.as_mut().is_some_and(Renderer::may_draw);
        if may_draw { self.draw_now() } else { Ok(()) }
    }

    /// The display can take the frame that `draw` put off.
    pub fn frame_ready(&mut self) -> Result<(), AnyError> {
        if let Some(renderer) = &mut self.renderer {
            renderer.ready();
        }
        self.draw_now()
    }

    /// Draws without waiting for a turn, for when the window itself changes.
    fn draw_now(&mut self) -> Result<(), AnyError> {
        if self.renderer.is_none() || self.tabs.is_empty() {
            return Ok(());
        }
        let theme = self.config.theme;
        {
            let tab = &self.tabs[self.active].tab;
            let session = tab.session();
            let term = session.term();
            let frame = &mut self.frame;
            screen::capture(term, &theme, theme.shell(tab.shell()), self.focused, frame);
            if let Some(search) = &mut self.search {
                let current = term.selection.as_ref().and_then(|s| s.to_range(term));
                for found in search.visible(term) {
                    let range = (*found.start(), *found.end());
                    let is_current = current.is_some_and(|c| (c.start, c.end) == range);
                    screen::restyle(term, range, frame, |cell| {
                        if is_current {
                            (cell.fg, cell.bg) = (theme.background, theme.palette[11]);
                        } else {
                            cell.bg = screen::mix(theme.background, theme.palette[3], 0.4);
                        }
                    });
                }
            }
            // Looked up for every frame, since the text under the mouse can move.
            let cell = cell_at(self.metrics, self.size, self.mouse).0;
            let point = viewport_to_point(term.grid().display_offset(), cell);
            let over_text = self.mouse_inside && self.hover == Target::Grid;
            self.link = over_text.then(|| link_at(term, point)).flatten();
            if let Some(link) = &self.link {
                screen::restyle(term, (link.start, link.end), frame, |cell| {
                    cell.style.underline = true;
                });
            }
        }
        let layout = self.layout();
        let labels: Vec<_> = self
            .tabs
            .iter()
            .map(|p| Label {
                text: &p.label,
                symbol: symbol(p.tab.shell()),
                color: theme.shell(p.tab.shell()),
            })
            .collect();
        self.frame.shapes.clear();
        let search = self.search.as_ref().map(|s| (s.text(), s.status()));
        layout.draw(&theme, &labels, search, self.hover, &mut self.frame.shapes);

        let Some(renderer) = &mut self.renderer else { return Ok(()) };
        if renderer.draw(&self.frame).is_err() {
            // The graphics device went away, as after a driver update. The old
            // renderer must go before the window can have a new one.
            self.renderer = None;
            return self.start_drawing(Device::new()?);
        }
        Ok(())
    }

    pub fn handle(&mut self, event: WindowEvent) -> Result<(), AnyError> {
        match event {
            WindowEvent::CloseRequested => self.close_window(),
            WindowEvent::RedrawRequested => self.draw()?,
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                self.resized(false)?;
            }
            WindowEvent::ScaleFactorChanged { .. } => self.load_font()?,
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.report_focus(focused);
                if focused {
                    self.reload_settings()?;
                }
                self.draw()?;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.show_pointer();
            }
            WindowEvent::CursorLeft { .. } => {
                self.mouse_inside = false;
                let hover = std::mem::take(&mut self.hover);
                if self.link.is_some() || hover != Target::Grid {
                    self.draw()?;
                }
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. }
                if event.state == ElementState::Pressed =>
            {
                self.key(&event)?;
            }
            WindowEvent::Ime(ime) => {
                match ime {
                    Ime::Preedit(text, _) => {
                        self.frame.preedit = text;
                        self.place_ime();
                    }
                    Ime::Commit(text) => {
                        self.frame.preedit.clear();
                        match &self.search {
                            Some(search) => self.find(&(search.text().to_owned() + &text)),
                            None => self.type_text(&text),
                        }
                    }
                    Ime::Enabled | Ime::Disabled => self.frame.preedit.clear(),
                }
                self.draw()?;
            }
            WindowEvent::CursorMoved { position, .. } => self.mouse_moved(position)?,
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(button, state)?,
            WindowEvent::MouseWheel { delta, .. } => self.mouse_wheel(delta)?,
            _ => {}
        }
        Ok(())
    }

    // --- Tabs ---

    fn tab(&self) -> &Tab {
        &self.tabs[self.active].tab
    }

    fn add_tab(&mut self, start: Start, cwd: Option<PathBuf>) -> Result<(), AnyError> {
        self.next_id += 1;
        let id = self.next_id;
        let wake_pending = Arc::new(AtomicBool::new(false));
        let (pending, proxy) = (wake_pending.clone(), self.proxy.clone());
        let wake = move || {
            // One event covers any amount of output until it is handled.
            if !pending.swap(true, Ordering::AcqRel) {
                let _ = proxy.send_event(Wake::Output(id));
            }
        };
        let mut title = String::new();
        let (shell, program) = match start {
            Start::Shell(shell) => (shell.unwrap_or(self.config.shell), None),
            Start::Program(line) => (ShellKind::Other, Some(line)),
            Start::Handoff(handoff) => {
                title = handoff.title.unwrap_or_default();
                let running = Running {
                    input: handoff.input,
                    output: handoff.output,
                    signal: handoff.signal,
                    reference: handoff.reference,
                    server: handoff.server,
                    client: handoff.client,
                };
                let lines = self.config.scrollback;
                let tab = Tab::attach(&self.backend, running, self.size, lines, wake)?;
                return self.show_new(id, tab, title, wake_pending);
            }
        };
        if let Some(program) = &program {
            title = program.to_string_lossy().into_owned();
        }
        let tab = Tab::spawn(
            &self.backend,
            TabOptions {
                shell,
                program,
                size: self.size,
                scrollback: self.config.scrollback,
                cwd: cwd.filter(|d| d.is_dir()),
                scripts: self.scripts.clone(),
                mode: self.config.mode,
            },
            wake,
        )?;
        self.show_new(id, tab, title, wake_pending)
    }

    fn show_new(
        &mut self,
        id: u64,
        tab: Tab,
        title: String,
        wake_pending: Arc<AtomicBool>,
    ) -> Result<(), AnyError> {
        tab.session().set_cursor(self.config.cursor);
        let label = String::new();
        let mut pane = Pane { id, tab, size: self.size, title, label, wake_pending, ended: false };
        pane.relabel();
        self.tabs.push(pane);
        self.select(self.tabs.len() - 1)
    }

    /// Opens a shell in the folder of the current tab.
    fn new_tab(&mut self, shell: Option<ShellKind>) -> Result<(), AnyError> {
        let cwd = self.tab().session().cwd().map(ToOwned::to_owned);
        if let Err(error) = self.add_tab(Start::Shell(shell), cwd) {
            self.report(&format!("The tab could not be opened.\n\n{error}"));
        }
        Ok(())
    }

    fn select(&mut self, index: usize) -> Result<(), AnyError> {
        if self.focused && index != self.active {
            self.report_focus(false);
        }
        self.search = None;
        self.held = None;
        self.dragging = None;
        self.frame.preedit.clear();
        self.active = index;
        self.report_focus(self.focused);
        self.show_title();
        self.fit()
    }

    /// Closes a tab, and the window with the last one.
    fn close_tab(&mut self, index: usize) -> Result<(), AnyError> {
        if !self.may_close(&[index]) {
            return Ok(());
        }
        self.remove_tab(index)
    }

    fn remove_tab(&mut self, index: usize) -> Result<(), AnyError> {
        if self.tabs.len() == 1 {
            self.closed = true;
            return Ok(());
        }
        let pane = self.tabs.remove(index);
        // Windows can take a moment to end what runs in it.
        std::thread::spawn(move || drop(pane));
        let active = self.active - usize::from(index < self.active);
        let active = active.min(self.tabs.len() - 1);
        self.active = active;
        self.select(active)
    }

    fn close_window(&mut self) {
        let all: Vec<_> = (0..self.tabs.len()).collect();
        self.closed = self.may_close(&all);
    }

    /// Asks first if something would be interrupted.
    fn may_close(&self, tabs: &[usize]) -> bool {
        let busy: Vec<_> = tabs
            .iter()
            .map(|&i| &self.tabs[i])
            .filter(|p| !p.ended && p.tab.is_busy())
            .map(|p| format!("    {}", p.label))
            .collect();
        if busy.is_empty() || !self.config.confirm_close {
            return true;
        }
        let what = busy.join("\n");
        self.ask(&format!("Still running:\n\n{what}\n\nClose anyway? This stops it."))
    }

    /// Handles output from a tab. The tab may be gone already.
    pub fn output(&mut self, id: u64) -> Result<(), AnyError> {
        let Some(index) = self.tabs.iter().position(|p| p.id == id) else { return Ok(()) };
        self.tabs[index].wake_pending.store(false, Ordering::Release);
        self.handle_term_events(index);
        let pane = &mut self.tabs[index];
        if pane.tab.has_exited() && !pane.ended {
            // The process can need a moment longer than its output.
            let code = pane.tab.wait(Duration::from_millis(100)).ok().flatten().unwrap_or(0);
            if pane.tab.shell() != ShellKind::Other || code == 0 || code == INTERRUPTED {
                return self.remove_tab(index);
            }
            pane.ended = true;
            let text = format!(
                "\r\n\x1b[0mThe program ended with exit code {code}. Press Enter to close.\x1b[?25l"
            );
            pane.tab.session().advance(text.as_bytes());
        }
        let before = std::mem::take(&mut pane.label);
        pane.relabel();
        let renamed = before != pane.label;
        if renamed && index == self.active {
            self.show_title();
        }
        if renamed || index == self.active { self.draw() } else { Ok(()) }
    }

    fn report_focus(&self, focused: bool) {
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.tab().reply(if focused { "\x1b[I" } else { "\x1b[O" });
        }
    }

    // --- Settings ---

    /// Applies the settings file if it was changed.
    fn reload_settings(&mut self) -> Result<(), AnyError> {
        match self.store.changed() {
            None => Ok(()),
            Some(Ok(config)) => self.apply(config),
            Some(Err(mistake)) => {
                self.report(&format!("The new settings were not applied.\n\n{mistake}"));
                Ok(())
            }
        }
    }

    fn apply(&mut self, config: Config) -> Result<(), AnyError> {
        let old = std::mem::replace(&mut self.config, config);
        if old.mode != self.config.mode {
            for pane in &mut self.tabs {
                pane.tab.set_mode(self.config.mode)?;
            }
            self.show_title();
        }
        if old.theme != self.config.theme {
            self.paint_title_bar();
        }
        if old.cursor != self.config.cursor {
            for pane in &self.tabs {
                pane.tab.session().set_cursor(self.config.cursor);
            }
        }
        if (&old.font, old.points, old.padding)
            != (&self.config.font, self.config.points, self.config.padding)
        {
            self.load_font()?;
        }
        self.draw()
    }

    fn paint_title_bar(&self) {
        let light = self.config.theme.is_light();
        let theme = if light { winit::window::Theme::Light } else { winit::window::Theme::Dark };
        self.window.set_theme(Some(theme));
        let [_, r, g, b] = ui::strip_color(&self.config.theme).to_be_bytes();
        self.window.set_title_background_color(Some(Color::from_rgb(r, g, b)));
    }

    fn set_points(&mut self, points: f32) -> Result<(), AnyError> {
        // Takes in other changes first, so that saving does not hide them.
        self.reload_settings()?;
        self.config.points = points.clamp(6.0, 48.0);
        self.store.set(Some("font"), "size", f64::from(self.config.points));
        self.load_font()
    }

    fn toggle_auto(&mut self) -> Result<(), AnyError> {
        self.reload_settings()?;
        let mode = if self.config.mode == Mode::Auto { Mode::Suggest } else { Mode::Auto };
        self.store.set(None, "smart_run", if mode == Mode::Auto { "auto" } else { "suggest" });
        self.apply(Config { mode, ..self.config.clone() })
    }

    fn open_settings(&self) {
        match self.store.ensure() {
            Ok(path) => ricochet_platform::edit_text(&path),
            Err(error) => self.report(&format!("The settings could not be opened.\n\n{error}")),
        }
    }

    fn open_menu(&mut self) -> Result<(), AnyError> {
        use MenuItem::{Separator, Submenu};
        let config = &self.config;
        let item =
            |text: &str, value| MenuItem::Action { text: text.into(), checked: false, value };
        let pick =
            |text: &str, checked, value| MenuItem::Action { text: text.into(), checked, value };
        let menu = |text: &str, items| Submenu { text: text.into(), items };

        let themes =
            PRESETS.iter().map(|p| pick(p.1, p.0 == config.theme_name, Action::Theme(p.0)));
        // Read only now, so that it costs nothing until it is wanted.
        let fonts = ricochet_render::fixed_width_fonts().unwrap_or_default();
        let font_items =
            fonts.iter().enumerate().map(|(i, f)| pick(f, *f == config.font, Action::Font(i)));
        let cursor = |text, kind, name| pick(text, config.cursor == kind, Action::Cursor(name));
        let margin =
            |text, size: u8| pick(text, config.padding == f32::from(size), Action::Padding(size));
        let customise = vec![
            menu("Theme", themes.collect()),
            menu("Font", font_items.collect()),
            menu(
                "Text size",
                vec![
                    item("Larger\tCtrl+Plus", Action::Points(config.points + 1.0)),
                    item("Smaller\tCtrl+Minus", Action::Points(config.points - 1.0)),
                    item("Normal\tCtrl+0", Action::Points(Config::default().points)),
                ],
            ),
            menu(
                "Cursor",
                vec![
                    cursor("Block", CursorKind::Block, "block"),
                    cursor("Bar", CursorKind::Bar, "bar"),
                    cursor("Underline", CursorKind::Underline, "underline"),
                ],
            ),
            menu("Margin", vec![margin("Small", 2), margin("Normal", 8), margin("Large", 20)]),
            Separator,
            item("Background colour...", Action::Color("background", config.theme.background)),
            item("Text colour...", Action::Color("foreground", config.theme.foreground)),
            item("CMD colour...", Action::Color("cmd", config.theme.shells[0])),
            item("PowerShell colour...", Action::Color("powershell", config.theme.shells[1])),
            item("Bash colour...", Action::Color("bash", config.theme.shells[2])),
        ];
        let items = [
            item("New PowerShell tab", Action::NewTab(ShellKind::PowerShell)),
            item("New CMD tab", Action::NewTab(ShellKind::Cmd)),
            item("New Bash tab", Action::NewTab(ShellKind::Bash)),
            Separator,
            item("Find\tCtrl+Shift+F", Action::Find),
            pick(
                "Run lines for other shells without asking\tCtrl+Shift+A",
                config.mode == Mode::Auto,
                Action::ToggleAuto,
            ),
            Separator,
            menu("Customise", customise),
            item("All settings\tCtrl+,", Action::Settings),
        ];
        let (x, y) = self.layout().menu_position();
        self.hover = Target::Grid;
        match ricochet_platform::show_menu(self.hwnd(), x as i32, y as i32, &items) {
            Some(Action::NewTab(shell)) => self.new_tab(Some(shell))?,
            Some(Action::Find) => self.open_search(),
            Some(Action::ToggleAuto) => self.toggle_auto()?,
            Some(Action::Settings) => self.open_settings(),
            Some(Action::Theme(name)) => self.choose_theme(name)?,
            Some(Action::Font(index)) => {
                self.customise(&[(Some("font"), "family", Some(fonts[index].as_str().into()))])?;
            }
            Some(Action::Points(points)) => self.set_points(points)?,
            Some(Action::Cursor(name)) => self.customise(&[(None, "cursor", Some(name.into()))])?,
            Some(Action::Padding(size)) => {
                self.customise(&[(None, "padding", Some(i64::from(size).into()))])?;
            }
            Some(Action::Color(key, now)) => {
                if let Some(color) = ricochet_platform::pick_color(self.hwnd(), now) {
                    let color = format!("#{color:06x}");
                    self.customise(&[(Some("colors"), key, Some(color.into()))])?;
                }
            }
            None => {}
        }
        self.draw()
    }

    /// Changes settings in the file, then applies it.
    fn customise(&mut self, changes: &[Change]) -> Result<(), AnyError> {
        for (section, key, value) in changes {
            if let Err(error) = self.store.change(*section, key, value.clone()) {
                self.report(&format!(
                    "The change could not be saved. Check the settings file for mistakes.\n\n{error}"
                ));
                return Ok(());
            }
        }
        match self.store.read() {
            Ok(config) => self.apply(config),
            Err(mistake) => {
                self.report(&format!("The new settings were not applied.\n\n{mistake}"));
                Ok(())
            }
        }
    }

    fn choose_theme(&mut self, name: &'static str) -> Result<(), AnyError> {
        let (now, old) = (self.config.theme, &self.config.theme_name);
        let untouched = Theme { shells: now.shells, ..Theme::named(old).unwrap_or_default() };
        let mut changes: Vec<Change> = vec![(None, "theme", Some(name.into()))];
        // Colours set by hand would hide most of the new theme.
        if now != untouched {
            if !self.ask("This replaces the background, text and other colours you chose yourself.")
            {
                return Ok(());
            }
            for key in ["background", "foreground", "selection", "cursor", "palette"] {
                changes.push((Some("colors"), key, None));
            }
        }
        self.customise(&changes)
    }

    fn hwnd(&self) -> isize {
        hwnd(&self.window).unwrap_or(0)
    }

    fn report(&self, text: &str) {
        ricochet_platform::show_error(self.hwnd(), text);
    }

    fn ask(&self, text: &str) -> bool {
        ricochet_platform::confirm(self.hwnd(), text)
    }

    // --- Search ---

    fn open_search(&mut self) {
        // Starts from the selected text, as editors do.
        let text = self.tab().session().term().selection_to_string().unwrap_or_default();
        let text = if text.contains('\n') || text.len() > 200 { "" } else { text.trim() };
        self.find(text);
    }

    fn find(&mut self, text: &str) {
        self.search = Some(Search::new(text));
        self.seek(Seek::Stay);
    }

    fn seek(&mut self, seek: Seek) {
        if let Some(search) = &mut self.search {
            search.seek(self.tabs[self.active].tab.session().term_mut(), seek);
        }
    }

    /// Handles a key while the search box is open. Returns whether it was used.
    fn search_key(&mut self, event: &KeyEvent) -> bool {
        let Some(search) = &self.search else { return false };
        let mods = self.modifiers;
        let mut text = search.text().to_owned();
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => self.search = None,
            Key::Named(NamedKey::Enter) if mods.shift_key() => self.seek(Seek::Newer),
            Key::Named(NamedKey::Enter | NamedKey::ArrowUp) => self.seek(Seek::Older),
            Key::Named(NamedKey::ArrowDown) => self.seek(Seek::Newer),
            Key::Named(NamedKey::Backspace) => {
                if mods.control_key() {
                    text.clear();
                }
                text.pop();
                self.find(&text);
            }
            Key::Character(c) if mods.control_key() && c.eq_ignore_ascii_case("v") => {
                let pasted = self.clipboard.as_mut().and_then(|c| c.get_text().ok());
                text.extend(pasted.iter().flat_map(|p| p.chars()).filter(|c| !c.is_control()));
                self.find(&text);
            }
            _ => {
                let typed = event.text.as_deref().unwrap_or_default();
                if typed.is_empty() || typed.chars().any(char::is_control) {
                    return false;
                }
                self.find(&(text + typed));
            }
        }
        true
    }

    // --- Layout ---

    /// Follows the size of the window. Only what cannot wait is done at once, so
    /// that the window keeps up with the mouse. `settled` does the rest.
    fn resized(&mut self, settled: bool) -> Result<(), AnyError> {
        let window = self.window.inner_size();
        if window.width == 0 || window.height == 0 {
            return Ok(());
        }
        if let Some(renderer) = &mut self.renderer
            && renderer.resize(window.width, window.height, settled).is_err()
        {
            self.renderer = None;
            return self.start_drawing(Device::new()?);
        }
        if settled || self.last_fit.elapsed() > REFIT {
            self.fit()?;
        } else {
            self.draw_now()?;
        }
        if !settled {
            self.last_resize = Instant::now();
            self.settle_later();
        }
        Ok(())
    }

    fn settle_later(&mut self) {
        if !std::mem::replace(&mut self.settling, true) {
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(REFIT);
                drop(proxy.send_event(Wake::Settle));
            });
        }
    }

    /// Catches up with a resize. Called every so often until it is over.
    pub fn settle(&mut self) -> Result<(), AnyError> {
        self.settling = false;
        if self.last_resize.elapsed() > REFIT * 3 {
            return self.resized(true);
        }
        self.settle_later();
        self.fit()
    }

    /// Fits the grid to the window.
    fn fit(&mut self) -> Result<(), AnyError> {
        self.last_fit = Instant::now();
        self.size = grid_size(self.metrics, self.window.inner_size());
        // The other tabs follow when they are shown.
        if let Some(pane) = self.tabs.get_mut(self.active)
            && (pane.size.cols, pane.size.rows) != (self.size.cols, self.size.rows)
        {
            pane.size = self.size;
            // Fails only when the console is already ending.
            let _ = pane.tab.resize(self.size);
        }
        self.draw_now()
    }

    fn load_font(&mut self) -> Result<(), AnyError> {
        let fonts = fonts(&self.window, &self.config)?;
        self.metrics = fonts.metrics();
        if let Some(renderer) = &mut self.renderer {
            renderer.set_fonts(fonts);
        }
        self.fit()
    }

    fn place_ime(&self) {
        let Some(cursor) = self.frame.cursor else { return };
        let m = self.metrics;
        self.window.set_ime_cursor_area(
            PhysicalPosition::new(
                m.padding + cursor.col as f32 * m.width,
                m.top + m.padding + cursor.row as f32 * m.height,
            ),
            PhysicalSize::new(m.width, m.height),
        );
    }

    fn mode(&self) -> TermMode {
        *self.tab().session().term().mode()
    }

    fn handle_term_events(&mut self, index: usize) {
        let events: Vec<_> = self.tabs[index].tab.events().collect();
        for event in events {
            let pane = &mut self.tabs[index];
            match event {
                TermEvent::Title(title) => {
                    pane.title = title.chars().filter(|c| !c.is_control()).take(200).collect();
                }
                // A program goes back to the title it was started with.
                TermEvent::ResetTitle if pane.tab.shell() == ShellKind::Other => {}
                TermEvent::ResetTitle => pane.title.clear(),
                TermEvent::ClipboardStore(ClipboardType::Clipboard, text) => self.copy(text),
                TermEvent::ColorRequest(index, format) => {
                    let theme = &self.config.theme;
                    let rgb = screen::rgb(index, pane.tab.session().term().colors(), theme);
                    let [_, r, g, b] = rgb.to_be_bytes();
                    pane.tab.reply(&format(Rgb { r, g, b }));
                }
                TermEvent::TextAreaSizeRequest(format) => {
                    let m = self.metrics;
                    pane.tab.reply(&format(WindowSize {
                        num_lines: pane.size.rows as u16,
                        num_cols: pane.size.cols as u16,
                        cell_width: m.width as u16,
                        cell_height: m.height as u16,
                    }));
                }
                _ => {}
            }
        }
    }

    fn show_title(&self) {
        let suffix = match self.config.mode {
            Mode::Suggest => "",
            Mode::Auto => "  [Smart Run: auto]",
            Mode::Off => "  [Smart Run: off]",
        };
        self.window.set_title(&format!("{}{suffix}", self.tabs[self.active].label));
    }

    // --- Keyboard ---

    fn key(&mut self, event: &KeyEvent) -> Result<(), AnyError> {
        let mods = self.modifiers;
        let (ctrl, shift, alt) = (mods.control_key(), mods.shift_key(), mods.alt_key());
        if self.search_key(event) {
            return self.draw();
        }
        if self.shortcut(&event.logical_key, ctrl, shift, alt)? {
            return Ok(());
        }
        if self.tabs[self.active].ended {
            if event.logical_key == Key::Named(NamedKey::Enter) {
                return self.remove_tab(self.active);
            }
            return Ok(());
        }

        // AltGr arrives as Ctrl+Alt together with the text it makes.
        let text = event.text.as_deref().filter(|t| !t.chars().any(char::is_control));
        let alt_gr = ctrl && alt && text.is_some();
        match (&event.logical_key, text) {
            (Key::Named(NamedKey::Enter), _) if mods.is_empty() => {
                self.prepare_input();
                self.tabs[self.active].tab.enter();
            }
            (Key::Named(NamedKey::Backspace), _) if !ctrl && !alt => {
                self.prepare_input();
                self.tab().backspace();
            }
            (Key::Named(NamedKey::Escape), _) => {
                self.prepare_input();
                self.tab().escape();
            }
            (_, Some(text)) if (!ctrl && !alt) || alt_gr => self.type_text(text),
            (key, _) => {
                let app_cursor = self.mode().contains(TermMode::APP_CURSOR);
                if let Some(sequence) = keys::encode(key, mods, app_cursor) {
                    self.prepare_input();
                    self.tab().key(&sequence);
                }
            }
        }
        Ok(())
    }

    /// Handles Ricochet's own shortcuts. Returns whether the key was one.
    fn shortcut(
        &mut self,
        key: &Key,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Result<bool, AnyError> {
        let letter = match key {
            Key::Character(text) => text.to_lowercase(),
            _ => String::new(),
        };
        match (letter.as_str(), key) {
            // Without a selection Ctrl+C goes to the program, as it must.
            ("c", _) if ctrl && !alt && (shift || self.has_selection()) => {
                self.copy_selection();
                self.draw()?;
            }
            ("v", _) if ctrl && !alt => self.paste(),
            ("a", _) if ctrl && shift && !alt => self.toggle_auto()?,
            ("t", _) if ctrl && shift && !alt => self.new_tab(None)?,
            ("w", _) if ctrl && shift && !alt => self.close_tab(self.active)?,
            ("f", _) if ctrl && shift && !alt => {
                self.open_search();
                self.draw()?;
            }
            (",", _) if ctrl && !shift && !alt => self.open_settings(),
            ("=" | "+", _) if ctrl && !alt => self.set_points(self.config.points + 1.0)?,
            ("-", _) if ctrl && !alt => self.set_points(self.config.points - 1.0)?,
            ("0", _) if ctrl && !alt => self.set_points(Config::default().points)?,
            (_, Key::Named(NamedKey::Tab)) if ctrl && !alt => {
                let count = self.tabs.len();
                let step = if shift { count - 1 } else { 1 };
                self.select((self.active + step) % count)?;
            }
            (_, Key::Named(NamedKey::Insert)) if shift && !ctrl && !alt => self.paste(),
            (_, Key::Named(NamedKey::PageUp)) if shift && !ctrl && !alt => {
                self.scroll(Scroll::PageUp)?
            }
            (_, Key::Named(NamedKey::PageDown)) if shift && !ctrl && !alt => {
                self.scroll(Scroll::PageDown)?
            }
            (_, Key::Named(NamedKey::F11)) if !ctrl && !shift && !alt => {
                let full = self.window.fullscreen().is_none();
                self.window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Typing clears the selection and returns to the bottom.
    fn prepare_input(&self) {
        let mut session = self.tab().session();
        let term = session.term_mut();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
    }

    fn type_text(&self, text: &str) {
        self.prepare_input();
        self.tab().type_text(text);
    }

    fn scroll(&mut self, scroll: Scroll) -> Result<(), AnyError> {
        self.tab().session().term_mut().scroll_display(scroll);
        self.draw()
    }

    // --- Clipboard ---

    fn has_selection(&self) -> bool {
        self.tab().session().term().selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    fn copy_selection(&mut self) {
        let text = {
            let mut session = self.tab().session();
            let term = session.term_mut();
            let text = term.selection_to_string();
            term.selection = None;
            text
        };
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            self.copy(text);
        }
    }

    fn copy(&mut self, text: String) {
        if let Some(clipboard) = &mut self.clipboard {
            // Another program can hold the clipboard open; losing a copy is all that happens.
            drop(clipboard.set_text(text));
        }
    }

    fn paste(&mut self) {
        let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) else { return };
        // Escape codes in a paste could end the bracketed paste early and run things.
        let text: String = text
            .replace("\r\n", "\r")
            .replace('\n', "\r")
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\r' | '\t'))
            .collect();
        if text.is_empty() {
            return;
        }
        if self.mode().contains(TermMode::BRACKETED_PASTE) {
            self.prepare_input();
            self.tab().key(&format!("\x1b[200~{text}\x1b[201~"));
            return;
        }
        let lines = text.trim_end_matches('\r').split('\r').count();
        let question = format!("Paste {lines} lines? Each line runs as soon as it is pasted.");
        if text.contains('\r') && !self.ask(&question) {
            return;
        }
        self.type_text(&text);
    }

    // --- Links ---

    fn find_link(&self) -> Option<Link> {
        let session = self.tab().session();
        let cell = self.cell_at(self.mouse).0;
        link_at(session.term(), viewport_to_point(session.term().grid().display_offset(), cell))
    }

    /// Shows a hand when a click would open the link.
    fn show_pointer(&self) {
        let hand =
            self.link.is_some() && self.modifiers.control_key() && self.hover == Target::Grid;
        self.window.set_cursor(if hand { CursorIcon::Pointer } else { CursorIcon::Default });
    }

    fn open(&self, link: &Link) {
        let question =
            format!("This link goes to a different address than it shows:\n\n{}", link.url);
        if !link.disguised || self.ask(&question) {
            ricochet_platform::open_web(&link.url);
        }
    }

    // --- Mouse ---

    /// The cell under the mouse, and which half of it.
    fn cell_at(&self, position: PhysicalPosition<f64>) -> (Point<usize>, Side) {
        cell_at(self.metrics, self.size, position)
    }

    /// Reports the mouse to a program that asked for it. Shift keeps it for us.
    fn report_mouse(&self, wanted: TermMode, button: u8, pressed: bool) -> bool {
        let mode = self.mode();
        if !mode.intersects(wanted) || self.modifiers.shift_key() {
            return false;
        }
        let button = button
            + 8 * u8::from(self.modifiers.alt_key())
            + 16 * u8::from(self.modifiers.control_key());
        let (cell, _) = self.cell_at(self.mouse);
        let (col, row) = (cell.column.0 + 1, cell.line + 1);
        if mode.contains(TermMode::SGR_MOUSE) {
            let end = if pressed { 'M' } else { 'm' };
            self.tab().reply(&format!("\x1b[<{button};{col};{row}{end}"));
        }
        true
    }

    fn mouse_button(&mut self, button: MouseButton, state: ElementState) -> Result<(), AnyError> {
        let pressed = state == ElementState::Pressed;
        if !pressed {
            self.dragging = None;
        }
        // Presses on the tabs are ours, and so is letting go after one.
        if pressed && self.held.is_none() {
            // The mouse may not have moved since a menu closed or the tabs changed.
            self.update_hover();
        }
        if pressed && self.hover != Target::Grid {
            self.held = None;
            return self.press(button);
        }
        if !pressed && self.held != Some(button) {
            return Ok(());
        }
        self.held = pressed.then_some(button);
        // Comes before programs that use the mouse, so links work in them too.
        if button == MouseButton::Left
            && pressed
            && self.modifiers.control_key()
            && let Some(link) = self.link.clone()
        {
            self.held = None;
            self.open(&link);
            return Ok(());
        }
        let Some(code) = button_code(button) else { return Ok(()) };
        if self.report_mouse(TermMode::MOUSE_MODE, code, pressed) || !pressed {
            return Ok(());
        }
        match button {
            MouseButton::Left => {
                let (cell, side) = self.cell_at(self.mouse);
                let now = Instant::now();
                let repeat =
                    self.last_click.is_some_and(|(at, p)| now - at < DOUBLE_CLICK && p == cell);
                self.clicks = if repeat { self.clicks % 3 + 1 } else { 1 };
                self.last_click = Some((now, cell));
                let kind = match self.clicks {
                    1 => SelectionType::Simple,
                    2 => SelectionType::Semantic,
                    _ => SelectionType::Lines,
                };
                let mut session = self.tab().session();
                let term = session.term_mut();
                let point = viewport_to_point(term.grid().display_offset(), cell);
                term.selection = Some(Selection::new(kind, point, side));
            }
            MouseButton::Right if self.has_selection() => self.copy_selection(),
            MouseButton::Right => self.paste(),
            _ => return Ok(()),
        }
        self.draw()
    }

    /// Handles a press on something other than the text.
    fn press(&mut self, button: MouseButton) -> Result<(), AnyError> {
        match (button, self.hover) {
            (MouseButton::Left, Target::Tab(i)) => return self.select(i),
            (MouseButton::Left, Target::CloseTab(i)) => {
                self.close_tab(i)?;
                self.update_hover();
            }
            (MouseButton::Middle, Target::Tab(i) | Target::CloseTab(i)) => {
                self.close_tab(i)?;
                self.update_hover();
            }
            (MouseButton::Left, Target::Add) => self.new_tab(None)?,
            (MouseButton::Left, Target::Menu) => return self.open_menu(),
            (MouseButton::Left, Target::Older) => self.seek(Seek::Older),
            (MouseButton::Left, Target::Newer) => self.seek(Seek::Newer),
            (MouseButton::Left, Target::CloseSearch) => {
                self.search = None;
                self.update_hover();
            }
            (MouseButton::Left, Target::Scrollbar) => {
                let y = self.mouse.y as f32;
                self.dragging = Some(self.layout().grab(y));
                return self.drag_scrollbar();
            }
            _ => return Ok(()),
        }
        if self.closed { Ok(()) } else { self.draw() }
    }

    fn drag_scrollbar(&mut self) -> Result<(), AnyError> {
        let Some(grab) = self.dragging else { return Ok(()) };
        let layout = self.layout();
        let wanted = layout.offset_at(self.mouse.y as f32, grab) as i32;
        self.scroll(Scroll::Delta(wanted - layout.scroll.offset as i32))
    }

    /// Returns whether the mouse is over something else now.
    fn update_hover(&mut self) -> bool {
        let hover = self.layout().hit(self.mouse.x as f32, self.mouse.y as f32);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    fn mouse_moved(&mut self, position: PhysicalPosition<f64>) -> Result<(), AnyError> {
        let moved = self.cell_at(position) != self.cell_at(self.mouse);
        let entered = !std::mem::replace(&mut self.mouse_inside, true);
        self.mouse = position;
        if self.dragging.is_some() {
            return self.drag_scrollbar();
        }
        // While selecting, the tabs do not react.
        if self.held.is_none() && self.update_hover() {
            self.draw()?;
            self.show_pointer();
        }
        if self.hover != Target::Grid || !moved && !entered {
            return Ok(());
        }
        let link = self.find_link();
        if link != self.link {
            self.draw()?;
            self.show_pointer();
        }
        let held = self.held.and_then(button_code);
        let wanted = match held {
            Some(_) => TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION,
            None => TermMode::MOUSE_MOTION,
        };
        if self.report_mouse(wanted, 32 + held.unwrap_or(3), true) {
            return Ok(());
        }
        if self.held == Some(MouseButton::Left) {
            let (cell, side) = self.cell_at(position);
            {
                let mut session = self.tab().session();
                let term = session.term_mut();
                let point = viewport_to_point(term.grid().display_offset(), cell);
                let Some(selection) = &mut term.selection else { return Ok(()) };
                selection.update(point, side);
            }
            self.draw()?;
        }
        Ok(())
    }

    fn mouse_wheel(&mut self, delta: MouseScrollDelta) -> Result<(), AnyError> {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y) * 3.0,
            MouseScrollDelta::PixelDelta(p) => p.y / f64::from(self.metrics.height),
        };
        let lines = self.wheel.trunc() as i32;
        self.wheel -= f64::from(lines);
        if lines == 0 {
            return Ok(());
        }
        let code = if lines > 0 { 64 } else { 65 };
        if self.report_mouse(TermMode::MOUSE_MODE, code, true) {
            return Ok(());
        }
        // Full-screen programs have no scrollback, so the wheel acts as arrow keys.
        if self.mode().contains(TermMode::ALT_SCREEN) {
            let arrow = if lines > 0 { "\x1bOA" } else { "\x1bOB" };
            self.tab().reply(&arrow.repeat(lines.unsigned_abs() as usize));
            return Ok(());
        }
        self.scroll(Scroll::Delta(lines))
    }
}

fn cell_at(m: Metrics, size: Size, position: PhysicalPosition<f64>) -> (Point<usize>, Side) {
    let x = ((position.x as f32 - m.padding) / m.width).max(0.0);
    let y = ((position.y as f32 - m.top - m.padding) / m.height).max(0.0);
    let col = (x as usize).min(size.cols - 1);
    let side = if x - col as f32 >= 0.5 { Side::Right } else { Side::Left };
    (Point::new((y as usize).min(size.rows - 1), Column(col)), side)
}

fn button_code(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

fn hwnd(window: &Window) -> Result<isize, AnyError> {
    match window.window_handle()?.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get()),
        _ => Err("not a Windows window".into()),
    }
}

/// The font for the monitor the window is on.
fn fonts(window: &Window, config: &Config) -> Result<Fonts, AnyError> {
    let scale = window.scale_factor() as f32;
    let size = config.points * scale * 96.0 / 72.0;
    let padding = (config.padding * scale).round();
    Ok(Fonts::new(&config.font, size, scale, padding, ui::strip_height(scale))?)
}

fn grid_size(m: Metrics, window: PhysicalSize<u32>) -> Size {
    let pad = m.padding * 2.0;
    let count = |pixels: u32, cell: f32| ((pixels as f32 - pad) / cell).max(0.0) as usize;
    let size = Size {
        cols: count(window.width, m.width).clamp(2, 1000),
        rows: count(window.height.saturating_sub(m.top as u32), m.height).clamp(1, 1000),
    };
    debug_assert!(size.columns() > 0);
    size
}

/// Stands for a shell on its tab.
fn symbol(shell: ShellKind) -> &'static str {
    match shell {
        ShellKind::Cmd => "C:",
        ShellKind::PowerShell => ">_",
        ShellKind::Bash => "$",
        ShellKind::Other => "*",
    }
}
