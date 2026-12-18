//! Works out which shell a line typed at a CMD prompt was written for.
//!
//! PowerShell lines are checked inside PowerShell by `shell/ricochet.ps1`,
//! which can use PowerShell's own parser. CMD has nothing similar, so its lines
//! are checked here. The rule is to leave a line alone unless sure.

#![forbid(unsafe_code)]

/// A shell that can run a line on behalf of CMD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    PowerShell,
    Bash,
}

impl Shell {
    /// The CMD macro that runs a line in this shell.
    pub fn prefix(self) -> &'static str {
        match self {
            Shell::PowerShell => "inps",
            Shell::Bash => "inbash",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict<'a> {
    /// Send it to CMD unchanged.
    Native,
    /// Already carries a prefix (accepted suggestion or recalled from history).
    Prefixed { shell: Shell, body: &'a str },
    /// Written for another shell.
    Foreign { shell: Shell, destructive: bool },
    /// Python source rather than a command.
    Python,
}

/// What exists on this machine.
pub trait Lookup {
    /// Whether CMD could run `name` as a program, script or macro.
    fn is_program(&self, name: &str) -> bool;
    fn has_bash(&self) -> bool;
}

const CMD_BUILTINS: &[&str] = &[
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir", "echo",
    "endlocal", "erase", "exit", "for", "ftype", "goto", "if", "md", "mkdir", "mklink", "move",
    "path", "pause", "popd", "prompt", "pushd", "rd", "rem", "ren", "rename", "rmdir", "set",
    "setlocal", "shift", "start", "time", "title", "type", "ver", "verify", "vol",
];

/// Approved PowerShell verbs people actually type, so `docker-compose` or
/// `apt-get` is never mistaken for a cmdlet.
const VERBS: &[&str] = &[
    "add",
    "clear",
    "compare",
    "compress",
    "connect",
    "convert",
    "convertfrom",
    "convertto",
    "copy",
    "debug",
    "disable",
    "disconnect",
    "enable",
    "enter",
    "exit",
    "expand",
    "export",
    "find",
    "foreach",
    "format",
    "get",
    "group",
    "import",
    "initialize",
    "install",
    "invoke",
    "join",
    "measure",
    "mount",
    "move",
    "new",
    "out",
    "pop",
    "publish",
    "push",
    "read",
    "receive",
    "register",
    "remove",
    "rename",
    "repair",
    "reset",
    "resize",
    "resolve",
    "restart",
    "restore",
    "resume",
    "save",
    "search",
    "select",
    "send",
    "set",
    "show",
    "sort",
    "split",
    "start",
    "stop",
    "submit",
    "suspend",
    "sync",
    "tee",
    "test",
    "trace",
    "unblock",
    "uninstall",
    "unregister",
    "update",
    "use",
    "wait",
    "where",
    "write",
];

/// PowerShell aliases with no CMD meaning.
const PS_ALIASES: &[&str] = &[
    "cat", "clc", "cp", "gal", "gc", "gci", "gcm", "gi", "gm", "gps", "gsv", "gwmi", "history",
    "iex", "irm", "iwr", "ls", "mv", "ni", "ps", "pwd", "ri", "rm", "sajb", "sls", "sleep", "spps",
];

const UNIX_TOOLS: &[&str] = &[
    "awk",
    "basename",
    "chmod",
    "cut",
    "df",
    "diff",
    "dirname",
    "du",
    "env",
    "export",
    "file",
    "grep",
    "head",
    "less",
    "ln",
    "md5sum",
    "nl",
    "printf",
    "sed",
    "seq",
    "sha256sum",
    "source",
    "tail",
    "tar",
    "tee",
    "touch",
    "tr",
    "uname",
    "uniq",
    "wc",
    "which",
    "xargs",
];

const DESTRUCTIVE: &[&str] = &[
    "rm", "ri", "del", "erase", "rd", "rmdir", "mv", "move", "cp", "copy", "clc", "dd", "shred",
    "truncate", "tee", "mi", "ci", "cpi", "sc", "si", "ni", "iex",
];
const DESTRUCTIVE_VERBS: &[&str] = &[
    "clear",
    "copy",
    "disable",
    "format",
    "initialize",
    "move",
    "out",
    "remove",
    "rename",
    "reset",
    "restart",
    "restore",
    "set",
    "stop",
    "uninstall",
    "invoke",
    "tee",
];

pub fn classify_cmd<'a>(line: &'a str, lookup: &dyn Lookup) -> Verdict<'a> {
    let line = line.trim();
    let Some(first) = first_word(line) else {
        return Verdict::Native;
    };
    let lower = first.to_ascii_lowercase();

