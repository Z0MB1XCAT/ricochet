//! A terminal tab without a window: a shell, its screen, and Smart Run.

#![forbid(unsafe_code)]

mod lookup;

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::ops::DerefMut;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

pub use ricochet_pty::{Backend, Running};
use ricochet_pty::{Command, Pty};
pub use ricochet_smart::Shell;
use ricochet_smart::{Verdict, classify_cmd};
pub use ricochet_term::alacritty;
use ricochet_term::alacritty::event::{Event, EventListener};
use ricochet_term::alacritty::sync::FairMutex;
pub use ricochet_term::{CursorKind, Link, Search, Seek, Session, Size, link_at};

use lookup::Machine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    Cmd,
    PowerShell,
    /// Git Bash.
    Bash,
    /// A program rather than a shell.
    Other,
}

impl ShellKind {
    pub fn name(self) -> &'static str {
        match self {
            ShellKind::Cmd => "CMD",
            ShellKind::PowerShell => "PowerShell",
            ShellKind::Bash => "Bash",
            ShellKind::Other => "Program",
        }
    }
}

/// What Smart Run does with a line meant for another shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Put the corrected line at the prompt; Enter runs it.
    #[default]
    Suggest,
    /// Run the corrected line, unless it could delete or overwrite something.
    Auto,
    Off,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Suggest => "suggest",
            Mode::Auto => "auto",
            Mode::Off => "off",
        }
    }
}

/// What pressing Enter did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entered {
    Sent,
    /// A corrected line is at the prompt, waiting for Enter.
    Suggested(Shell),
    /// A corrected line was run.
    Redirected(Shell),
    /// As `Suggested`, for a line of Python.
    SuggestedPython,
}

pub struct TabOptions {
    pub shell: ShellKind,
    /// Runs this command line instead of the shell, which should then be `Other`.
    pub program: Option<OsString>,
    pub size: Size,
    pub scrollback: usize,
    pub cwd: Option<PathBuf>,
    /// Folder holding the integration scripts.
    pub scripts: PathBuf,
    pub mode: Mode,
}

/// Passes emulator events to the app, answering the program's own queries directly.
#[derive(Clone)]
pub struct Proxy {
    input: Sender<Vec<u8>>,
    events: Sender<Event>,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        // Sending fails only while the tab is closing.
        match event {
            Event::PtyWrite(text) => drop(self.input.send(text.into_bytes())),
            event => drop(self.events.send(event)),
        }
    }
}

/// Esc as a full key press. A bare 0x1b followed by text would read as Alt+key.
const ESCAPE: &str = "\x1b[27;1;27;1;0;1_\x1b[27;1;27;0;0;1_";

/// Reports the exit code, the folder and the start of a prompt, in that order.
const BASH_PROMPT: &str = concat!(
    r"printf '\e]133;D;%s\e\\\e]133;A\e\\\e]9;9;%s\e\\\e]133;B\e\\' ",
    r#""$?" "$(pwd -W 2>/dev/null)""#
);

/// Fair, so heavy output cannot keep the window from drawing.
type Shared = Arc<FairMutex<Session<Proxy>>>;

pub struct Tab {
    session: Shared,
    input: Sender<Vec<u8>>,
    events: Receiver<Event>,
    machine: Machine,
    shell: ShellKind,
    mode: Mode,
    /// The original of the last suggestion. Entering it again runs it as typed.
    declined: Option<String>,
    /// Whether the output has ended.
    ended: Arc<AtomicBool>,
    // Dropped in this order: the console must close before its folder goes.
    pty: Pty,
    dir: SessionDir,
}

