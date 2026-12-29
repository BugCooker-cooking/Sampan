//! A single opt-in, frozen review. Store file texts and review marks, never
//! terminal output, bridge tokens, prompts or connections. Code may be sensitive.
use super::{Activity, ActivityFile, ActivityKind, Session, Snapshot, Tracker, gone};
use crate::{Project, Result, settings::Plugin, workspace};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

#[derive(Deserialize, Serialize)]
struct Review {
    kind: ActivityKind,
    skipped: usize,
    files: Vec<SavedFile>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct SavedFile {
    pub file: ActivityFile,
    #[serde(default)]
    pub format: super::snapshot::Format,
    #[serde(default)]
    pub byte_hash: Option<u64>,
    pub before: Arc<str>,
    pub after: Arc<str>,
}

fn enabled(project: &Project) -> bool {
    let settings = project.shared.settings.lock();
    settings.agents.keep_review && !settings.disabled_plugins.contains(&Plugin::Activity)
}

impl Session {
    fn save_review(&self, project: &Project) -> std::io::Result<()> {
        let path = project.private_file("reviews");
        let files: Vec<_> = self
            .texts
            .changes()
            .into_iter()
            .filter_map(|file| {
                let diff = self.texts.diff(Path::new(&file.path))?;
                let format = self.texts.format(Path::new(&file.path));
                Some(SavedFile {
                    byte_hash: self.texts.byte_hash(Path::new(&file.path)),
                    file,
                    format,
                    before: diff.before,
                    after: diff.after,
                })
            })
            .collect();
        if files.is_empty() {
            return workspace::remove(&path);
        }
        workspace::save(
            &path,
            &Review {
                files,
                skipped: self.state.skipped,
                kind: self.state.kind,
            },
        )
    }

    fn from_disk(project: &Project) -> Option<Self> {
        let review: Review = workspace::load(&project.private_file("reviews"), 96 * 1024 * 1024)?;
        let texts = Snapshot::restore(&project.root, review.files)?;
        let files = texts.changes();
        let revision = files.first()?.revision.checked_add(1)?;
        Some(Self {
            state: Activity {
                session: 1,
                revision,
                files,
                skipped: review.skipped,
                kind: review.kind,
                running: false,
                terminal: None,
                connected: false,
                location: None,
                progress: vec![],
                shared: None,
                prompted: false,
            },
            texts,
            bridge: None,
            companions: vec![],
        })
    }
}

impl Tracker {
    pub(crate) fn close(&self, project: &Project) {
        let mut book = self.0.lock();
        book.closed = true;
        if let Some(mut session) = book.current.take()
            && enabled(project)
        {
            session.finish(project);
            if let Err(e) = session.save_review(project) {
                eprintln!("Could not save the review: {e}");
            }
        }
    }

    pub(crate) fn status(&self, project: &Project) -> Option<Activity> {
        let mut book = self.0.lock();
        if !book.closed
            && book.next == 0
            && enabled(project)
            && let Some(session) = Session::from_disk(project)
        {
            book.next = session.state.session;
            book.current = Some(session);
        }
        book.current.as_ref().map(|s| s.state.clone())
    }

    pub(crate) fn reviewed(&self, session: u32, path: &Path, revision: u32, mark: bool) -> Result<()> {
        let mut book = self.0.lock();
        let session = book.session(session)?;
        if !session.texts.mark(path, revision, mark) {
            return Err(gone());
        }
        session.state.files = session.texts.changes();
        Ok(())
    }
}

/// Clear only our own private review archives, including closed projects.
pub(crate) fn clear_archives(data: &Path) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(data.join("reviews")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json")
            && path
                .file_stem()
                .and_then(|n| n.to_str())
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            workspace::remove(&path)?;
        }
    }
    Ok(())
}
