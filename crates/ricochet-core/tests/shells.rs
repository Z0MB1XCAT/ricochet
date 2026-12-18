//! Types into real shells. Needs `scripts/fetch-conpty.ps1` for the bundled
//! ConPTY; without it, the copy built into Windows is used.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ricochet_core::{
    Backend, Entered, Mode, Shell, ShellKind, Size, Tab, TabOptions, find_conpty, find_scripts,
};

const TIMEOUT: Duration = Duration::from_secs(20);

struct Driver(Tab);

impl Driver {
    fn new(shell: ShellKind, mode: Mode, cwd: &Path) -> Self {
        Self::sized(shell, mode, cwd, 120)
    }

    fn sized(shell: ShellKind, mode: Mode, cwd: &Path, cols: usize) -> Self {
        let backend = Backend::load(find_conpty().as_deref()).unwrap();
        let options = TabOptions {
            shell,
            program: None,
            size: Size { cols, rows: 30 },
            scrollback: 1000,
            cwd: Some(cwd.to_owned()),
            scripts: find_scripts().expect("shell folder"),
            mode,
        };
        let driver = Self(Tab::spawn(&backend, options, || {}).unwrap());
        driver.wait_for("a prompt", |t| t.session().at_prompt());
        driver
    }

    fn wait_for(&self, what: &str, done: impl Fn(&Tab) -> bool) {
        let start = Instant::now();
        while !done(&self.0) {
            assert!(start.elapsed() < TIMEOUT, "no {what}; screen:\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn screen(&self) -> String {
        self.0.session().screen().join("\n").trim_end().to_owned()
    }

    fn see(&self, text: &str) {
        self.wait_for(&format!("{text:?}"), |t| {
            t.session().screen().iter().any(|l| l.contains(text))
        });
    }

    /// Waits for a row that is exactly `text`, which the echoed command is not.
    fn see_row(&self, text: &str) {
        self.wait_for(&format!("row {text:?}"), |t| t.session().screen().iter().any(|l| l == text));
    }

    fn enter(&mut self, line: &str) -> Entered {
        self.wait_for("a prompt", |t| t.session().at_prompt());
        self.0.type_text(line);
        self.0.enter()
    }

    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// A folder whose name has the characters that break careless quoting.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ricochet test & (é) {name} {}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub dir")).unwrap();
        // The temporary folder can have a short name, such as RUNNER~1, but
        // shells report the long one.
        let long = dir.canonicalize().unwrap();
        Self(long.to_str().unwrap().trim_start_matches(r"\\?\").into())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[test]
fn cmd_suggests_then_runs_powershell() {
    let dir = Temp::new("a");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Suggest, &dir.0);
    assert_eq!(d.enter("$x = 6*7; \"answer $x\""), Entered::Suggested(Shell::PowerShell));
    d.see(">inps $x = 6*7; \"answer $x\"");
    assert!(!d.screen().contains("answer 42"), "must wait for a second Enter");
    assert_eq!(d.0.enter(), Entered::Sent);
    d.see_row("answer 42");
}

#[test]
fn cmd_auto_handles_special_characters() {
    let dir = Temp::new("b");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Auto, &dir.0);
    let line = "Write-Output \"100% & <b> ^ | 'é' !x!\" | ForEach-Object { $_.ToUpper() }";
    // `<b>` contains `>`, which counts as overwriting, so it asks first.
    assert_eq!(d.enter(line), Entered::Suggested(Shell::PowerShell));
    d.0.enter();
    d.see_row("100% & <B> ^ | 'É' !X!");
    assert_eq!(d.enter("Get-Location | % Path"), Entered::Redirected(Shell::PowerShell));
    d.see_row(dir.0.to_str().unwrap());
}

#[test]
fn cmd_keeps_folder_and_variables_from_powershell() {
    let dir = Temp::new("c");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Auto, &dir.0);
    assert_eq!(
        d.enter("$env:RTEST = 'a & b 50% (x)'; Set-Location 'sub dir'; $env:RTEST2 = 'two'"),
        Entered::Suggested(Shell::PowerShell)
    );
    d.0.enter();
    d.wait_for("new folder", |t| {
        t.session().cwd() == Some(&dir.0.join("sub dir")) && t.session().at_prompt()
    });
    assert_eq!(d.enter("echo \"%RTEST%\" %RTEST2%"), Entered::Sent);
    d.see_row("\"a & b 50% (x)\" two");
}

#[test]
fn cmd_runs_scripts_and_reports_exit_code() {
    let dir = Temp::new("d");
    std::fs::write(dir.0.join("go.ps1"), "param($n)\n\"script got $n\"\nexit 7\n").unwrap();
    let mut d = Driver::new(ShellKind::Cmd, Mode::Auto, &dir.0);
    assert_eq!(d.enter(".\\go.ps1 hello"), Entered::Redirected(Shell::PowerShell));
    d.see_row("script got hello");
    d.enter("echo code %ERRORLEVEL%");
    d.see_row("code 7");
    // `exit` typed directly must still bring state back and leave CMD open.
    d.enter("$env:RTEST3 = 'kept'; exit 4");
    d.enter("echo %RTEST3% %ERRORLEVEL%");
    d.see_row("kept 4");
}

#[test]
fn cmd_runs_bash() {
    let dir = Temp::new("e");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Suggest, &dir.0);
    // A backslash would be lost in Bash, so it is never offered.
    assert_eq!(d.enter("grep x a\\b"), Entered::Sent);
    if d.enter("export RBASH='x & y' && cd 'sub dir' && echo bash | tr a-z A-Z") == Entered::Sent {
        return; // No Git for Windows here.
    }
    d.0.enter();
    d.see_row("BASH");
    d.wait_for("new folder", |t| {
        t.session().cwd() == Some(&dir.0.join("sub dir")) && t.session().at_prompt()
    });
    d.enter("echo \"%RBASH%\"");
    d.see_row("\"x & y\"");
}

#[test]
fn native_cmd_lines_are_untouched() {
    let dir = Temp::new("f");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Auto, &dir.0);
    for (line, output) in [
        ("echo one& echo two", "two"),
        ("set RX=5", ""),
        ("echo [%RX%]", "[5]"),
        ("for %i in (a b) do @echo -%i-", "-b-"),
        ("if not exist nothere echo missing", "missing"),
    ] {
        assert_eq!(d.enter(line), Entered::Sent, "{line}");
        d.see_row(output);
    }
}

