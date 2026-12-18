//! What is installed on this machine.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use ricochet_smart::Lookup;

pub struct Machine {
    pub powershell: PathBuf,
    pub bash: Option<PathBuf>,
    extensions: Vec<String>,
    /// CMD macros the user has, saved by `init.cmd`.
    macros: PathBuf,
}

impl Machine {
    pub fn detect(macros: PathBuf) -> Self {
        let windows = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
        // Not `bash` from PATH: that is often WSL's, which sees other files.
        let mut candidates: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(env::var_os)
            .map(|p| Path::new(&p).join(r"Git\bin\bash.exe"))
            .collect();
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            candidates.push(Path::new(&local).join(r"Programs\Git\bin\bash.exe"));
        }
        if let Some(git) = on_path("git.exe") {
            candidates.extend(git.ancestors().nth(2).map(|d| d.join(r"bin\bash.exe")));
        }
        Self {
            powershell: on_path("pwsh.exe")
                .unwrap_or_else(|| windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")),
            bash: candidates.into_iter().find(|p| p.is_file()),
            extensions: env::var("PATHEXT")
                .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
                .split(';')
                .filter(|e| !e.is_empty())
                .map(str::to_owned)
                .collect(),
            macros,
        }
    }

    fn exists(&self, path: &Path) -> bool {
        if path.extension().is_some() && path.is_file() {
            return true;
        }
        self.extensions.iter().any(|ext| {
            let mut name = path.as_os_str().to_owned();
            name.push(ext);
            Path::new(&name).is_file()
        })
    }

    fn is_macro(&self, name: &str) -> bool {
        let text = fs::read(&self.macros).unwrap_or_default();
        String::from_utf8_lossy(&text)
            .lines()
            .filter_map(|line| line.split_once('='))
            .any(|(defined, _)| defined.eq_ignore_ascii_case(name))
    }
}

impl Lookup for Machine {
    fn is_program(&self, name: &str) -> bool {
        let name = name.trim_matches('"');
        if name.is_empty() || name.contains(['*', '?', '<', '>', '|', '\0']) {
            return false;
        }
        if name.contains(['\\', '/', ':']) {
            return self.exists(Path::new(name));
        }
        self.is_macro(name) || path_dirs().iter().any(|dir| self.exists(&dir.join(name)))
    }

    fn has_bash(&self) -> bool {
        self.bash.is_some()
    }
}

fn path_dirs() -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).filter(|d| d.is_absolute()).collect()
}

fn on_path(name: &str) -> Option<PathBuf> {
    path_dirs().into_iter().map(|dir| dir.join(name)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ricochet_smart::classify_cmd;
    use std::time::Instant;

    /// Prints how long a check takes: `cargo test --release -- --ignored --nocapture check_time`
    #[test]
    #[ignore = "measurement"]
    fn check_time() {
        let machine = Machine::detect("none".into());
        for line in ["Get-ChildItem | sort Length", "git status", "nosuchcommand x", "dir"] {
            let mut times: Vec<_> = (0..200)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(classify_cmd(line, &machine));
                    start.elapsed()
                })
                .collect();
            times.sort();
            println!("{line}: median {:?}, worst {:?}", times[100], times[199]);
        }
    }
}
