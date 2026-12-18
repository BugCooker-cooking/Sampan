//! Starting git.

use crate::error::{Error, Result, Why};
use crate::{Repository, text};
use parking_lot::Mutex;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

pub struct Git {
    pub program: PathBuf,
    /// What programs need that were started from the desktop: above all a
    /// `PATH` with the programs that hooks and credentials use.
    pub vars: Vec<(String, String)>,
}

/// These would lead git to another repository.
const MISLEADING: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

const NOWHERE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

/// The oldest version that understands what it is told here.
const OLDEST: (u32, u32) = (2, 26);

impl Git {
    /// Such as `2.54.0`, and whether that is new enough.
    pub fn version(&self) -> Result<(String, bool)> {
        let output = self.command(Path::new(".")).arg("--version").output()?;
        let said = text(&output.stdout);
        let version = said.split_whitespace().nth(2).unwrap_or_default().to_owned();
        let mut numbers = version.split('.').map_while(|n| n.parse::<u32>().ok());
        let (major, minor) = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
        Ok((version, (major, minor) >= OLDEST))
    }

    pub fn command(&self, folder: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.current_dir(folder).envs(self.vars.iter().cloned());
        for var in MISLEADING {
            command.env_remove(var);
        }
        command
            // Reasons are found by what git says.
            .env("LANGUAGE", "en")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        no_window(&mut command);
        command
    }

    fn start(&self, command: &mut Command) -> Result<Child> {
        command.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound if !self.program.exists() => Error::NoGit,
            _ => e.into(),
        })
    }
}

/// Something the user has asked for, while it happens.
pub struct Running {
    /// Hears the commands, and what git says about them.
    said: Box<dyn Fn(&str) + Send + Sync>,
    /// How git can ask for passwords, see [`crate::ask`].
    vars: Vec<(String, String)>,
    child: Mutex<Option<u32>>,
    cancelled: AtomicBool,
}

impl Running {
    pub fn new(vars: Vec<(String, String)>, said: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Running {
            said: Box::new(said),
            vars,
            child: Mutex::default(),
            cancelled: AtomicBool::new(false),
        }
    }

    pub fn quietly() -> Self {
        Self::new(Vec::new(), |_| {})
    }

    /// Ends git. What it has done so far stays.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.child.lock() {
            end(pid);
        }
    }

    fn say(&self, line: &str) {
        (self.said)(line);
    }

    /// Runs a command to its end and returns what it has printed.
    pub(crate) fn run(&self, git: &Git, mut command: Command, input: &[u8]) -> Result<String> {
        command.envs(self.vars.iter().cloned());
        command.stdin(Stdio::piped());
        own_group(&mut command);
        self.say(&format!("$ {}", shown(&command)));
        let mut child = {
            // Whoever cancels sees either the flag here or the process.
            let mut running = self.child.lock();
            if self.cancelled.load(Ordering::SeqCst) {
                return Err(cancelled());
            }
            let child = git.start(&mut command)?;
            *running = Some(child.id());
            child
        };
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (out, err) = std::thread::scope(|scope| {
            scope.spawn(move || stdin.map(|mut pipe| pipe.write_all(input)));
            let err = scope.spawn(|| stderr.map(|pipe| self.listen(pipe)).unwrap_or_default());
            let out = stdout.map(|pipe| self.listen(pipe)).unwrap_or_default();
            (out, err.join().unwrap_or_default())
        });
        let status = child.wait();
        *self.child.lock() = None;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(cancelled());
        }
        if status?.success() {
            return Ok(out);
        }
        // Conflicts are reported on one, everything else on the other.
        Err(Error::refused(&format!("{out}\n{err}")))
    }

    /// Passes on every line, also those that progress writes over each other.
    fn listen(&self, mut pipe: impl Read) -> String {
        let (mut all, mut from) = (Vec::new(), 0);
        let mut buffer = [0u8; 8 * 1024];
        while let Ok(n) = pipe.read(&mut buffer)
            && n > 0
        {
            all.extend_from_slice(&buffer[..n]);
            while let Some(end) = all[from..].iter().position(|b| matches!(b, b'\n' | b'\r')) {
                self.say(text(&all[from..from + end]).trim_end());
                from += end + 1;
            }
        }
        if from < all.len() {
            self.say(text(&all[from..]).trim_end());
        }
        text(&all)
    }
}

