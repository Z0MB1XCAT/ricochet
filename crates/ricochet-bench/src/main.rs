//! Compares terminals on this PC. See `docs/benchmarks.md`.
//!
//! The terminal under test runs this same program as its child, so every
//! terminal does identical work. Latency uses real key presses, so leave the
//! keyboard and mouse alone; a key is only sent while the test window is in front.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, Result};

const KEYS: usize = 120;
const MEGABYTES: usize = 16;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("child-echo") => child_echo(&args[2]),
        Some("child-output") => child_output(&args[2], &args[3]),
        Some("child-busy") => child_busy(&args[2]),
        Some("child-ready") => child_ready(&args[2]),
        Some(name @ ("ricochet" | "alacritty" | "wt" | "conhost")) => run(name, args.get(2)),
        _ => eprintln!(
            "usage: ricochet-bench <ricochet|alacritty|wt|conhost> [path to program] [start|output|latency|move]"
        ),
    }
}

// --- Programs run inside the terminal ---

fn raw_console() {
    // SAFETY: plain console calls on our own standard handles.
    unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE).expect("stdin");
        let output = GetStdHandle(STD_OUTPUT_HANDLE).expect("stdout");
        SetConsoleMode(input, ENABLE_VIRTUAL_TERMINAL_INPUT).expect("input mode");
        let mode = ENABLE_PROCESSED_OUTPUT
            | ENABLE_WRAP_AT_EOL_OUTPUT
            | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        SetConsoleMode(output, mode).expect("output mode");
        SetConsoleOutputCP(65001).expect("code page");
        SetConsoleTitleW(windows::core::w!("ricochet-bench")).expect("title");
    }
}

fn emit(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    out.write_all(bytes).and_then(|()| out.flush()).expect("stdout");
}

/// Waits until the terminal answers, which it does only after handling all output so far.
fn sync() {
    emit(b"\x1b[6n");
    let mut byte = [0];
    while byte[0] != b'R' {
        std::io::stdin().read_exact(&mut byte).expect("stdin");
    }
}

/// Echoes each key at once, with a steady cursor so blinking is not mistaken for an echo.
fn child_echo(ready: &str) {
    raw_console();
    emit(b"\x1b[2 q\x1b[2J\x1b[H");
    sync();
    std::fs::write(ready, "").expect("ready file");
    let mut byte = [0];
    while std::io::stdin().read_exact(&mut byte).is_ok() && byte[0] != b'q' {
        emit(&byte);
    }
}

fn child_ready(ready: &str) {
    raw_console();
    sync();
    std::fs::write(ready, "").expect("ready file");
    std::thread::sleep(Duration::from_secs(60));
}

