//! Copies the visible screen into a frame the renderer can draw.

use ricochet_core::ShellKind;
use ricochet_core::alacritty::event::EventListener;
use ricochet_core::alacritty::grid::Dimensions;
use ricochet_core::alacritty::index::Point;
use ricochet_core::alacritty::term::cell::Flags;
use ricochet_core::alacritty::term::color::Colors;
use ricochet_core::alacritty::term::{Term, TermMode, point_to_viewport};
use ricochet_core::alacritty::vte::ansi::{self, Color, NamedColor, Rgb};
use ricochet_render::{Cell, Cursor, CursorShape, Frame, Style};

use crate::themes::PRESETS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub background: u32,
    pub foreground: u32,
    pub selection: u32,
    /// Without one, the cursor has the colour of the shell.
    pub cursor: Option<u32>,
    /// CMD, PowerShell and Bash.
    pub shells: [u32; 3],
    pub palette: [u32; 16],
}

impl Default for Theme {
    fn default() -> Self {
        Self::named("ricochet").expect("the first theme")
    }
}

impl Theme {
    pub fn named(name: &str) -> Option<Self> {
        let preset = PRESETS.iter().find(|preset| preset.0 == name)?;
        let (_, _, background, foreground, palette) = *preset;
        // The same strength everywhere, so selected text stays readable.
        let selection = mix(background, foreground, 0.25);
        let shells = [0xff8a4c, 0x5fa8e6, 0x8fc46b];
        Some(Self { background, foreground, selection, cursor: None, shells, palette })
    }

    /// Each shell has its own colour, on its tab and its cursor.
    pub fn shell(&self, shell: ShellKind) -> u32 {
        match shell {
            ShellKind::Cmd => self.shells[0],
            ShellKind::PowerShell => self.shells[1],
            ShellKind::Bash => self.shells[2],
            ShellKind::Other => mix(self.background, self.foreground, 0.7),
        }
    }

    pub fn is_light(&self) -> bool {
        let part = |shift: u32| self.background >> shift & 0xff;
        part(16) * 3 + part(8) * 6 + part(0) > 1280
    }
}

/// `amount` of `b` in `a`.
pub fn mix(a: u32, b: u32, amount: f32) -> u32 {
    let part = |shift: u32| {
        let (a, b) = ((a >> shift & 0xff) as f32, (b >> shift & 0xff) as f32);
        ((a + (b - a) * amount).round() as u32) << shift
    };
    part(16) | part(8) | part(0)
}

pub fn rgb(index: usize, colors: &Colors, theme: &Theme) -> u32 {
    if let Some(Rgb { r, g, b }) = (index < ansi_count()).then(|| colors[index]).flatten() {
        return u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    }
    match index {
        0..16 => theme.palette[index],
        16..232 => {
            let level = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u32 };
            let n = index - 16;
            level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6)
        }
        232..256 => (8 + 10 * (index as u32 - 232)) * 0x010101,
        i if i == NamedColor::Background as usize => theme.background,
        i if i == NamedColor::Cursor as usize => theme.cursor.unwrap_or(theme.foreground),
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            dim(theme.palette[i - NamedColor::DimBlack as usize])
        }
        i if i == NamedColor::DimForeground as usize => dim(theme.foreground),
        _ => theme.foreground,
    }
}

fn ansi_count() -> usize {
    ricochet_core::alacritty::term::color::COUNT
}

fn dim(rgb: u32) -> u32 {
    let part = |shift: u32| (((rgb >> shift) & 0xff) * 2 / 3) << shift;
    part(16) | part(8) | part(0)
}

fn resolve(color: Color, colors: &Colors, theme: &Theme) -> u32 {
    match color {
        Color::Spec(Rgb { r, g, b }) => u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
        Color::Indexed(i) => rgb(usize::from(i), colors, theme),
        Color::Named(name) => rgb(name as usize, colors, theme),
    }
}

/// Fills `frame`, reusing its storage.
pub fn capture<T: EventListener>(
    term: &Term<T>,
    theme: &Theme,
    cursor: u32,
    focused: bool,
    frame: &mut Frame,
) {
    let content = term.renderable_content();
    let colors = content.colors;
    frame.cols = term.columns();
    frame.background = rgb(NamedColor::Background as usize, colors, theme);
    frame.cells.clear();

    for cell in content.display_iter {
        let flags = cell.flags;
        let mut fg = resolve(cell.fg, colors, theme);
        let mut bg = resolve(cell.bg, colors, theme);
        if flags.contains(Flags::DIM) && !matches!(cell.fg, Color::Spec(_)) {
            fg = dim(fg);
        }
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if content.selection.is_some_and(|s| s.contains(cell.point)) {
            bg = theme.selection;
        }
        let spacer = flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
        let hidden = spacer || flags.contains(Flags::HIDDEN) || cell.c.is_control();
        let cluster = cell.zerowidth().filter(|z| !hidden && !z.is_empty()).map(|extra| {
            let text: String = std::iter::once(cell.c).chain(extra.iter().copied()).collect();
            text.into_boxed_str()
        });
        frame.cells.push(Cell {
            c: if hidden { ' ' } else { cell.c },
            cluster,
            wide: flags.contains(Flags::WIDE_CHAR) && !hidden,
            fg,
            bg,
            style: Style {
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strike: flags.contains(Flags::STRIKEOUT),
            },
        });
    }

    let shape = match content.cursor.shape {
        ansi::CursorShape::Hidden => None,
        _ if !focused => Some(CursorShape::Hollow),
        ansi::CursorShape::Block => Some(CursorShape::Block),
        ansi::CursorShape::Underline => Some(CursorShape::Underline),
        ansi::CursorShape::Beam => Some(CursorShape::Beam),
        ansi::CursorShape::HollowBlock => Some(CursorShape::Hollow),
    };
    frame.cursor = shape
        .filter(|_| content.mode.contains(TermMode::SHOW_CURSOR))
        .zip(point_to_viewport(content.display_offset, content.cursor.point))
        .filter(|(_, p)| p.line < term.screen_lines())
        .map(|(shape, p)| Cursor {
            col: p.column.0,
            row: p.line,
            wide: frame.cells.get(p.line * frame.cols + p.column.0).is_some_and(|c| c.wide),
            shape,
            color: match colors[NamedColor::Cursor] {
                // A program may choose its own.
                Some(_) => rgb(NamedColor::Cursor as usize, colors, theme),
                None => theme.cursor.unwrap_or(cursor),
            },
        });
}

/// Changes the cells from `start` to `end`, as far as they are visible.
pub fn restyle<T>(
    term: &Term<T>,
    (start, end): (Point, Point),
    frame: &mut Frame,
    change: impl Fn(&mut Cell),
) {
    let offset = term.grid().display_offset() as i32;
    let index = |p: Point| (p.line.0 + offset) * frame.cols as i32 + p.column.0 as i32;
    let (from, to) = (index(start).max(0) as usize, (index(end) + 1).max(0) as usize);
    let to = to.min(frame.cells.len());
    for cell in frame.cells.get_mut(from..to).into_iter().flatten() {
        change(cell);
    }
}