fn cancelled() -> Error {
    Error::Refused {
        why: Why::Cancelled,
        message: "cancelled".into(),
    }
}

/// A command as it would be typed. Without what is only there for us.
fn shown(command: &Command) -> String {
    let mut words = vec!["git".to_owned()];
    let mut args = command.get_args().map(|a| a.to_string_lossy());
    while let Some(arg) = args.next() {
        match &*arg {
            "-c" => drop(args.next()),
            "--literal-pathspecs" | "--pathspec-file-nul" => {}
            plain if !plain.is_empty() && !plain.contains([' ', '"', '\'', '\n', '*']) => {
                words.push(without_password(plain));
            }
            other => words.push(format!("\"{}\"", other.replace('\n', " "))),
        }
    }
    words.join(" ")
}

/// An address can contain a password, or a token in the place of a name.
fn without_password(word: &str) -> String {
    let Some((scheme, rest)) = word.split_once("://") else {
        return word.to_owned();
    };
    let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    match server.rsplit_once('@') {
        Some((who, host)) => {
            let name = who.split_once(':').map(|(name, _)| format!("{name}:"));
            format!("{scheme}://{}***@{host}{path}", name.unwrap_or_default())
        }
        None => word.to_owned(),
    }
}

impl Repository {
    /// Reads something. Nothing that the repository brings along is run, and
    /// nothing is downloaded: this also happens without being asked for.
    pub fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.read_with(args, b"")
    }

    pub(crate) fn read_with(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        self.read_in(None, args, input)
    }

    /// With `index`, a copy of the index that may be changed.
    pub(crate) fn read_in(&self, index: Option<&Path>, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut command = self.git.command(&self.top);
        command.envs(index.map(|path| ("GIT_INDEX_FILE", path)));
        command
            // Files of a partial clone would be fetched, with any program.
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "none")
            .args(["--literal-pathspecs", "--no-optional-locks"])
            .args(["-c", "core.quotePath=false"])
            .args(["-c", &format!("core.hooksPath={NOWHERE}")])
            .args(["-c", "log.showSignature=false"])
            .args(["-c", "i18n.logOutputEncoding=UTF-8"]);
        for setting in self.silenced() {
            command.arg("-c").arg(setting);
        }
        command.args(args);
        if !input.is_empty() {
            command.stdin(Stdio::piped());
        }
        let mut child = self.git.start(&mut command)?;
        let stdin = child.stdin.take();
        let output = std::thread::scope(|scope| {
            scope.spawn(move || stdin.map(|mut pipe| pipe.write_all(input)));
            child.wait_with_output()
        })?;
        match output.status.success() {
            true => Ok(output.stdout),
            false => Err(Error::refused(&text(&output.stderr))),
        }
    }

    /// Does what the user has asked for, like a terminal would.
    pub(crate) fn act(&self, running: &Running, args: &[&str]) -> Result<String> {
        self.act_with(running, args, b"")
    }

    pub(crate) fn act_with(&self, running: &Running, args: &[&str], input: &[u8]) -> Result<String> {
        let mut command = self.git.command(&self.top);
        // Messages are complete already, and there is no terminal for an editor.
        command.env("GIT_EDITOR", ":").env("GIT_SEQUENCE_EDITOR", ":");
        // Otherwise git makes up an address from the name of the computer, and
        // only says so in a place where nobody looks.
        command.args(["-c", "user.useConfigOnly=true"]);
        command.args(["-c", "core.quotePath=false"]).args(args);
        running.run(&self.git, command, input)
    }

    /// For commands that take many paths, which a command line cannot hold.
    pub(crate) fn act_on(&self, running: &Running, args: &[&str], paths: &[String]) -> Result<String> {
        // Only here: commands that git starts itself rely on special paths.
        let mut all = vec!["--literal-pathspecs"];
        all.extend(args);
        all.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        self.act_with(running, &all, paths.join("\0").as_bytes())
    }

    /// What to say instead of settings of this repository that name programs.
    /// A folder that was unpacked or copied can contain any settings.
    fn silenced(&self) -> Vec<String> {
        let times = ["config", "config.worktree"].map(|name| {
            let file = [&self.common, &self.dir].map(|dir| std::fs::metadata(dir.join(name)));
            file.into_iter().flatten().filter_map(|m| m.modified().ok()).max()
        });
        let changed: Option<SystemTime> = times.into_iter().flatten().max();
        let mut known = self.silenced.lock();
        if let Some((read, list)) = &*known
            && *read == changed
        {
            return list.clone();
        }
        let mut command = self.git.command(&self.top);
        // Only lists, and runs nothing.
        command.args(["config", "--list", "--includes", "--show-scope", "-z"]);
        let Ok(output) = self
            .git
            .start(&mut command)
            .and_then(|c| Ok(c.wait_with_output()?))
        else {
            return Vec::new();
        };
        let list = programs(&text(&output.stdout));
        *known = Some((changed, list.clone()));
        list
    }
}