    for shell in [Shell::PowerShell, Shell::Bash] {
        if lower == shell.prefix() {
            return Verdict::Prefixed { shell, body: line[first.len()..].trim_start() };
        }
    }
    let foreign = |shell| Verdict::Foreign { shell, destructive: is_destructive(line) };

    // Unambiguous PowerShell. The one CMD reading of a leading `$` or `[` is a
    // program with that name, so check for it.
    let looks_ps = is_ps_variable(line)
        || line.starts_with("@(")
        || line.starts_with("@{")
        || line.starts_with("& ")
        || is_ps_type(line);
    if looks_ps && !lookup.is_program(&lower) {
        return foreign(Shell::PowerShell);
    }
    if lower.trim_matches('"').ends_with(".ps1") {
        return foreign(Shell::PowerShell);
    }
    // Runs in CMD, but prints the text instead of the value.
    if lower == "echo" && is_ps_variable(line[first.len()..].trim_start()) {
        return foreign(Shell::PowerShell);
    }
    // `cd ~` fails in CMD and works in PowerShell.
    if lower == "cd" && line[first.len()..].trim_start().starts_with('~') {
        return foreign(Shell::PowerShell);
    }

    let bare = lower.trim_start_matches('@');
    if CMD_BUILTINS.iter().any(|b| {
        // CMD accepts `cd..`, `cd\`, `echo.` and `dir/s`.
        bare.strip_prefix(b)
            .is_some_and(|r| r.is_empty() || r.starts_with(['.', '\\', '/', ':', '(', '=']))
    }) {
        return Verdict::Native;
    }
    if is_python(line) && !lookup.is_program(&lower) {
        return Verdict::Python;
    }
    if lookup.is_program(first) {
        return Verdict::Native;
    }

    if let Some((verb, noun)) = lower.split_once('-')
        && VERBS.contains(&verb)
        && !noun.is_empty()
        && noun.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return foreign(Shell::PowerShell);
    }
    // Bash would eat the backslashes in a Windows path.
    let bash_ok = lookup.has_bash() && !line.contains('\\');
    if bash_ok && (UNIX_TOOLS.contains(&lower.as_str()) || is_assignment(first)) {
        return foreign(Shell::Bash);
    }
    if PS_ALIASES.contains(&lower.as_str()) {
        let unix_flags = line.split_whitespace().skip(1).any(is_unix_flag);
        if unix_flags && bash_ok {
            return foreign(Shell::Bash);
        }
        if !unix_flags {
            return foreign(Shell::PowerShell);
        }
    }
    Verdict::Native
}

/// Whether the line could delete or overwrite something. Errs towards yes.
pub fn is_destructive(line: &str) -> bool {
    if line.contains('>') {
        return true;
    }
    line.split(|c: char| c.is_whitespace() || "|;&(){}`\"'".contains(c)).any(|word| {
        let word = word.to_ascii_lowercase();
        DESTRUCTIVE.contains(&word.as_str())
            || word
                .split_once('-')
                .is_some_and(|(v, n)| !n.is_empty() && DESTRUCTIVE_VERBS.contains(&v))
            || [".delete(", "::delete", "-delete", "--force", "--hard"]
                .iter()
                .any(|s| word.contains(s))
            || word.ends_with(".delete")
            || word.ends_with("::writealltext")
    })
}

fn first_word(line: &str) -> Option<&str> {
    if line.starts_with("& ") {
        return Some("&");
    }
    let end = if let Some(rest) = line.strip_prefix('"') {
        rest.find('"').map_or(line.len(), |i| i + 2)
    } else {
        line.find(|c: char| c.is_whitespace() || "|&<>;".contains(c)).unwrap_or(line.len())
    };
    (end > 0).then(|| &line[..end])
}

fn is_ps_variable(text: &str) -> bool {
    text.strip_prefix('$').is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_alphabetic() || "_({".contains(c))
    })
}

