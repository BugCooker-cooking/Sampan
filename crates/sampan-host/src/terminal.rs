//! Terminals, so that Git, Claude Code and the rest run inside the IDE.

use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::run::Utf8Stream;
use crate::{Project, Shared};
use parking_lot::Mutex;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::Duration;

struct Terminal {
    project: u32,
    owner: Weak<Project>,
    pid: Option<u32>,
    master: Box<dyn MasterPty + Send>,
    input: Arc<Mutex<Box<dyn Write + Send>>>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
}

impl Terminal {
    fn close(mut self) {
        // The login shell and the foreground job can have separate process
        // groups. Closing the shell alone leaves a CLI waiting on the PTY.
        #[cfg(unix)]
        if let Some(foreground) = self.master.process_group_leader()
            && Some(foreground as u32) != self.pid
        {
            crate::run::kill_tree(foreground as u32, true);
        }
        if let Some(pid) = self.pid {
            crate::run::kill_tree(pid, true);
            // The process handle also works if taskkill was unavailable.
            #[cfg(windows)]
            let _ = self.killer.kill();
        } else {
            let _ = self.killer.kill();
        }
    }
}

#[derive(Default)]
pub struct Terminals {
    next: AtomicU32,
    open: Mutex<HashMap<u32, Terminal>>,
}

fn failed(e: impl std::fmt::Display) -> HostError {
    HostError::new(ErrorCode::Io, e.to_string())
}

impl Terminals {
    pub(crate) fn open(
        &self,
        project: &Arc<Project>,
        dir: &Path,
        columns: u16,
        rows: u16,
        mut command: CommandBuilder,
    ) -> Result<u32> {
        if !dir.is_dir() {
            return Err(HostError::not_found(dir.display()));
        }
        let size = PtySize {
            rows: rows.max(2),
            cols: columns.max(10),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).map_err(failed)?;
        command.cwd(dir);
        // Directly launched CLIs have no shell to correct the PWD inherited
        // from the IDE. Their logical workspace must match the actual cwd.
        command.env("PWD", dir);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "Sampan");
        let mut output = pair.master.try_clone_reader().map_err(failed)?;
        let input = pair.master.take_writer().map_err(failed)?;
        let mut open = self.open.lock();
        if project.is_closed() {
            return Err(HostError::new(ErrorCode::Gone, "the project has closed"));
        }
        let mut child = pair.slave.spawn_command(command).map_err(failed)?;
        drop(pair.slave);
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        open.insert(
            id,
            Terminal {
                project: project.id,
                owner: Arc::downgrade(project),
                pid: child.process_id(),
                master: pair.master,
                input: Arc::new(Mutex::new(input)),
                killer: child.clone_killer(),
            },
        );

        drop(open);
        let shared = project.shared.clone();
        let sink = shared.sink.clone();
        let project = Arc::downgrade(project);
        let (finished, drained) = mpsc::channel();
        std::thread::spawn(move || {
            let mut decoder = Utf8Stream::default();
            let mut buffer = [0u8; 16 * 1024];
            while let Ok(n) = output.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                let text = decoder.push(&buffer[..n]);
                if !text.is_empty() {
                    sink.send(Event::TerminalOutput { terminal: id, text });
                }
            }
            let _ = finished.send(());
        });
        // Wait independently of the reader. A background job can hold on
        // to the slave long after its parent has exited, and ConPTY may
        // need the master to be dropped before the reader sees EOF.
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|status| status.exit_code());
            let terminal = shared.terminals.open.lock().remove(&id);
            if let Some(project) = project.upgrade() {
                project.terminal_ended(id);
            }
            drop(terminal);
            let _ = drained.recv_timeout(Duration::from_millis(500));
            shared.sink.send(Event::TerminalClosed { terminal: id, code });
        });
        Ok(id)
    }

    pub fn write(&self, id: u32, text: &str) -> Result<()> {
        let input = self
            .open
            .lock()
            .get(&id)
            .map(|t| t.input.clone())
            .ok_or_else(|| HostError::not_found("the terminal"))?;
        let mut input = input.lock();
        input.write_all(text.as_bytes())?;
        Ok(input.flush()?)
    }

    pub fn resize(&self, id: u32, columns: u16, rows: u16) -> Result<()> {
        let open = self.open.lock();
        let Some(terminal) = open.get(&id) else {
            // The PTY is removed before the last bytes drain and the UI
            // learns about the exit. A queued layout update is then a no-op.
            // IDs are issued consecutively under this lock, starting at one.
            if id != 0 && id <= self.next.load(Ordering::Relaxed) {
                return Ok(());
            }
            return Err(HostError::not_found("the terminal"));
        };
        let size = PtySize {
            rows: rows.max(2),
            cols: columns.max(10),
            pixel_width: 0,
            pixel_height: 0,
        };
        terminal.master.resize(size).map_err(failed)
    }

    pub fn close(&self, id: u32) {
        let terminal = self.open.lock().remove(&id);
        if let Some(terminal) = terminal {
            let owner = terminal.owner.upgrade();
            terminal.close();
            if let Some(project) = owner {
                project.terminal_ended(id);
            }
        }
    }

    pub(crate) fn close_project(&self, project: u32) {
        let terminals: Vec<_> = self.open.lock().extract_if(|_, t| t.project == project).collect();
        for (_, terminal) in terminals {
            terminal.close();
        }
    }

    pub fn close_all(&self) {
        let terminals = std::mem::take(&mut *self.open.lock());
        for (_, terminal) in terminals {
            terminal.close();
        }
    }
}

pub(crate) fn shell(shared: &Shared) -> CommandBuilder {
    let mut command = if cfg!(windows) {
        let machine = shared.machine();
        // Do not let CreateProcess search the terminal's working directory.
        let pwsh = machine
            .path_dirs()
            .into_iter()
            .filter(|p| p.is_absolute())
            .map(|p| p.join("pwsh.exe"))
            .find(|p| p.is_file());
        let path = pwsh.unwrap_or_else(|| {
            machine
                .var_path("SystemRoot")
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| r"C:\Windows".into())
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
        });
        CommandBuilder::new(path)
    } else {
        let shell = shared.machine().var("SHELL").unwrap_or("/bin/sh").to_owned();
        let mut command = CommandBuilder::new(shell);
        // A login shell reads the profile that sets up `PATH`.
        command.arg("-l");
        command
    };
    // Sampan itself might have been started by another agent terminal.
    for name in [
        "SAMPAN_AGENT_URL",
        "SAMPAN_MCP_URL",
        "SAMPAN_AGENT_TOKEN",
        "SAMPAN_AGENT_CONFIG",
        "SAMPAN_AGENT_EXE",
    ] {
        command.env_remove(name);
    }
    command
}

/// Only interactive shells get the session setup. Agent shims supply their own command.
pub(crate) fn interactive(shared: &Shared) -> CommandBuilder {
    let mut cmd = shell(shared);
    if cfg!(windows) {
        cmd.args(["-NoLogo", "-NoExit", "-Command", include_str!("terminal.ps1")]);
    }
    cmd
}