/// Reads scopes and settings in turns, and returns what switches off those
/// of the repository itself that name a program.
fn programs(list: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = list.split('\0');
    while let (Some(scope), Some(setting)) = (rest.next(), rest.next()) {
        if !matches!(scope, "local" | "worktree") {
            continue;
        }
        let (key, value) = setting.split_once('\n').unwrap_or((setting, "true"));
        let is_switch = matches!(
            value.to_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off" | "0" | "1"
        );
        let last = key.rsplit('.').next().unwrap_or_default();
        match key.split('.').next().unwrap_or_default() {
            "filter" if matches!(last, "clean" | "smudge" | "process") => {
                out.push(format!("{key}="));
            }
            // A missing filter would be an error otherwise.
            "filter" if last == "required" => out.push(format!("{key}=false")),
            "core" if last == "fsmonitor" && !is_switch => out.push(format!("{key}=false")),
            "gpg" if last == "program" => out.push(format!("{key}=")),
            _ => {}
        }
    }
    out
}

/// Puts git into a group of its own, so that it ends with what it has started.
fn own_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let _ = command;
}

/// Keeps Windows from opening a console window for a command line program.
pub fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = command;
}

fn end(pid: u32) {
    #[cfg(unix)]
    // SAFETY: only sends a signal. The group was created by `own_group`.
    unsafe {
        libc::killpg(pid as libc::pid_t, libc::SIGTERM);
    }
    #[cfg(windows)]
    {
        let mut command = Command::new("taskkill");
        command.args(["/PID", &pid.to_string(), "/T", "/F"]);
        no_window(&mut command);
        let _ = command.output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_that_name_programs_are_switched_off() {
        let list = [
            ("global", "filter.lfs.clean\ngit-lfs clean -- %f"),
            ("local", "filter.lfs.clean\ntouch /tmp/x"),
            ("local", "filter.a.b.process\nevil"),
            ("local", "filter.lfs.required\ntrue"),
            ("local", "core.fsmonitor\n/tmp/evil"),
            ("worktree", "gpg.ssh.program\nevil"),
            ("local", "remote.origin.url\nssh://git@example.com/a\nb"),
            ("local", "core.bare"),
        ];
        let text: String = list.iter().map(|(s, v)| format!("{s}\0{v}\0")).collect();
        assert_eq!(
            programs(&text),
            [
                "filter.lfs.clean=",
                "filter.a.b.process=",
                "filter.lfs.required=false",
                "core.fsmonitor=false",
                "gpg.ssh.program=",
            ]
        );
        assert!(programs("local\0core.fsmonitor\ntrue\0").is_empty());
    }

    #[test]
    fn commands_are_shown_as_they_would_be_typed() {
        let mut command = Command::new("/usr/bin/git");
        command.args(["--literal-pathspecs", "-c", "core.quotePath=false"]);
        command.args(["commit", "-m", "two words", ""]);
        assert_eq!(shown(&command), r#"git commit -m "two words" """#);
    }

    #[test]
    fn passwords_are_not_shown() {
        for (address, shown) in [
            (
                "https://li:secret@example.com/a.git",
                "https://li:***@example.com/a.git",
            ),
            (
                "https://token@example.com/a@b.git",
                "https://***@example.com/a@b.git",
            ),
            ("https://example.com/a@b.git", "https://example.com/a@b.git"),
            ("git@example.com:a/b.git", "git@example.com:a/b.git"),
        ] {
            assert_eq!(without_password(address), shown);
        }
    }
}
