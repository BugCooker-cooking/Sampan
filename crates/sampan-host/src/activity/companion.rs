//! A native companion borrows only the project list and saved-file changes.
//! The owning IDE keeps its own editors, PTYs, review archive and agent session.
use super::{ActivityDiff, ActivityFile, ActivityKind, Book, Snapshot, Tracker, gone};
use crate::{Event, HostError, Project, Result, files};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use ts_rs::TS;

pub(super) struct Mirror {
    pub(super) texts: Snapshot,
    pub(super) revision: u32,
}

#[derive(Clone)]
pub(super) struct Member {
    project: Weak<Project>,
    mirror: Arc<Mutex<Mirror>>,
}

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct CompanionProject {
    id: u32,
    root: String,
    name: String,
    revision: u32,
    skipped: usize,
    // Null if unchanged since the caller's last poll. An empty list means no edits.
    files: Option<Vec<ActivityFile>>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum CompanionView {
    File { path: String },
    Diff { diff: Box<ActivityDiff> },
    Terminal,
    Run,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Destination {
    Ide,
    File { path: String },
    Diff { path: String, revision: u32 },
    Terminal,
    Run,
}

impl Book {
    fn group(&mut self, session: u32) -> Result<&mut Vec<Member>> {
        let watch = self.session(session)?;
        if !watch.state.running || watch.state.kind != ActivityKind::Watch {
            return Err(gone());
        }
        Ok(&mut watch.companions)
    }
}

impl Tracker {
    pub(crate) fn join(&self, session: u32, roots: Vec<PathBuf>, projects: Vec<Arc<Project>>) -> Result<()> {
        let previous = self.0.lock().group(session)?.clone();
        let mut members = Vec::new();
        // Never hold two project locks or the window registry during a scan.
        for project in projects {
            if std::ptr::eq(self, &project.activity) || !roots.contains(&project.root) {
                continue;
            }
            let weak = Arc::downgrade(&project);
            if let Some(member) = previous.iter().find(|m| Weak::ptr_eq(&m.project, &weak)) {
                members.push(member.clone());
                continue;
            }
            let mut book = project.activity.0.lock();
            if book.closed {
                continue;
            }
            if project.watcher.lock().is_none() {
                return Err(HostError::new(
                    crate::ErrorCode::Io,
                    "the file watcher is unavailable",
                ));
            }
            // A running agent's baseline shares its Arc<str>s. Frozen reviews
            // are never restarted, overwritten or implicitly cleared.
            let mirror = match book.current.as_ref().filter(|s| s.state.running) {
                Some(s) => Mirror {
                    texts: s.texts.clone(),
                    revision: s.state.revision,
                },
                None => Mirror {
                    texts: Snapshot::start(&project.root),
                    revision: 1,
                },
            };
            let mirror = Arc::new(Mutex::new(mirror));
            book.observers.retain(|w| w.strong_count() > 0);
            book.observers.push(Arc::downgrade(&mirror));
            members.push(Member {
                project: weak,
                mirror,
            });
        }
        *self.0.lock().group(session)? = members;
        Ok(())
    }

    pub(crate) fn companions(&self, session: u32, known: HashMap<u32, u32>) -> Result<Vec<CompanionProject>> {
        let members = {
            let mut book = self.0.lock();
            let group = book.group(session)?;
            group.retain(|m| m.project.upgrade().is_some_and(|p| !p.is_closed()));
            group.clone()
        };
        Ok(members
            .iter()
            .filter_map(|member| {
                let project = member.project.upgrade()?;
                let status = project.status();
                let mirror = member.mirror.lock();
                Some(CompanionProject {
                    id: project.id,
                    root: status.root,
                    name: status.name,
                    revision: mirror.revision,
                    skipped: mirror.texts.skipped(),
                    files: (known.get(&project.id) != Some(&mirror.revision)).then(|| mirror.texts.changes()),
                })
            })
            .collect())
    }

    pub(crate) fn companion(&self, session: u32, target: u32) -> Result<Tab> {
        let mut book = self.0.lock();
        book.group(session)?
            .iter()
            .find_map(|member| {
                let project = member.project.upgrade()?;
                (project.id == target && !project.is_closed()).then(|| Tab {
                    project,
                    mirror: member.mirror.clone(),
                })
            })
            .ok_or_else(gone)
    }
}

pub(crate) struct Tab {
    pub project: Arc<Project>,
    mirror: Arc<Mutex<Mirror>>,
}

impl Tab {
    pub fn reviewed(&self, path: String, revision: u32, mark: bool) -> Result<()> {
        let path = files::resolve(&self.project.root, &path)?;
        let mut mirror = self.mirror.lock();
        if !mirror.texts.mark(&path, revision, mark) {
            return Err(gone());
        }
        mirror.revision += 1;
        Ok(())
    }

    pub fn show(&self, destination: Destination) -> Result<()> {
        let project = &self.project;
        let view = match destination {
            Destination::Ide => return Ok(()),
            Destination::Run => CompanionView::Run,
            Destination::Terminal => CompanionView::Terminal,
            Destination::File { path } => {
                files::resolve(&project.root, &path)?;
                CompanionView::File { path }
            }
            Destination::Diff { path, revision } => {
                let path = files::resolve(&project.root, &path)?;
                let diff = self
                    .mirror
                    .lock()
                    .texts
                    .diff(&path)
                    .filter(|d| d.file.revision == revision)
                    .ok_or_else(gone)?;
                CompanionView::Diff { diff: Box::new(diff) }
            }
        };
        project.shared.sink.send(Event::CompanionOpen {
            project: project.id,
            view,
        });
        Ok(())
    }
}
