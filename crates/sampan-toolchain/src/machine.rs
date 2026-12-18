//! What discovery knows about the computer. Tests build a fake one.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

#[derive(Debug, Clone)]
pub struct Machine {
    pub os: Os,
    pub home: PathBuf,
    /// Absolute locations such as `/usr/lib/jvm` are looked up below this
    /// directory. It is `/` except in tests.
    pub root: PathBuf,
    pub vars: HashMap<String, String>,
}

impl Machine {
    pub fn current() -> Self {
        let vars: HashMap<String, String> = std::env::vars().collect();
        let home = vars
            .get(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from)
            .unwrap_or_default();
        Machine {
            os: Os::current(),
            home,
            root: PathBuf::from("/"),
            vars,
        }
    }

    /// Adds the variables of the user's login shell.
    ///
    /// An app started from the Dock or Finder gets a bare `PATH`, so tools
    /// installed by Homebrew or SDKMAN would be invisible without this.
    pub fn with_login_shell(mut self) -> Self {
        if self.os == Os::Windows || self.vars.contains_key("SHLVL") {
            return self;
        }
        if let Some(shell_vars) = login_shell_vars(self.vars.get("SHELL").map(String::as_str)) {
            self.vars.extend(shell_vars);
        }
        self
    }

    pub fn var(&self, name: &str) -> Option<&str> {
        if self.os == Os::Windows {
            // Windows variable names are case-insensitive.
            return self
                .vars
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str());
        }
        self.vars.get(name).map(String::as_str)
    }

    pub fn var_path(&self, name: &str) -> Option<PathBuf> {
        self.var(name).filter(|v| !v.trim().is_empty()).map(PathBuf::from)
    }

    pub fn path_dirs(&self) -> Vec<PathBuf> {
        self.var("PATH")
            .map(|p| std::env::split_paths(p).collect())
            .unwrap_or_default()
    }

    /// Maps an absolute Unix location into `root`.
    pub fn at(&self, absolute: &str) -> PathBuf {
        self.root.join(absolute.trim_start_matches('/'))
    }

    pub fn exe(&self, name: &str) -> String {
        if self.os == Os::Windows {
            format!("{name}.exe")
        } else {
            name.to_owned()
        }
    }
}

/// Directories directly below `dir`, sorted by name.
pub(crate) fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    found.sort();
    found
}

fn login_shell_vars(shell: Option<&str>) -> Option<HashMap<String, String>> {
    const MARK: &str = "__sampan_env__";
    let mut child = Command::new(shell.unwrap_or("/bin/sh"))
        .args(["-l", "-i", "-c", &format!("printf {MARK}; /usr/bin/env -0")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    // A prompt framework that waits for input must not hold up the launch.
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    parse_env(&String::from_utf8_lossy(&reader.join().ok()?), MARK)
}

fn parse_env(output: &str, mark: &str) -> Option<HashMap<String, String>> {
    let (_, env) = output.rsplit_once(mark)?;
    let vars = env
        .split('\0')
        .filter_map(|entry| entry.split_once('='))
        .filter(|(k, _)| !matches!(*k, "_" | "PWD" | "OLDPWD" | "SHLVL"))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    Some(vars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_greetings_before_the_marker_are_ignored() {
        let vars = parse_env(
            "Welcome back!\nX=1\n@@PATH=/opt/bin:/bin\0MULTI=a\nb\0_=x\0",
            "@@",
        )
        .unwrap();
        assert_eq!(vars["PATH"], "/opt/bin:/bin");
        assert_eq!(vars["MULTI"], "a\nb");
        assert!(!vars.contains_key("X") && !vars.contains_key("_"));
    }
}
