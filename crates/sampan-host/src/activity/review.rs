//! Decisions apply only to a specific snapshot and never to a path supplied
//! independently of it. Keep changes the baseline, undo changes the file.
use super::{Activity, ActivityChange, ActivityDiff, Session, snapshot::Format};
use crate::hierarchy::{Impact, ReviewSource};
use crate::{ErrorCode, HostError, Project, Result, files, lines::LineMap};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ReviewHunk {
    /// One-based starts. For a deletion the new start may be past the end.
    before: usize,
    after: usize,
    added: usize,
    removed: usize,
}

pub(super) fn hunks(diff: &ActivityDiff) -> Vec<ReviewHunk> {
    let changes = LineMap::hunks(&diff.before, &diff.after);
    // A generated file with thousands of alternating lines can still be
    // reviewed and decided as a file. Don't send thousands of controls.
    if changes.len() > 512 {
        return vec![];
    }
    changes
        .into_iter()
        .map(|(a, b)| ReviewHunk {
            before: a.start + 1,
            after: b.start + 1,
            added: b.len(),
            removed: a.len(),
        })
        .collect()
}

fn offset(text: &str, lines: usize) -> usize {
    text.split_inclusive('\n').take(lines).map(str::len).sum()
}

impl ReviewHunk {
    fn replace(&self, before: &str, after: &str, keep: bool) -> Arc<str> {
        let a = offset(before, self.before - 1)..offset(before, self.before - 1 + self.removed);
        let b = offset(after, self.after - 1)..offset(after, self.after - 1 + self.added);
        let (dst, range, replacement) = if keep {
            (before, a, &after[b])
        } else {
            (after, b, &before[a])
        };
        let mut result = dst.to_owned();
        result.replace_range(range, replacement);
        result.into()
    }
}

fn conflict() -> HostError {
    HostError::new(ErrorCode::Conflict, "the review or the working copy has changed")
}

struct Decision {
    path: PathBuf,
    before: Option<Arc<str>>,
    after: Option<Arc<str>>,
    format: Format,
    version: Option<String>,
    byte_hash: Option<u64>,
}

impl Decision {
    fn prepare(
        root: &Path,
        session: &Session,
        name: &str,
        revision: u32,
        keep: bool,
        hunk: Option<usize>,
    ) -> Result<Self> {
        let path = files::resolve(root, name)?;
        files::check_unlinked(root, &path)?;
        let diff = session
            .texts
            .diff(&path)
            .filter(|d| d.file.revision == revision)
            .ok_or_else(conflict)?;
        let existed = diff.file.kind != ActivityChange::Added;
        let exists = diff.file.kind != ActivityChange::Deleted;
        if !keep && diff.file.mixed.is_some() && hunk.is_none() {
            return Err(conflict());
        }
        if path.try_exists()? != exists {
            return Err(conflict());
        }
        let mut format = session.texts.format(&path);
        let mut current = format;
        let mut byte_hash = session.texts.byte_hash(&path);
        let version = if exists {
            let file = files::read(&path)?;
            if file.text != *diff.after || byte_hash != Some(file.byte_hash) || (!keep && file.read_only) {
                return Err(conflict());
            }
            current = Format {
                ends: file.line_ends,
                gb: file.encoding == "GB18030",
            };
            Some(file.version)
        } else {
            None
        };
        let mut before = existed.then(|| diff.before.clone());
        let mut after = exists.then(|| diff.after.clone());
        if let Some(index) = hunk {
            if !exists || !existed {
                return Err(conflict());
            }
            let parts = hunks(&diff);
            let part = parts.get(index).ok_or_else(conflict)?;
            let text = part.replace(&diff.before, &diff.after, keep);
            if text.len() > 1024 * 1024 {
                return Err(HostError::invalid("review text too large"));
            }
            if keep {
                before = Some(text);
            } else {
                after = Some(text);
            }
            if !session.texts.fits(&path, before.as_deref(), after.as_deref()) {
                return Err(HostError::invalid("review snapshot too large"));
            }
            // Partial edits preserve the current encoding and line endings.
            format = current;
        } else if keep {
            before = after.clone();
            format = current;
        } else {
            after = before.clone();
        }
        if !keep {
            byte_hash = after.as_deref().and_then(|text| format.written_hash(text));
        }
        Ok(Self {
            path,
            before,
            after,
            byte_hash,
            version,
            format,
        })
    }