/// Prints all the time, like a build or a server under load.
fn child_busy(ready: &str) {
    raw_console();
    sync();
    std::fs::write(ready, "").expect("ready file");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        for i in 0..20 {
            emit(format!("{i:06} The quick brown fox jumps over the lazy dog\r\n").as_bytes());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn child_output(kind: &str, result: &str) {
    raw_console();
    let mut block = Vec::new();
    for i in 0..4000 {
        match kind {
            "plain" => writeln!(block, "{i:06} The quick brown fox jumps over the lazy dog 0123456789\r"),
            "colour" => writeln!(
                block,
                "\x1b[38;2;{};{};200m{i:06}\x1b[0m \x1b[1;3{}mbold\x1b[22;39m \x1b[4munder\x1b[24m \x1b[7minverse\x1b[27m text\r",
                i % 256, i * 7 % 256, i % 8
            ),
            _ => writeln!(block, "{i:06} naïve café Ελληνικά Русский 日本語 한국어 ──┼── ✓\r"),
        }
        .expect("memory");
    }
    sync();
    let megabytes =
        std::env::var("RICOCHET_BENCH_MB").ok().and_then(|v| v.parse().ok()).unwrap_or(MEGABYTES);
    let repeats = megabytes * 1024 * 1024 / block.len();
    let start = Instant::now();
    for _ in 0..repeats {
        emit(&block);
    }
    sync();
    let rate = (repeats * block.len()) as f64 / 1048576.0 / start.elapsed().as_secs_f64();
    std::fs::write(result, format!("{rate:.1}")).expect("result file");
}

// --- The measuring side ---

struct Terminal {
    window: HWND,
    child: Child,
    /// Whether the process is only ours, so its memory means something.
    own_process: bool,
}

/// Runs `action` while this process has no input or output to pass on.
fn without_output<T>(action: impl FnOnce() -> T) -> T {
    let all = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    // SAFETY: only this thread runs, and the handles are put back.
    unsafe {
        let old = all.map(|id| GetStdHandle(id).unwrap_or_default());
        for id in all {
            drop(SetStdHandle(id, HANDLE::default()));
        }
        let result = action();
        for (id, handle) in all.into_iter().zip(old) {
            drop(SetStdHandle(id, handle));
        }
        result
    }
}

impl Terminal {
    fn start(name: &str, program: &Path, child_args: &[&str]) -> Self {
        let before = open_windows();
        let me = std::env::current_exe().expect("own path");
        let mut command = Command::new(program);
        match name {
            "wt" => command.args(["-w", "new", "--"]),
            // The classic console takes the program directly.
            "conhost" => &mut command,
            _ => command.arg("-e"),
        };
        command.arg(me).args(child_args);
        // Given our input and output, the classic console would use those
        // instead of showing a window of its own.
        let child =
            if name == "conhost" { without_output(|| command.spawn()) } else { command.spawn() }
                .expect("terminal starts");
        let start = Instant::now();
        let window = loop {
            let new = open_windows().into_iter().find(|w| {
                !before.contains(w) && {
                    let mut pid = 0;
                    // SAFETY: plain calls; a stale window just yields nothing.
                    unsafe { GetWindowThreadProcessId(*w, Some(&mut pid)) };
                    if name == "wt" {
                        class_of(*w) == "CASCADIA_HOSTING_WINDOW_CLASS"
                    } else if name == "conhost" {
                        // Windows reports these as belonging to the program inside.
                        class_of(*w) == "ConsoleWindowClass"
                    } else {
                        pid == child.id()
                    }
                }
            });
            if let Some(window) = new {
                break window;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "no window appeared");
            std::thread::sleep(Duration::from_millis(1));
        };
        Self { window, child, own_process: name != "wt" }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: closes the window this run opened.
        unsafe { drop(PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0))) };
        std::thread::sleep(Duration::from_millis(700));
        if self.own_process {
            drop(self.child.kill());
        }
        drop(self.child.wait());
    }
}

fn run(name: &str, path: Option<&String>) {
    let program = path.map(PathBuf::from).unwrap_or_else(|| match name {
        "wt" => "wt.exe".into(),
        other => format!("{other}.exe").into(),
    });
    let file = std::env::temp_dir().join(format!("ricochet-bench-{}", std::process::id()));
    let file_arg = file.to_str().expect("temp path is text");
    let wait_file = |limit: u64| {
        let start = Instant::now();
        while !file.exists() {
            if start.elapsed() > Duration::from_secs(limit) {
                return "did not finish".to_owned();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(20));
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        drop(std::fs::remove_file(&file));
        text
    };

    let only = std::env::args().nth(3);
    let wants = |part: &str| only.as_deref().is_none_or(|o| o == part);

    let (mut shown, mut ready) = (Vec::new(), Vec::new());
    for _ in 0..if wants("start") { 8 } else { 0 } {
        let start = Instant::now();
        let terminal = Terminal::start(name, &program, &["child-ready", file_arg]);
        shown.push(start.elapsed().as_secs_f64() * 1000.0);
        wait_file(15);
        ready.push(start.elapsed().as_secs_f64() * 1000.0 - 20.0);
        drop(terminal);
    }
    if wants("start") {
        report(name, "window visible (ms)", &mut shown);
        report(name, "program running in it (ms)", &mut ready);
    }

    for kind in ["plain", "colour", "unicode"] {
        if !wants("output") {
            break;
        }
        let _terminal = Terminal::start(name, &program, &["child-output", kind, file_arg]);
        say(&format!("{name:<10} output, {kind:<9} (MB/s)         {}", wait_file(12)));
    }

    if wants("move") {
        for (child, what) in [("child-ready", "idle"), ("child-busy", "busy")] {
            let terminal = Terminal::start(name, &program, &[child, file_arg]);
            wait_file(15);
            std::thread::sleep(Duration::from_millis(1000));
            moving(name, what, terminal.window);
        }
    }
    if !wants("latency") {
        return;
    }
    let terminal = Terminal::start(name, &program, &["child-echo", file_arg]);
    wait_file(15);
    std::thread::sleep(Duration::from_millis(800));
    match latency(terminal.window) {
        Ok(mut times) if times.len() >= KEYS / 2 => report(name, "key to screen (ms)", &mut times),
        Ok(times) => {
            println!("{name:<10} latency not measured: only {} of {KEYS} keys seen", times.len())
        }
        Err(error) => println!("{name:<10} latency not measured: {error}"),
    }
}

fn report(name: &str, what: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q) as usize];
    let line = format!(
        "{name:<10} {what:<28} median {:>6.1}   10% {:>6.1}   90% {:>6.1}   n={}",
        at(0.5),
        at(0.1),
        at(0.9),
        values.len()
    );
    say(&line);
}

