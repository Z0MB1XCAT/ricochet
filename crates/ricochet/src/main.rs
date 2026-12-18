//! Ricochet: a fast Windows terminal that understands what you typed.

#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

mod config;
mod keys;
mod screen;
mod themes;
mod ui;
mod view;

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use ricochet_core::ShellKind;
use ricochet_render::Device;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use view::{Start, View};

type AnyError = Box<dyn Error>;

enum Wake {
    /// The screen of the tab with this number changed.
    Output(u64),
    /// The display can take another frame.
    Frame,
    /// Time to catch up with a resize.
    Settle,
    /// The graphics driver finished loading.
    Device(ricochet_render::Result<Device>),
}

fn main() {
    if let Err(error) = run() {
        ricochet_platform::show_error(0, &format!("Ricochet could not start.\n\n{error}"));
        std::process::exit(1);
    }
}

fn run() -> Result<(), AnyError> {
    let mut start = Start::Shell(None);
    let mut cwd = std::env::current_dir().ok();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-e" => start = Start::Program(command_line(args.by_ref()).into()),
            "-d" => cwd = Some(folder(&args.next().ok_or("-d needs a folder.")?)),
            "--cmd" => start = Start::Shell(Some(ShellKind::Cmd)),
            "--powershell" => start = Start::Shell(Some(ShellKind::PowerShell)),
            "--bash" => start = Start::Shell(Some(ShellKind::Bash)),
            // Windows adds this when it has a console program for us to show.
            "-Embedding" => {
                let handoffs = ricochet_platform::listen()?;
                let Ok(handoff) = handoffs.recv_timeout(Duration::from_secs(10)) else {
                    // Windows changed its mind, and shows the program elsewhere.
                    return Ok(());
                };
                start = Start::Handoff(handoff);
            }
            other => {
                return Err(format!(
                    "Unknown option {other}. Use --powershell, --cmd, --bash, -d <folder> or \
                     -e <program>."
                )
                .into());
            }
        }
    }
    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    // Loading the graphics driver takes longer than everything else together.
    let proxy = event_loop.create_proxy();
    std::thread::Builder::new()
        .name("graphics".into())
        .spawn(move || drop(proxy.send_event(Wake::Device(Device::new()))))?;
    let proxy = event_loop.create_proxy();
    let mut app = App { proxy, start: Some((start, cwd)), view: None, error: None };
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

/// Explorer passes a drive as `"C:\"`, where the backslash makes the quote part of the name.
fn folder(arg: &str) -> PathBuf {
    let path = arg.trim_end_matches('"');
    if path.ends_with(':') { format!("{path}\\").into() } else { path.into() }
}

/// Joins arguments using the quoting rules Windows programs expect.
fn command_line(args: impl Iterator<Item = String>) -> String {
    let quoted = args.map(|arg| {
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            return arg;
        }
        let mut out = String::from("\"");
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                // Backslashes are special only before a quote.
                '"' => out.push_str(&"\\".repeat(slashes * 2 + 1)),
                _ => out.push_str(&"\\".repeat(slashes)),
            }
            if c != '\\' {
                slashes = 0;
                out.push(c);
            }
        }
        out + &"\\".repeat(slashes * 2) + "\""
    });
    quoted.collect::<Vec<_>>().join(" ")
}

struct App {
    proxy: EventLoopProxy<Wake>,
    start: Option<(Start, Option<PathBuf>)>,
    view: Option<View>,
    error: Option<AnyError>,
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some((start, cwd)) = self.start.take() {
            match View::new(event_loop, self.proxy.clone(), start, cwd) {
                Ok(view) => self.view = Some(view),
                Err(error) => self.finish(event_loop, Err(error)),
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        let Some(view) = &mut self.view else { return };
        let result = match wake {
            Wake::Device(device) => {
                device.map_err(AnyError::from).and_then(|d| view.start_drawing(d))
            }
            Wake::Frame => view.frame_ready(),
            Wake::Settle => view.settle(),
            Wake::Output(tab) => view.output(tab),
        };
        self.finish(event_loop, result);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else { return };
        let result = view.handle(event);
        self.finish(event_loop, result);
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.view = None;
    }
}

impl App {
    /// Ends the program after an error, or once the window has closed.
    fn finish(&mut self, event_loop: &ActiveEventLoop, result: Result<(), AnyError>) {
        let failed = result.is_err();
        if failed {
            self.error = result.err();
        }
        if failed || self.view.as_ref().is_some_and(View::is_closed) {
            event_loop.exit();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quoting() {
        let args = ["a", "b c", "", r#"say "hi""#, r"C:\my dir\"].map(String::from);
        let want = r#"a "b c" "" "say \"hi\"" "C:\my dir\\""#;
        assert_eq!(super::command_line(args.into_iter()), want);
    }

    #[test]
    fn folders_from_explorer() {
        assert_eq!(super::folder("C:\""), std::path::Path::new("C:\\"));
        assert_eq!(super::folder("C:\\a b"), std::path::Path::new("C:\\a b"));
    }
}
