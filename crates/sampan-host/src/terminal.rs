//! Terminals, so that Git, Claude Code and the rest run inside the IDE.

use crate::Shared;
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::run::Utf8Stream;
use parking_lot::Mutex;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    input: Box<dyn Write + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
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
    pub fn open(&self, shared: &Arc<Shared>, dir: &Path, columns: u16, rows: u16) -> Result<u32> {
        let size = PtySize {
            rows: rows.max(2),
            cols: columns.max(10),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).map_err(failed)?;
        let mut command = shell(shared);
        command.cwd(dir);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "Sampan");
        let mut child = pair.slave.spawn_command(command).map_err(failed)?;
        drop(pair.slave);
        let mut output = pair.master.try_clone_reader().map_err(failed)?;
        let input = pair.master.take_writer().map_err(failed)?;
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.open.lock().insert(
            id,
            Terminal {
                master: pair.master,
                input,
                killer: child.clone_killer(),
            },
        );

        let shared = shared.clone();
        std::thread::spawn(move || {
            let mut decoder = Utf8Stream::default();
            let mut buffer = [0u8; 16 * 1024];
            while let Ok(n) = output.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                let text = decoder.push(&buffer[..n]);
                if !text.is_empty() {
                    shared.sink.send(Event::TerminalOutput { terminal: id, text });
                }
            }
            let _ = child.wait();
            shared.terminals.open.lock().remove(&id);
            shared.sink.send(Event::TerminalClosed { terminal: id });
        });
        Ok(id)
    }

    pub fn write(&self, id: u32, text: &str) -> Result<()> {
        let mut open = self.open.lock();
        let terminal = open
            .get_mut(&id)
            .ok_or_else(|| HostError::not_found("the terminal"))?;
        terminal.input.write_all(text.as_bytes())?;
        Ok(terminal.input.flush()?)
    }

    pub fn resize(&self, id: u32, columns: u16, rows: u16) -> Result<()> {
        let open = self.open.lock();
        let terminal = open
            .get(&id)
            .ok_or_else(|| HostError::not_found("the terminal"))?;
        let size = PtySize {
            rows: rows.max(2),
            cols: columns.max(10),
            pixel_width: 0,
            pixel_height: 0,
        };
        terminal.master.resize(size).map_err(failed)
    }

    pub fn close(&self, id: u32) {
        if let Some(mut terminal) = self.open.lock().remove(&id) {
            let _ = terminal.killer.kill();
        }
    }

    pub fn close_all(&self) {
        for (_, mut terminal) in self.open.lock().drain() {
            let _ = terminal.killer.kill();
        }
    }
}

fn shell(shared: &Shared) -> CommandBuilder {
    if cfg!(windows) {
        let machine = shared.machine();
        let installed = |name: &str| machine.path_dirs().iter().any(|d| d.join(name).is_file());
        return CommandBuilder::new(if installed("pwsh.exe") {
            "pwsh.exe"
        } else {
            "powershell.exe"
        });
    }
    let shell = shared.machine().var("SHELL").unwrap_or("/bin/sh").to_owned();
    let mut command = CommandBuilder::new(shell);
    // A login shell reads the profile that sets up `PATH`.
    command.arg("-l");
    command
}