/// Moves, then resizes, the window once per screen refresh. Reports how long the
/// terminal holds that up, and how long the refreshes are meanwhile.
fn moving(name: &str, state: &str, window: HWND) {
    let mut rect = RECT::default();
    // SAFETY: plain calls with a window that is open until after this returns.
    unsafe {
        drop(GetWindowRect(window, &mut rect));
        for (what, flags) in [("move", SWP_NOSIZE), ("resize", SWP_NOMOVE)] {
            let (mut held, mut refresh) = (Vec::new(), Vec::new());
            drop(DwmFlush());
            let mut last = Instant::now();
            for i in 0..240 {
                let d = if i % 120 < 60 { i % 120 } else { 120 - i % 120 } * 4;
                let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
                let start = Instant::now();
                let flags = flags | SWP_NOZORDER | SWP_NOACTIVATE;
                let (x, y) = (rect.left + d, rect.top + d / 2);
                drop(SetWindowPos(window, None, x, y, width + d, height + d / 2, flags));
                held.push(start.elapsed().as_secs_f64() * 1000.0);
                drop(DwmFlush());
                refresh.push(last.elapsed().as_secs_f64() * 1000.0);
                last = Instant::now();
            }
            report(name, &format!("{what}, {state}: held up (ms)"), &mut held);
            report(name, &format!("{what}, {state}: refresh (ms)"), &mut refresh);
        }
    }
}

/// Times from sending a key to Windows putting the changed picture on screen.
/// Leaves out the keyboard and the monitor, which are the same for every terminal.
fn latency(window: HWND) -> Result<Vec<f64>> {
    let bring_forward = || {
        // SAFETY: plain calls. Windows allows the switch after some input, hence the Alt tap.
        unsafe {
            if GetForegroundWindow() != window {
                send_key(VK_MENU, true);
                send_key(VK_MENU, false);
                let _ = SetForegroundWindow(window);
                std::thread::sleep(Duration::from_millis(300));
            }
            GetForegroundWindow() == window
        }
    };
    if !bring_forward() {
        println!("could not bring the window to the front");
        return Ok(Vec::new());
    }
    let mut frequency = 0;
    let now = || {
        let mut t = 0;
        // SAFETY: valid out pointer.
        unsafe { drop(QueryPerformanceCounter(&mut t)) };
        t
    };
    let mut times = Vec::new();
    // SAFETY: plain COM and Win32 calls on objects created here.
    unsafe {
        QueryPerformanceFrequency(&mut frequency)?;
        let (duplication, desktop) = duplicate(window)?;
        for i in 0..KEYS {
            // Vary the gap so keys do not line up with screen refreshes.
            let pause = Instant::now() + Duration::from_micros(45_000 + (i as u64 * 7919) % 20_000);
            while Instant::now() < pause {
                next_frame(&duplication, 1)?;
            }
            // Never type into anything but the test window.
            if GetForegroundWindow() != window {
                println!("another window came to the front; stopping early");
                break;
            }
            let mut rect = RECT::default();
            GetWindowRect(window, &mut rect)?;
            let sent = now();
            send_key(VK_X, true);
            send_key(VK_X, false);
            while now() - sent < frequency / 4 {
                let Some((shown, dirty)) = next_frame(&duplication, 5)? else { continue };
                let hit = dirty.iter().any(|d| {
                    d.left + desktop.left < rect.right
                        && d.right + desktop.left > rect.left
                        && d.top + desktop.top < rect.bottom
                        && d.bottom + desktop.top > rect.top
                });
                if shown > sent && hit {
                    times.push((shown - sent) as f64 * 1000.0 / frequency as f64);
                    break;
                }
            }
        }
    }
    Ok(times)
}