#[test]
fn cmd_history_and_declining() {
    let dir = Temp::new("g");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Auto, &dir.0);
    d.enter("$env:COMPUTERNAME.Length * 0 + 11");
    d.see_row("11");
    d.enter("cls");
    d.wait_for("clear", |t| {
        t.session().at_prompt() && t.session().screen().iter().all(|l| l != "11")
    });
    // Up twice recalls the redirected line, read back off the screen.
    d.0.key("\x1b[A");
    d.settle();
    d.0.key("\x1b[A");
    d.settle();
    d.see("inps $env:COMPUTERNAME");
    assert_eq!(d.0.enter(), Entered::Sent);
    d.see_row("11");

    // Retyping the original after a suggestion runs it as typed.
    d.0.set_mode(Mode::Suggest).unwrap();
    assert_eq!(d.enter("Get-Date"), Entered::Suggested(Shell::PowerShell));
    d.0.escape();
    assert_eq!(d.enter("Get-Date"), Entered::Sent);
    d.see("is not recognized");
}

#[test]
fn cmd_long_line_wraps() {
    let dir = Temp::new("h");
    let mut d = Driver::sized(ShellKind::Cmd, Mode::Suggest, &dir.0, 40);
    let long = format!("Write-Output ('{}').Length", "ab ".repeat(60));
    assert_eq!(d.enter(&long), Entered::Suggested(Shell::PowerShell));
    d.settle();
    // Forget what was typed, so the line must be read off the screen.
    d.0.key("\x1b[C");
    d.settle();
    let seen = d.0.session().input_line();
    assert_eq!(seen.as_deref(), Some(format!("inps {long}").as_str()));
    d.0.enter();
    d.see_row("180");
}

fn powershell(mode: Mode, name: &str, cases: &[(&str, &str)]) {
    let dir = Temp::new(name);
    let mut d = Driver::new(ShellKind::PowerShell, mode, &dir.0);
    for (line, output) in cases {
        d.enter(line);
        d.see_row(output);
    }
}

#[test]
fn powershell_runs_cmd_lines() {
    powershell(
        Mode::Auto,
        "i",
        &[
            ("echo [%OS%]", "[Windows_NT]"),
            ("if exist \"sub dir\" echo present", "present"),
            ("for %i in (a b) do @echo -%i-", "-b-"),
            ("echo \"q & 'é'\" %OS%", "\"q & 'é'\" Windows_NT"),
            // The folder changed inside CMD stays changed.
            ("cd /d \"sub dir\"", ""),
            ("Split-Path (Get-Location) -Leaf", "sub dir"),
        ],
    );
}

#[test]
fn powershell_translates_other_styles() {
    powershell(
        Mode::Auto,
        "j",
        &[
            ("set RPS=one two", ""),
            ("\"<$env:RPS>\"", "<one two>"),
            ("export RPS2=\"three\"", ""),
            ("\"<$env:RPS2>\"", "<three>"),
            ("Write-Output 5a && Write-Output 5b", "5b"),
        ],
    );
}

#[test]
fn powershell_leaves_its_own_lines_alone() {
    powershell(
        Mode::Auto,
        "k",
        &[
            ("1..3 | %{ $_ * 2 } | Measure-Object -Sum | % Sum", "12"),
            ("'100%OS%'", "100%OS%"),
            ("ls -Directory | % Name", "sub dir"),
            ("$a = 5; if ($a -eq 5) { 'five' }", "five"),
        ],
    );
}