impl Tab {
    /// Starts a shell. `wake` is called from another thread whenever the screen
    /// may have changed, and once more when the shell's output ends.
    pub fn spawn(
        backend: &Arc<Backend>,
        options: TabOptions,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (size, scrollback) = (options.size, options.scrollback);
        let dir = SessionDir::create()?;
        fs::write(dir.0.join("mode"), options.mode.name())?;
        let machine = Machine::detect(dir.0.join("macros.txt"));

        let command_line = match (options.program, options.shell) {
            (Some(program), _) => program,
            (None, ShellKind::Cmd) => r#"cmd.exe /s /k ""%RICOCHET_SHELL%\init.cmd"""#.into(),
            (None, ShellKind::Bash) => {
                let bash = machine.bash.as_ref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        "Git Bash is not installed. It comes with Git for Windows.",
                    )
                })?;
                let mut line = OsString::from("\"");
                line.push(bash);
                line.push("\" --login -i");
                line
            }
            (None, ShellKind::Other) => return Err(io::ErrorKind::InvalidInput.into()),
            (None, ShellKind::PowerShell) => {
                let mut line = OsString::from("\"");
                line.push(&machine.powershell);
                // Reading the script as text works under every execution policy
                // without changing it.
                line.push(
                    "\" -NoLogo -NoExit -Command \". ([ScriptBlock]::Create(\
                     [IO.File]::ReadAllText($env:RICOCHET_SHELL + '\\ricochet.ps1')))\"",
                );
                line
            }
        };
        let mut env: Vec<(OsString, OsString)> = vec![
            ("RICOCHET_SHELL".into(), options.scripts.clone().into()),
            ("RICOCHET_SESSION".into(), dir.0.clone().into()),
            ("RICOCHET_PS".into(), machine.powershell.clone().into()),
            ("TERM_PROGRAM".into(), "Ricochet".into()),
            ("COLORTERM".into(), "truecolor".into()),
        ];
        if options.shell == ShellKind::Bash {
            // Keeps the folder; the login scripts go to the home folder otherwise.
            env.push(("CHERE_INVOKING".into(), "1".into()));
            env.push(("PROMPT_COMMAND".into(), BASH_PROMPT.into()));
            env.push(("PS0".into(), r"\e]133;C\e\\".into()));
        }
        if let Some(bash) = &machine.bash {
            env.push(("RICOCHET_BASH".into(), bash.clone().into()));
        }
        let pty = Pty::spawn(
            backend,
            &Command {
                command_line,
                cwd: options.cwd.clone(),
                env,
                cols: size.cols as u16,
                rows: size.rows as u16,
            },
        )?;
        Self::start(pty, dir, machine, options.shell, options.mode, size, scrollback, wake)
    }

    /// Shows a program that is already running, handed over by Windows.
    pub fn attach(
        backend: &Arc<Backend>,
        running: Running,
        size: Size,
        scrollback: usize,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let dir = SessionDir::create()?;
        let machine = Machine::detect(dir.0.join("macros.txt"));
        let pty = Pty::attach(backend, running)?;
        pty.resize(size.cols as u16, size.rows as u16)?;
        Self::start(pty, dir, machine, ShellKind::Other, Mode::Off, size, scrollback, wake)
    }

    #[allow(clippy::too_many_arguments, reason = "only called by the two functions above")]
    fn start(
        mut pty: Pty,
        dir: SessionDir,
        machine: Machine,
        shell: ShellKind,
        mode: Mode,
        size: Size,
        scrollback: usize,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (input, input_rx) = mpsc::channel::<Vec<u8>>();
        let (event_tx, events) = mpsc::channel();
        let proxy = Proxy { input: input.clone(), events: event_tx };
        let session = Arc::new(FairMutex::new(Session::new(size, scrollback, proxy)));

        // Writing on its own thread keeps a large paste from freezing the window.
        let mut writer = pty.input()?;
        thread::Builder::new().name("pty-write".into()).spawn(move || {
            for bytes in input_rx {
                if writer.write_all(&bytes).is_err() {
                    break;
                }
            }
        })?;

        let mut output = pty.take_output().expect("output is taken once");
        let shared = session.clone();
        let ended = Arc::new(AtomicBool::new(false));
        let done = ended.clone();
        thread::Builder::new().name("pty-read".into()).spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            while let Ok(read @ 1..) = output.read(&mut buffer) {
                // Short turns under the lock keep drawing smooth under heavy output.
                for chunk in buffer[..read].chunks(16 * 1024) {
                    shared.lock().advance(chunk);
                }
                wake();
            }
            done.store(true, Ordering::Release);
            wake();
        })?;

        Ok(Self { session, input, events, machine, shell, mode, declined: None, ended, pty, dir })
    }

    pub fn session(&self) -> impl DerefMut<Target = Session<Proxy>> + '_ {
        self.session.lock()
    }

    /// Events from programs, such as title changes. Never blocks.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }

    pub fn shell(&self) -> ShellKind {
        self.shell
    }

    /// Whether closing this tab would interrupt something.
    pub fn is_busy(&self) -> bool {
        !self.has_exited() && !self.session().at_prompt()
    }

    /// A shell is done when it exits. Another program is done when its output
    /// ends, so that nothing it printed is lost.
    pub fn has_exited(&self) -> bool {
        self.ended.load(Ordering::Acquire)
            || (self.shell != ShellKind::Other || !self.pty.output_ends())
                && matches!(self.wait(Duration::ZERO), Ok(Some(_)))
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode) -> io::Result<()> {
        fs::write(self.dir.0.join("mode"), mode.name())?;
        self.mode = mode;
        Ok(())
    }

    pub fn resize(&self, size: Size) -> io::Result<()> {
        // Held across both so no output is laid out for the wrong size.
        let mut session = self.session();
        self.pty.resize(size.cols as u16, size.rows as u16)?;
        session.resize(size);
        Ok(())
    }

    /// Waits for the shell to exit. `None` means it is still running.
    pub fn wait(&self, timeout: Duration) -> io::Result<Option<u32>> {
        self.pty.wait(Some(timeout))
    }

    /// Sends something other than a key press, such as a mouse report.
    pub fn reply(&self, sequence: &str) {
        self.send(sequence);
    }

    /// Sends typed text.
    pub fn type_text(&self, text: &str) {
        self.session().typed(text);
        self.send(text);
    }

    pub fn backspace(&self) {
        self.session().typed_backspace();
        self.send("\x7f");
    }

    pub fn escape(&self) {
        match self.shell {
            ShellKind::Cmd => self.session().typed_clear(),
            _ => self.session().typed_other(),
        }
        self.send(ESCAPE);
    }

    /// Sends any other key, already encoded.
    pub fn key(&self, sequence: &str) {
        self.session().typed_other();
        self.send(sequence);
    }

    /// Handles Enter. PowerShell checks its own lines, so this only looks at CMD's.
    pub fn enter(&mut self) -> Entered {
        if self.shell != ShellKind::Cmd {
            return self.submit();
        }
        // Sending the line unchecked would be worse than a delay nobody notices.
        let settles_in = self.session().settles_in();
        if !settles_in.is_zero() {
            thread::sleep(settles_in + Duration::from_millis(1));
        }
        let Some(line) = self.session().input_line() else {
            return self.submit();
        };
        match classify_cmd(&line, &self.machine) {
            // Prefixes work even with Smart Run off.
            Verdict::Prefixed { body, .. } => {
                // With a stale file the wrong command would run, so stop on failure.
                if self.save_line(body).is_err() {
                    return Entered::Sent;
                }
                self.submit()
            }
            Verdict::Native => self.submit(),
            _ if self.mode == Mode::Off || self.declined.as_deref() == Some(line.as_str()) => {
                self.submit()
            }
            Verdict::Python => {
                // Inside quotes CMD still expands %, and an escaped quote ends
                // them early, exposing characters such as &.
                if line.contains('%')
                    || (line.contains('"') && line.contains(['&', '|', '<', '>', '^']))
                {
                    return self.submit();
                }
                self.escape();
                self.type_text(&format!("python -i -c \"{}\"", line.trim().replace('"', "\\\"")));
                self.declined = Some(line);
                Entered::SuggestedPython
            }
            Verdict::Foreign { shell, destructive } => {
                let body = line.trim();
                self.escape();
                self.type_text(&format!("{} {body}", shell.prefix()));
                if self.mode == Mode::Auto && !destructive && self.save_line(body).is_ok() {
                    self.submit();
                    return Entered::Redirected(shell);
                }
                self.declined = Some(line);
                Entered::Suggested(shell)
            }
        }
    }

    /// Leaves the line where `borrow-*.cmd` picks it up. Passing it this way
    /// avoids CMD's quoting rules altogether.
    fn save_line(&self, body: &str) -> io::Result<()> {
        let file = self.dir.0.join("line.txt");
        if !body.is_empty() {
            return fs::write(file, body);
        }
        match fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn submit(&mut self) -> Entered {
        self.declined = None;
        // CMD always moves on to a new prompt. PowerShell may keep editing the
        // same line, so wait for it to say.
        match self.shell {
            ShellKind::Cmd => self.session().submitted(),
            _ => self.session().typed_other(),
        }
        self.send("\r");
        Entered::Sent
    }

    fn send(&self, text: &str) {
        // Fails only once the shell has gone.
        drop(self.input.send(text.as_bytes().to_vec()));
    }
}

/// A private folder for one tab, removed when it closes.
struct SessionDir(PathBuf);

impl SessionDir {
    fn create() -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join("ricochet");
        fs::create_dir_all(&base)?;
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                // Left behind by a crashed process that had the same id.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 10_000 => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for SessionDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// Where Ricochet's own files are: beside the program. Debug builds use the
/// source tree. Nowhere else is searched, so a planted file is never loaded.
fn home() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        return Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).map(Path::to_owned);
    }
    Some(std::env::current_exe().ok()?.parent()?.to_owned())
}

/// The folder of integration scripts.
pub fn find_scripts() -> Option<PathBuf> {
    home()
        .map(|d| d.join("shell"))
        .filter(|d| d.join("init.cmd").is_file() && d.join("ricochet.ps1").is_file())
}

/// The folder with the bundled ConPTY.
pub fn find_conpty() -> Option<PathBuf> {
    let home = home()?;
    if cfg!(debug_assertions) {
        let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
        return Some(home.join("vendor").join("conpty").join(arch));
    }
    Some(home)
}