fn is_ps_type(line: &str) -> bool {
    line.strip_prefix('[').and_then(|rest| rest.split_once(']')).is_some_and(|(name, after)| {
        !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || ".[".contains(c))
            && ["::", "@{", "@(", "$", "\"", "'", "("].iter().any(|s| after.starts_with(s))
    })
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn is_unix_flag(word: &str) -> bool {
    word.starts_with("--")
        || word.strip_prefix('-').is_some_and(|f| {
            (1..=4).contains(&f.len()) && f.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

fn is_python(line: &str) -> bool {
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some("import"), Some(name), next) => {
            name.trim_end_matches(',')
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.".contains(c))
                && (name.ends_with(',') || matches!(next, None | Some("as")))
        }
        (Some("from"), Some(_), Some("import")) => true,
        (Some("def" | "class"), Some(_), _) => line.ends_with(':'),
        _ => line.starts_with("print(") && line.ends_with(')'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Lookup for Fake {
        fn is_program(&self, name: &str) -> bool {
            [
                "git",
                "python",
                "npm",
                "curl",
                "docker-compose",
                "find",
                "sort",
                ".\\build.bat",
                "code",
            ]
            .contains(&name.trim_matches('"').to_ascii_lowercase().as_str())
        }
        fn has_bash(&self) -> bool {
            true
        }
    }

    fn shell(line: &str) -> Option<Shell> {
        match classify_cmd(line, &Fake) {
            Verdict::Foreign { shell, .. } => Some(shell),
            _ => None,
        }
    }

    #[test]
    fn powershell_lines() {
        for line in [
            "Get-ChildItem",
            "get-childitem | Sort-Object Length",
            "$env:PATH",
            "$x = 5",
            ".\\build.ps1",
            ".\\build.ps1 -Release",
            "\"C:\\my dir\\a.ps1\" arg",
            "ls",
            "cat a.txt",
            "[Math]::Round(1.5)",
            "[pscustomobject]@{A=1}",
            "& \"C:\\a b.exe\"",
            "echo $env:PATH",
            "cd ~",
            "cd ~\\src",
            "rm a\\b",
            "@(1,2).Count",
            "$(Get-Date)",
            "pwd",
            "ConvertTo-Json @{a=1}",
            "Get-Date;pwd",
        ] {
            assert_eq!(shell(line), Some(Shell::PowerShell), "{line}");
        }
    }

    #[test]
    fn bash_lines() {
        for line in
            ["ls -la", "rm -rf build", "export X=1", "FOO=1 python a.py", "grep -r x .", "touch a"]
        {
            assert_eq!(shell(line), Some(Shell::Bash), "{line}");
        }
    }

    #[test]
    fn untouched_lines() {
        for line in [
            "",
            "   ",
            "dir",
            "dir /s /b",
            "dir/s",
            "cd..",
            "cd\\",
            "cd /d D:\\x",
            "echo.",
            "echo hi",
            "echo $5 off",
            "echo %PATH%",
            "set X=1",
            "set",
            "git commit -m \"Get-Date\"",
            "git push --force",
            "python -c \"import os\"",
            "npm i && npm start",
            "curl -I http://x",
            "docker-compose up",
            "docker-compose-x up",
            "for %i in (*) do echo %i",
            "if exist a del a",
            "@echo off",
            ":: note",
            "rem Get-Date",
            ".\\build.bat",
            "apt-get install x",
            "type a.txt | find \"x\"",
            "sort a.txt",
            "pre-commit run",
            "nosuchthing",
            "rm -rf a\\b",
            "(dir)",
            "code .",
            "run.ps1x",
            "copy a b",
            "start notepad",
            "É",
            "\"unterminated",
        ] {
            assert_eq!(classify_cmd(line, &Fake), Verdict::Native, "{line}");
        }
    }

    #[test]
    fn python_lines() {
        for line in [
            "import os",
            "import os, sys",
            "import numpy as np",
            "from a import b",
            "print('hi')",
            "def f(x):",
        ] {
            assert_eq!(classify_cmd(line, &Fake), Verdict::Python, "{line}");
        }
    }

    #[test]
    fn prefixes() {
        assert_eq!(
            classify_cmd("inps  $x | ft", &Fake),
            Verdict::Prefixed { shell: Shell::PowerShell, body: "$x | ft" }
        );
        assert_eq!(
            classify_cmd("inbash", &Fake),
            Verdict::Prefixed { shell: Shell::Bash, body: "" }
        );
    }

    #[test]
    fn destructive_lines() {
        for line in [
            "Remove-Item a",
            "ls | rm",
            "rm -rf x",
            "gci | % { $_.Delete() }",
            "Get-Date > a",
            "Set-Content a b",
            "[IO.File]::Delete('a')",
            "Stop-Process -Name x",
            "gci|ri",
        ] {
            assert!(is_destructive(line), "{line}");
        }
        for line in ["Get-ChildItem", "$env:PATH", "ls -la", "grep remove a", "Get-Date"] {
            assert!(!is_destructive(line), "{line}");
        }
    }

    #[test]
    fn never_panics() {
        // Small deterministic generator; enough to hit odd slicing.
        let parts = [
            "$", "[", "]", "::", "\"", "é", "-", " ", "ps1", ".", "a", "@{", "& ", "=", "😀",
            "inps", "|",
        ];
        let mut seed = 12345u64;
        for _ in 0..20_000 {
            let mut line = String::new();
            for _ in 0..seed % 8 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                line.push_str(parts[(seed >> 33) as usize % parts.len()]);
            }
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 1;
            classify_cmd(&line, &Fake);
        }
    }
}