    fn restore(&self, project: &Project) -> Result<()> {
        let path = files::resolve(&project.root, &self.path.to_string_lossy())?;
        files::check_unlinked(&project.root, &path)?;
        let encoding = self.format.encoding();
        match (&self.version, &self.after) {
            (Some(version), Some(text)) => {
                project.with_history(&path, false, || {
                    files::check_unlinked(&project.root, &path)?;
                    files::write(&path, text, encoding, self.format.ends, Some(version))
                })?;
            }
            (Some(version), None) => {
                // Only an added, unchanged, regular file can go to the trash.
                project.with_history(&path, true, || {
                    files::check_unlinked(&project.root, &path)?;
                    if !path.symlink_metadata()?.is_file() || files::read(&path)?.version != *version {
                        return Err(conflict());
                    }
                    files::delete(&path)
                })?;
            }
            (None, Some(text)) => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                files::check_unlinked(&project.root, &path)?;
                files::restore(&path, text, encoding, self.format.ends)?;
            }
            (None, None) => return Err(conflict()),
        }
        Ok(())
    }
}

impl Project {
    /// One transient call graph for all changed methods. No scan on save,
    /// startup, diff navigation or a mere progress notification.
    pub(crate) fn review_impact(&self, session: u32, revision: u32) -> Result<Impact> {
        let (diffs, mut partial) = {
            let mut book = self.activity.0.lock();
            let current = book.session(session)?;
            if current.state.revision != revision {
                return Err(conflict());
            }
            let diffs: Vec<_> = current
                .state
                .files
                .iter()
                .filter(|f| f.path.ends_with(".java"))
                .filter_map(|file| current.texts.diff(Path::new(&file.path)))
                .collect();
            (diffs, current.state.skipped != 0)
        };
        let mut edits = std::collections::HashMap::new();
        for diff in diffs {
            if diff.file.kind == ActivityChange::Deleted {
                partial = true;
                continue;
            }
            let path = files::resolve(&self.root, &diff.file.path)?;
            let ranges = LineMap::hunks(&diff.before, &diff.after)
                .into_iter()
                .map(|(_, r)| r)
                .collect();
            edits.insert(
                path,
                ReviewSource {
                    text: diff.after,
                    ranges,
                },
            );
        }
        let mut result = self.impact_of_edits(&edits);
        result.partial |= partial;
        if self.activity.0.lock().session(session)?.state.revision != revision {
            result.paths.clear();
            result.outdated = true;
        }
        Ok(result)
    }

    /// Source gutters get just the line ranges. A dirty buffer or a stale
    /// frozen review must never highlight unrelated lines in the current file.
    pub(crate) fn review_lines(
        &self,
        session: u32,
        path: &Path,
        revision: u32,
        version: &str,
    ) -> Result<Vec<ReviewHunk>> {
        let Some((diff, hash)) = self
            .activity
            .0
            .lock()
            .session(session)
            .ok()
            .and_then(|s| Some((s.texts.diff(path)?, s.texts.byte_hash(path)?)))
        else {
            return Ok(vec![]);
        };
        if diff.file.revision != revision || diff.file.kind == ActivityChange::Deleted || path.is_symlink() {
            return Ok(vec![]);
        }
        let Ok(file) = files::read(path) else {
            return Ok(vec![]);
        };
        if file.version != version || file.byte_hash != hash || file.text != *diff.after {
            return Ok(vec![]);
        }
        Ok(hunks(&diff))
    }

    pub(crate) fn decide_review(
        self: &Arc<Self>,
        session: u32,
        revision: u32,
        path: Option<String>,
        hunk: Option<usize>,
        keep: bool,
    ) -> Result<Activity> {
        let mut changed = BTreeSet::new();
        let mut removed = vec![];
        let result = {
            // Same lock order as an editor save. Do not re-enter the watcher
            // or breakpoint hooks until both locks have been released.
            let _writes = self.noted.lock();
            let mut book = self.activity.0.lock();
            let current = book.session(session)?;
            let plans = if let Some(name) = path {
                vec![Decision::prepare(
                    &self.root, current, &name, revision, keep, hunk,
                )?]
            } else {
                if hunk.is_some() || current.state.revision != revision || current.state.files.is_empty() {
                    return Err(conflict());
                }
                current
                    .state
                    .files
                    .iter()
                    .map(|file| Decision::prepare(&self.root, current, &file.path, file.revision, keep, None))
                    .collect::<Result<Vec<_>>>()?
            };
            let old = current.state.revision;
            // Preflight the entire selection before the first write. A later
            // OS error must leave every unprocessed change in the review.
            let applied = plans.into_iter().try_for_each(|plan| -> Result<()> {
                if !keep {
                    plan.restore(self)?;
                    if plan.after.is_none() {
                        removed.push(plan.path.clone());
                    }
                    changed.insert(plan.path.clone());
                }
                current.texts.decided(
                    &plan.path,
                    plan.before,
                    plan.after,
                    plan.byte_hash,
                    plan.format,
                    &mut current.state.revision,
                );
                Ok(())
            });
            if !current.state.running {
                current.texts.retain_changes();
            }
            if old != current.state.revision {
                current.publish(self);
            }
            applied.map(|()| current.state.clone())
        };
        for path in removed {
            self.moved(&path, None);
        }
        if !changed.is_empty() {
            self.apply_changes(changed);
        }
        result
    }
}