#[test]
fn powershell_suggests_first() {
    let dir = Temp::new("l");
    let mut d = Driver::new(ShellKind::PowerShell, Mode::Suggest, &dir.0);
    d.enter("echo [%OS%]");
    d.see("incmd 'echo [%OS%]'");
    d.settle();
    assert!(!d.screen().contains("[Windows_NT]"), "must wait for a second Enter");
    d.0.enter();
    d.see_row("[Windows_NT]");
}

#[test]
fn closing_a_busy_tab_does_not_hang() {
    for shell in [ShellKind::Cmd, ShellKind::PowerShell] {
        let dir = Temp::new(if shell == ShellKind::Cmd { "m" } else { "n" });
        let mut d = Driver::new(shell, Mode::Off, &dir.0);
        d.enter(if shell == ShellKind::Cmd {
            "for /l %i in (0,0,1) do @echo flood"
        } else {
            "while (1) { 'flood' }"
        });
        d.see_row("flood");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(d);
            tx.send(()).unwrap();
        });
        rx.recv_timeout(Duration::from_secs(10)).expect("closing hung");
    }
}

#[test]
fn editing_keys_reach_the_shell() {
    let dir = Temp::new("o");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Suggest, &dir.0);
    d.0.type_text("echo abcX");
    d.0.backspace();
    d.0.key("\x1b[D");
    d.0.type_text("-");
    d.settle();
    assert_eq!(d.0.session().input_line().as_deref(), Some("echo ab-c"));
    d.0.enter();
    d.see_row("ab-c");
    assert_eq!(d.enter("print(\"py\" + 'thon')"), Entered::SuggestedPython);
    d.see("python -i -c \"print(\\\"py\\\" + 'thon')\"");
}

#[test]
fn sustained_output_and_resizing() {
    let dir = Temp::new("p");
    let mut d = Driver::new(ShellKind::Cmd, Mode::Off, &dir.0);
    d.enter("for /l %i in (1,1,3000) do @echo line %i");
    for i in 0..40 {
        d.0.resize(Size { cols: 60 + i, rows: 20 + i % 15 }).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    d.see_row("line 3000");
    d.wait_for("a prompt", |t| t.session().at_prompt());
}

#[test]
fn knows_when_a_shell_is_busy() {
    let dir = std::env::temp_dir();
    std::thread::scope(|scope| {
        for (shell, wait) in [
            (ShellKind::Cmd, "ping -n 60 127.0.0.1"),
            (ShellKind::PowerShell, "Start-Sleep 60"),
            (ShellKind::Bash, "sleep 60"),
        ] {
            let dir = &dir;
            scope.spawn(move || {
                let mut d = Driver::new(shell, Mode::Suggest, dir);
                assert!(!d.0.is_busy(), "{shell:?} at its prompt");
                d.enter(wait);
                d.wait_for("busy", Tab::is_busy);
                // Ctrl+C before the program has started would go unheard.
                std::thread::sleep(Duration::from_secs(1));
                d.0.key("\x03");
                d.wait_for("idle", |t| !t.is_busy());
                d.enter("exit");
                d.wait_for("exit", Tab::has_exited);
            });
        }
    });
}

#[test]
fn bash_reports_its_folder() {
    let dir = std::env::temp_dir().join("ricochet bash é");
    std::fs::create_dir_all(dir.join("in")).unwrap();
    let mut d = Driver::new(ShellKind::Bash, Mode::Suggest, &dir);
    let at = |t: &Tab, want: &Path| {
        t.session().cwd().and_then(|p| p.canonicalize().ok()) == want.canonicalize().ok()
    };
    d.wait_for("the starting folder", |t| at(t, &dir));
    d.enter("cd in");
    d.wait_for("the new folder", |t| at(t, &dir.join("in")));
    drop(d);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn enter_right_after_editing_is_still_checked() {
    let mut d = Driver::new(ShellKind::Cmd, Mode::Suggest, &std::env::temp_dir());
    for line in ["Get-Date", "Get-Host", "Get-Location", "Get-Process"] {
        // After an editing key the line is read from the screen, which lags behind.
        d.0.key("\x1b[F");
        assert_eq!(d.enter(line), Entered::Suggested(Shell::PowerShell), "{line}");
        d.0.escape();
    }
}

#[test]
fn tables_from_powershell_are_shown() {
    let mut d = Driver::new(ShellKind::Cmd, Mode::Auto, &std::env::temp_dir());
    // PowerShell holds tables back for a moment, and drops them on `exit`.
    d.enter("[pscustomobject]@{Alpha=11;Beta=22} | Select-Object Alpha, Beta");
    d.see_row("   11   22");
    d.enter("Get-Date; exit 7");
    d.enter("echo code %ERRORLEVEL%");
    d.see_row("code 7");
}