/// Starts capturing the monitor that shows `window`.
unsafe fn duplicate(window: HWND) -> Result<(IDXGIOutputDuplication, RECT)> {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    // SAFETY: plain COM calls on objects created here.
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for a in 0.. {
            let adapter = factory.EnumAdapters1(a)?;
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                let desc = output.GetDesc()?;
                if desc.Monitor != monitor {
                    continue;
                }
                let mut device = None;
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_FLAG(0),
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )?;
                let device: ID3D11Device = device.expect("set on success");
                let output: IDXGIOutput1 = output.cast()?;
                return Ok((output.DuplicateOutput(&device)?, desc.DesktopCoordinates));
            }
        }
        unreachable!("EnumAdapters1 fails at the end of the list")
    }
}

/// The next screen update: when it was shown, and which parts changed.
unsafe fn next_frame(
    duplication: &IDXGIOutputDuplication,
    ms: u32,
) -> Result<Option<(i64, Vec<RECT>)>> {
    // SAFETY: the buffer is as large as stated; the frame is released before returning.
    unsafe {
        let (mut info, mut resource) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
        match duplication.AcquireNextFrame(ms, &mut info, &mut resource) {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            other => other?,
        }
        let mut rects = vec![RECT::default(); 256];
        let mut bytes = 0;
        let size = (rects.len() * size_of::<RECT>()) as u32;
        let got = duplication.GetFrameDirtyRects(size, rects.as_mut_ptr(), &mut bytes);
        rects.truncate(if got.is_ok() { bytes as usize / size_of::<RECT>() } else { 0 });
        duplication.ReleaseFrame()?;
        Ok((info.LastPresentTime != 0).then_some((info.LastPresentTime, rects)))
    }
}

unsafe fn send_key(key: VIRTUAL_KEY, down: bool) {
    let flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    // SAFETY: one well-formed input record.
    unsafe {
        let scan = MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_VSC) as u16;
        let ki = KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 };
        let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
        SendInput(&[input], size_of::<INPUT>() as i32);
    }
}

fn class_of(window: HWND) -> String {
    let mut buffer = [0; 128];
    // SAFETY: the buffer length is passed along with it.
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

/// Visible top-level windows big enough to be a terminal.
fn open_windows() -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector passed below, alive for the whole call.
        unsafe {
            let mut rect = RECT::default();
            if IsWindowVisible(window).as_bool()
                && GetWindowRect(window, &mut rect).is_ok()
                && rect.right - rect.left > 200
            {
                (*(list.0 as *mut Vec<HWND>)).push(window);
            }
        }
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe { drop(EnumWindows(Some(add), LPARAM(&raw mut list as isize))) };
    list
}

fn say(line: &str) {
    println!("{line}");
    if let Some(log) = std::env::var_os("RICOCHET_BENCH_LOG") {
        let file = std::fs::OpenOptions::new().append(true).create(true).open(log);
        drop(file.and_then(|mut f| writeln!(f, "{line}")));
    }
}
