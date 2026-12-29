//! Opt-in tracking for one worktree. A file notification tells us what
//! changed, never which process did it. Only explicit requests from the
//! terminal are attributed to the connected tool.

mod archive;
pub(crate) use archive::clear_archives;
mod bridge;
pub(crate) mod companion;
mod launch;
mod review;
mod routes;
mod snapshot;

use crate::settings::Plugin;
use crate::{ErrorCode, Event, HostError, Project, Result, files};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use snapshot::Snapshot;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ActivityKind {
    Watch,
    Shell,
    Codex,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ActivityChange {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActivityFile {
    path: String,
    kind: ActivityChange,
    added: usize,
    removed: usize,
    // The latest edit, counted from 1.
    line: u32,
    revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    reviewed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    mixed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ActivityDiff {
    file: ActivityFile,
    before: Arc<str>,
    after: Arc<str>,
    routes: Vec<routes::ActivityRoute>,
    hunks: Vec<review::ReviewHunk>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ActivityLocation {
    path: String,
    line: u32,
    column: u32,
    revision: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ActivityProgress {
    message: String,
    step: Option<u32>,
    total: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct SharedLocation {
    path: String,
    start_line: u32,
    end_line: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Activity {
    session: u32,
    revision: u32,
    kind: ActivityKind,
    running: bool,
    terminal: Option<u32>,
    connected: bool,
    files: Vec<ActivityFile>,
    skipped: usize,
    location: Option<ActivityLocation>,
    progress: Vec<ActivityProgress>,
    shared: Option<SharedLocation>,
    /// The CLI was started with the first message of the user.
    prompted: bool,
}

struct Session {
    state: Activity,
    texts: Snapshot,
    bridge: Option<bridge::Bridge>,
    companions: Vec<companion::Member>,
}

impl Session {
    fn publish(&mut self, project: &Project) {
        if self.state.running {
            self.state.skipped = self.texts.skipped();
        }
        self.state.files = self.texts.changes();
        project.shared.sink.send(Event::Activity {
            project: project.id,
            session: self.state.session,
            state: Some(Box::new(self.state.clone())),
        });
    }

    fn finish(&mut self, project: &Project) {
        if !self.state.running {
            return;
        }
        self.companions.clear();
        self.bridge = None;
        self.state.skipped = self.texts.finish(&project.root, &mut self.state.revision);
        self.state.running = false;
        self.state.shared = None;
        self.state.connected = false;
        self.state.revision += 1;
        self.publish(project);
    }
}

#[derive(Default)]
pub(crate) struct Tracker(Mutex<Book>);

#[derive(Default)]
struct Book {
    next: u32,
    closed: bool,
    current: Option<Session>,
    observers: Vec<std::sync::Weak<Mutex<companion::Mirror>>>,
}

fn gone() -> HostError {
    HostError::new(ErrorCode::Gone, "this tracking session has ended")
}

impl Book {
    fn session(&mut self, id: u32) -> Result<&mut Session> {
        self.current
            .as_mut()
            .filter(|s| s.state.session == id)
            .ok_or_else(gone)
    }
}

impl Tracker {
    pub(crate) fn watching(&self, session: u32) -> bool {
        self.0.lock().current.as_ref().is_some_and(|s| {
            s.state.running && s.state.kind == ActivityKind::Watch && s.state.session == session
        })
    }

    pub(crate) fn diff(&self, session: u32, path: &Path) -> Result<ActivityDiff> {
        let mut diff = self
            .0
            .lock()
            .session(session)?
            .texts
            .diff(path)
            .ok_or_else(gone)?;
        diff.hunks = review::hunks(&diff);
        // Parse on demand, outside the session lock, even for a frozen review.
        if path.extension().is_some_and(|ext| ext == "java") {
            diff.routes = routes::changes(&diff.before, &diff.after);
        }
        Ok(diff)
    }
}

impl Project {
    pub(crate) fn start_activity(
        self: &Arc<Self>,
        kind: ActivityKind,
        project_edits: bool,
        prompt: Option<&str>,
    ) -> Result<Activity> {
        let prompt = launch::prompt(kind, prompt)?;
        let mut book = self.activity.0.lock();
        if book.closed
            || self
                .shared
                .settings
                .lock()
                .disabled_plugins
                .contains(&Plugin::Activity)
        {
            return Err(gone());
        }
        if book.current.as_ref().is_some_and(|s| s.state.running) {
            return Err(HostError::new(ErrorCode::Exists, "already tracking this project"));
        }
        if self.watcher.lock().is_none() {
            return Err(HostError::new(ErrorCode::Io, "the file watcher is unavailable"));
        }
        let program = launch::program(self, kind)?;
        book.next += 1;
        let session = book.next;
        let texts = Snapshot::start(&self.root);
        // Without a safe way to hand it over, the caller offers it for pasting.
        let prompt = prompt.filter(|_| program.as_deref().is_some_and(launch::takes_prompt));
        let prompted = prompt.is_some();
        let (terminal, bridge) = if kind == ActivityKind::Watch {
            (None, None)
        } else {
            let bridge = bridge::Bridge::start(self, session)?;
            let command = launch::command(self, kind, program, &bridge, project_edits, prompt);
            let id = self.shared.terminals.open(self, &self.root, 100, 20, command)?;
            (Some(id), Some(bridge))
        };
        let state = Activity {
            session,
            revision: 1,
            kind,
            running: true,
            connected: false,
            terminal,
            files: Vec::new(),
            skipped: texts.skipped(),
            location: None,
            progress: Vec::new(),
            shared: None,
            prompted,
        };
        let mut tracking = Session {
            state: state.clone(),
            texts,
            bridge,
            companions: vec![],
        };
        tracking.publish(self);
        book.current = Some(tracking);
        Ok(state)
    }

    pub(crate) fn stop_activity(&self, session: u32) -> Result<Activity> {
        let mut book = self.activity.0.lock();
        let tracking = book.session(session)?;
        tracking.finish(self);
        let result = tracking.state.clone();
        drop(book);
        self.shared.chatgpt.dismiss(self.id, session);
        Ok(result)
    }

    pub(crate) fn terminal_ended(&self, terminal: u32) {
        if let Some(tracking) = self.activity.0.lock().current.as_mut()
            && tracking.state.terminal == Some(terminal)
        {
            tracking.finish(self);
        }
    }

    pub(crate) fn clear_activity(&self, session: Option<u32>) -> Result<()> {
        let mut book = self.activity.0.lock();
        if let Some(id) = session {
            book.session(id)?;
        }
        crate::workspace::remove(&self.private_file("reviews"))?;
        let current = book.current.take();
        drop(book);
        if let Some(old) = current {
            self.shared.chatgpt.dismiss(self.id, old.state.session);
            self.shared.sink.send(Event::Activity {
                project: self.id,
                session: old.state.session,
                state: None,
            });
        }
        Ok(())
    }

    pub(crate) fn share_location(&self, session: u32, location: Option<SharedLocation>) -> Result<Activity> {
        let mut book = self.activity.0.lock();
        let tracking = book.session(session)?;
        if tracking.bridge.is_none() {
            return Err(gone());
        }
        if let Some(at) = &location {
            let path = files::resolve(&self.root, &at.path)?;
            if at.start_line == 0 || at.end_line < at.start_line || !path.is_file() {
                return Err(HostError::invalid("invalid editor location"));
            }
        }
        tracking.state.shared = location;
        tracking.state.revision += 1;
        tracking.publish(self);
        Ok(tracking.state.clone())
    }

    fn update_activity(&self, update: impl Fn(&mut Snapshot, &mut u32)) {
        let mut book = self.activity.0.lock();
        book.observers.retain(|weak| {
            let Some(observer) = weak.upgrade() else {
                return false;
            };
            let mut mirror = observer.lock();
            let companion::Mirror { texts, revision } = &mut *mirror;
            update(texts, revision);
            true
        });
        if let Some(tracking) = book.current.as_mut().filter(|s| s.state.running) {
            let before = tracking.state.revision;
            update(&mut tracking.texts, &mut tracking.state.revision);
            if before != tracking.state.revision {
                tracking.publish(self);
            }
        }
    }

    pub(crate) fn track_changes(&self, paths: &[PathBuf], indexed: &[Arc<Path>]) {
        self.update_activity(|texts, revision| {
            texts.refresh(&self.root, paths, indexed, revision);
        });
    }

    pub(crate) fn track_written(&self, path: &Path, text: &str, (encoding, ends): (&str, files::LineEnds)) {
        if path.starts_with(&self.root) {
            let format = snapshot::Format {
                ends,
                gb: encoding == "GB18030",
            };
            self.update_activity(|texts, revision| texts.written(&self.root, path, text, format, revision));
        }
    }

    pub(crate) fn track_move(&self, from: &Path, to: Option<&Path>) {
        self.update_activity(|texts, revision| texts.moved(&self.root, from, to, revision));
    }
}
