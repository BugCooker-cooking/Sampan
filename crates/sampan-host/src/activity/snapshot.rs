//! The starting texts are from disk, including uncommitted and untracked
//! files. Nothing is written to the worktree, Git or a temporary directory.

use super::{ActivityChange, ActivityFile};
use crate::{files, index, lines::LineMap};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_FILE: usize = 1024 * 1024;
const MAX_BASE: usize = 32 * 1024 * 1024;
const MAX_TEXTS: usize = MAX_BASE + 16 * 1024 * 1024;
const MAX_CHANGES: usize = 500;

#[derive(Default, Clone, Copy, Deserialize, Serialize)]
pub(super) struct Format {
    pub ends: files::LineEnds,
    pub gb: bool,
}

impl Format {
    pub(super) fn encoding(self) -> &'static str {
        if self.gb { "GB18030" } else { "UTF-8" }
    }

    /// Only use this for bytes just written by the IDE. Externally written
    /// files may mix line endings, so those are fingerprinted before decoding.
    pub(super) fn written_hash(self, text: &str) -> Option<u64> {
        let text = self.ends.put_back(text);
        Some(files::byte_hash(&files::encode(&text, self.encoding()).ok()?))
    }
}

#[derive(Default, Clone)]
struct Entry {
    format: Format,
    before: Option<Arc<str>>,
    now: Option<Arc<str>>,
    byte_hash: Option<u64>,
    change: Option<ActivityFile>,
}

impl Entry {
    fn bytes(&self) -> usize {
        let before = self.before.as_deref().unwrap_or_default();
        let now = self.now.as_deref().unwrap_or_default();
        before.len() + if self.change.is_some() { now.len() } else { 0 }
    }
}

#[derive(Default, Clone)]
pub(super) struct Snapshot {
    files: BTreeMap<PathBuf, Entry>,
    // A file for which we have no baseline must never be shown as newly added.
    skipped: BTreeSet<PathBuf>,
    bytes: usize,
    changed: BTreeSet<PathBuf>,
}

pub(super) fn text(root: &Path, path: &Path) -> Option<Arc<str>> {
    source(root, path).map(|(text, _, _)| text)
}

fn source(root: &Path, path: &Path) -> Option<(Arc<str>, Format, u64)> {
    let bytes = files::small_bytes(root, path, MAX_FILE)?;
    let hash = files::byte_hash(&bytes);
    let (text, encoding) = files::decode(bytes)?;
    if text.len() > MAX_FILE {
        return None;
    }
    let (text, ends) = files::LineEnds::split_off(text);
    Some((
        text.into(),
        Format {
            ends,
            gb: encoding == "GB18030",
        },
        hash,
    ))
}

fn ignore_rules(dir: &Path, source: &str) -> Option<Gitignore> {
    let mut builder = GitignoreBuilder::new(dir);
    for line in source.lines() {
        builder.add_line(None, line).ok()?;
    }
    builder.build().ok()
}

impl Snapshot {
    pub(super) fn start(root: &Path) -> Self {
        // A file could have been created just before Start, while the index
        // still awaits the file system's notification.
        let mut paths = index::find_files(root);
        paths.sort_unstable();
        // Enter the pool once for the whole scan, even on a single worker.
        rayon::scope(|_| Self::baseline(root, &paths))
    }

    fn baseline(root: &Path, paths: &[Arc<Path>]) -> Self {
        let mut snapshot = Self::default();
        // Bound in-flight reads even on machines with many CPUs. Accept
        // texts in path order, so the budget has a predictable cut-off.
        for batch in paths.chunks(8) {
            if snapshot.bytes >= MAX_BASE {
                snapshot.skipped.extend(batch.iter().map(|p| p.to_path_buf()));
                continue;
            }
            let read: Vec<_> = batch.par_iter().map(|p| source(root, p)).collect();
            for (path, before) in batch.iter().zip(read) {
                let Some((before, format, hash)) =
                    before.filter(|(s, _, _)| snapshot.bytes + s.len() <= MAX_BASE)
                else {
                    snapshot.skipped.insert(path.to_path_buf());
                    continue;
                };
                snapshot.bytes += before.len();
                snapshot.files.insert(
                    path.to_path_buf(),
                    Entry {
                        format,
                        now: Some(before.clone()),
                        byte_hash: Some(hash),
                        before: Some(before),
                        change: None,
                    },
                );
            }
        }
        snapshot
    }

    pub(super) fn restore(root: &Path, files: Vec<super::archive::SavedFile>) -> Option<Self> {
        let mut result = Self::default();
        if files.len() > MAX_CHANGES {
            return None;
        }
        for saved in files {
            let file = saved.file;
            let path = files::resolve(root, &file.path).ok()?;
            if path == root
                || !result.changed.insert(path.clone())
                || saved.before.len() > MAX_FILE
                || saved.after.len() > MAX_FILE
            {
                return None;
            }
            let entry = Entry {
                format: saved.format,
                byte_hash: saved.byte_hash,
                before: (file.kind != ActivityChange::Added).then_some(saved.before),
                now: (file.kind != ActivityChange::Deleted).then_some(saved.after),
                change: Some(file),
            };
            result.bytes += entry.bytes();
            if result.bytes > MAX_TEXTS {
                return None;
            }
            result.files.insert(path, entry);
        }
        Some(result)
    }

    pub(super) fn mark(&mut self, path: &Path, revision: u32, reviewed: bool) -> bool {
        if let Some(file) = self.files.get_mut(path).and_then(|e| e.change.as_mut())
            && file.revision == revision
        {
            file.reviewed = reviewed.then_some(true);
            return true;
        }
        false
    }

    pub(super) fn skipped(&self) -> usize {
        self.skipped.len()
    }

    pub(super) fn changes(&self) -> Vec<ActivityFile> {
        let mut files: Vec<_> = self
            .changed
            .iter()
            .filter_map(|p| self.files.get(p)?.change.clone())
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.revision));
        files
    }

    pub(super) fn diff(&self, path: &Path) -> Option<super::ActivityDiff> {
        let entry = self.files.get(path)?;
        Some(super::ActivityDiff {
            file: entry.change.clone()?,
            before: entry.before.clone().unwrap_or_default(),
            after: entry.now.clone().unwrap_or_default(),
            routes: Vec::new(),
            hunks: Vec::new(),
        })
    }

    /// The latest *edit* is where following should scroll, even when the
    /// first difference from the baseline is hundreds of lines earlier.
    fn update(
        &mut self,
        path: &Path,
        now: Option<Arc<str>>,
        byte_hash: Option<u64>,
        own: bool,
        revision: &mut u32,
    ) {
        if self.skipped.contains(path) {
            return;
        }
        let old = self.files.get(path);
        if old.and_then(|f| f.now.as_deref()) == now.as_deref() {
            if let Some(entry) = self.files.get_mut(path).filter(|f| f.byte_hash != byte_hash) {
                entry.byte_hash = byte_hash;
                if let Some(file) = &mut entry.change {
                    *revision += 1;
                    file.revision = *revision;
                    file.reviewed = None;
                    if own {
                        file.mixed = Some(true);
                    }
                }
            }
            return;
        }
        let was_changed = old.is_some_and(|f| f.change.is_some());
        let before = if own && !was_changed {
            // An ordinary save must not be reported as an edit by another
            // program. Use it as the baseline for the next external edit.
            now.clone()
        } else {
            old.and_then(|f| f.before.clone())
        };
        let changed = before != now;
        let bytes = self.bytes - old.map_or(0, Entry::bytes)
            + before.as_ref().map_or(0, |s| s.len())
            + if changed {
                now.as_ref().map_or(0, |s| s.len())
            } else {
                0
            };
        if bytes > MAX_TEXTS || (changed && !was_changed && self.changed.len() >= MAX_CHANGES) {
            self.skip(path, revision);
            return;
        }
        if changed || was_changed {
            *revision += 1;
        }
        let change = changed.then(|| {
            let previous = old.and_then(|f| f.now.as_deref()).unwrap_or_default();
            let after = now.as_deref().unwrap_or_default();
            let line = previous
                .split_inclusive('\n')
                .zip(after.split_inclusive('\n'))
                .take_while(|(a, b)| a == b)
                .count()
                + 1;
            let (added, removed) = LineMap::counts(before.as_deref().unwrap_or_default(), after);
            let kind = if now.is_none() {
                ActivityChange::Deleted
            } else if before.is_none() {
                ActivityChange::Added
            } else {
                ActivityChange::Modified
            };
            ActivityFile {
                path: path.to_string_lossy().into_owned(),
                kind,
                added,
                removed,
                line: line as u32,
                revision: *revision,
                reviewed: None,
                mixed: (own || old.and_then(|e| e.change.as_ref()?.mixed).unwrap_or(false)).then_some(true),
            }
        });
        self.bytes = bytes;
        if changed {
            self.changed.insert(path.to_owned());
        } else {
            self.changed.remove(path);
        }
        if now.is_none() && before.is_none() {
            self.files.remove(path);
        } else {
            // A revert must also release the second copy of its text.
            let now = if changed { now } else { before.clone() };
            let format = old.map(|e| e.format).unwrap_or_default();
            self.files.insert(
                path.to_owned(),
                Entry {
                    before,
                    now,
                    byte_hash,
                    change,
                    format,
                },
            );
        }
    }

    pub(super) fn byte_hash(&self, path: &Path) -> Option<u64> {
        self.files.get(path)?.byte_hash
    }

    pub(super) fn format(&self, path: &Path) -> Format {
        self.files.get(path).map(|e| e.format).unwrap_or_default()
    }

    /// A partial choice can grow the original and the current text together.
    /// Reject it before any file write if it cannot be retained for review.
    pub(super) fn fits(&self, path: &Path, before: Option<&str>, after: Option<&str>) -> bool {
        let bytes = before.map_or(0, str::len)
            + if before == after {
                0
            } else {
                after.map_or(0, str::len)
            };
        self.bytes - self.files.get(path).map_or(0, Entry::bytes) + bytes <= MAX_TEXTS
    }

    /// Change the baseline only for accepted lines. Applying a decision is
    /// neither an unrelated IDE edit nor a new edit by the external program.
    pub(super) fn decided(
        &mut self,
        path: &Path,
        before: Option<Arc<str>>,
        after: Option<Arc<str>>,
        byte_hash: Option<u64>,
        format: Format,
        revision: &mut u32,
    ) {
        let mixed = self.files.get(path).and_then(|e| e.change.as_ref()?.mixed);
        self.forget(path, revision);
        self.update(path, before, byte_hash, true, revision);
        self.update(path, after, byte_hash, false, revision);
        if let Some(entry) = self.files.get_mut(path) {
            entry.format = format;
            if let Some(change) = &mut entry.change {
                change.mixed = mixed;
            }
        }
    }

    fn forget(&mut self, path: &Path, revision: &mut u32) {
        if let Some(entry) = self.files.remove(path) {
            self.bytes -= entry.bytes();
            if self.changed.remove(path) {
                *revision += 1;
            }
        }
    }

    fn skip(&mut self, path: &Path, revision: &mut u32) {
        if self.skipped.insert(path.to_owned()) {
            self.forget(path, revision);
            *revision += 1;
        }
    }

    pub(super) fn written(
        &mut self,
        root: &Path,
        path: &Path,
        text: &str,
        mut format: Format,
        revision: &mut u32,
    ) {
        if self.skipped.contains(path) || (!self.files.contains_key(path) && !index::visible_file(root, path))
        {
            return;
        }
        if text.len() > MAX_FILE {
            self.skip(path, revision);
            return;
        }
        let text: Arc<str> = if text.contains('\r') {
            let (text, ends) = files::LineEnds::split_off(text.to_owned());
            format.ends = ends;
            text.into()
        } else {
            text.into()
        };
        self.update(
            path,
            Some(text.clone()),
            format.written_hash(&text),
            true,
            revision,
        );
        // A tool may immediately delete the file, before its save event
        // reaches the watcher. Retain the format along with the baseline.
        if let Some(entry) = self.files.get_mut(path).filter(|entry| entry.change.is_none()) {
            entry.format = format;
        }
    }

    /// An IDE rename preserves the baseline and review of the moved file.
    /// Deleting it in the IDE takes it out of the external review.
    pub(super) fn moved(&mut self, root: &Path, from: &Path, to: Option<&Path>, revision: &mut u32) {
        let visible: BTreeSet<_> = to
            .into_iter()
            .flat_map(|dir| index::find_files_below(root, BTreeSet::from([dir.to_owned()])))
            .collect();
        let moved = |p: &Path| {
            let rest = p.strip_prefix(from).ok()?;
            let to = to?;
            let next = if rest.as_os_str().is_empty() {
                to.to_owned()
            } else {
                to.join(rest)
            };
            visible.contains(next.as_path()).then_some(next)
        };
        let affected: Vec<_> = self
            .files
            .range(from.to_owned()..)
            .take_while(|(p, _)| p.starts_with(from))
            .map(|(p, _)| p.clone())
            .collect();
        for path in affected {
            let Some(mut file) = self.files.remove(&path) else {
                continue;
            };
            if self.changed.remove(&path) {
                *revision += 1;
            }
            let Some(next) = moved(&path) else {
                self.bytes -= file.bytes();
                continue;
            };
            if let Some(change) = &mut file.change {
                change.path = next.to_string_lossy().into_owned();
                change.revision = *revision;
                self.changed.insert(next.clone());
            } else {
                self.changed.remove(&next);
            }
            if let Some(replaced) = self.files.insert(next, file) {
                self.bytes -= replaced.bytes();
                *revision += 1;
            }
        }
        let excluded: Vec<_> = self
            .skipped
            .range(from.to_owned()..)
            .take_while(|p| p.starts_with(from))
            .cloned()
            .collect();
        for p in excluded {
            self.skipped.remove(&p);
            if let Some(next) = moved(&p) {
                self.skipped.insert(next);
            } else {
                *revision += 1;
            }
        }
    }

    /// Directory moves, a whole subtree disappearing and editor-style atomic
    /// replacements all reduce to the same set of paths. Use the index's
    /// filtering rules for new files, including .gitignore and worktrees.
    pub(super) fn refresh(
        &mut self,
        root: &Path,
        paths: &[PathBuf],
        indexed: &[Arc<Path>],
        revision: &mut u32,
    ) {
        let mut found: BTreeMap<PathBuf, bool> = indexed.iter().map(|p| (p.to_path_buf(), true)).collect();
        for path in paths {
            let scope = index::change_scope(path);
            for (p, _) in self
                .files
                .range(scope.to_owned()..)
                .take_while(|(p, _)| p.starts_with(scope))
            {
                found.entry(p.clone()).or_insert(false);
            }
        }
        // A command can change ignore rules and exit before a notification.
        // Check the old rules before replacing their entries, even when the
        // only reported path is the root. A different file created in that
        // same directory still deserves an ordinary addition.
        let mut rules = Vec::new();
        for (path, &visible) in &found {
            let dir = index::change_scope(path);
            if dir == path {
                continue;
            }
            let old = self.files.get(path).and_then(|entry| entry.now.as_deref());
            let new = visible.then(|| text(root, path)).flatten();
            if old != new.as_deref() {
                let previous = ignore_rules(dir, old.unwrap_or_default());
                let current = ignore_rules(dir, new.as_deref().unwrap_or_default());
                rules.push((dir.to_owned(), previous.zip(current)));
            } else if paths.contains(path) {
                // An IDE save may already have rebased the ignore file.
                rules.push((dir.to_owned(), None));
            }
        }
        for (path, visible) in found {
            if self.skipped.contains(&path) {
                continue;
            }
            if let Some((now, format, hash)) = visible.then(|| source(root, &path)).flatten() {
                // A newly unignored file may have existed all along. Use
                // its first visible text as the baseline.
                let revealed = !self.files.contains_key(&path)
                    && rules.iter().any(|(dir, pair)| {
                        path.starts_with(dir)
                            && match pair {
                                Some((old, new)) => {
                                    let was = old.matched_path_or_any_parents(&path, false);
                                    was.is_ignore()
                                        || (was.is_none()
                                            && !paths.contains(&path)
                                            && new.matched_path_or_any_parents(&path, false).is_whitelist())
                                }
                                None => !paths.contains(&path),
                            }
                    });
                self.update(&path, Some(now), Some(hash), revealed, revision);
                if let Some(entry) = self.files.get_mut(&path).filter(|entry| entry.change.is_none()) {
                    entry.format = format;
                }
            } else if files::resolve(root, &path.to_string_lossy()).is_ok()
                && matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            {
                self.update(&path, None, None, false, revision);
            } else if !visible {
                // Still on disk, but now ignored or replaced by a link.
                // Never read it through a cached path.
                self.forget(&path, revision);
            } else {
                self.skip(&path, revision);
            }
        }
    }

    pub(super) fn retain_changes(&mut self) {
        self.files.retain(|_, f| f.change.is_some());
        self.bytes = self.files.values().map(Entry::bytes).sum();
    }

    pub(super) fn finish(&mut self, root: &Path, revision: &mut u32) -> usize {
        // The last command can exit before a watcher has delivered its batch.
        self.refresh(root, &[root.to_path_buf()], &index::find_files(root), revision);
        self.retain_changes();
        std::mem::take(&mut self.skipped).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_choices_check_capacity_and_finished_reviews_release_the_baseline() {
        let mut snapshot = Snapshot::default();
        let path = Path::new("source");
        let mut revision = 0;
        snapshot.update(path, Some("a".into()), None, true, &mut revision);
        snapshot.update(path, Some("b".into()), None, false, &mut revision);
        snapshot.bytes = MAX_TEXTS;
        assert!(snapshot.fits(path, Some("a"), Some("b")));
        assert!(!snapshot.fits(path, Some("aa"), Some("b")));
        snapshot.retain_changes();
        assert_eq!(snapshot.bytes, 2);
        snapshot.decided(
            path,
            Some("b".into()),
            Some("b".into()),
            None,
            Format::default(),
            &mut revision,
        );
        snapshot.retain_changes();
        assert_eq!(snapshot.bytes, 0);
    }

    #[test]
    fn final_scan_separates_new_files_from_newly_visible_ones_without_notifications() {
        for name in [".gitignore", ".ignore"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let rules = root.join(name);
            let archive = root.join("archive");
            std::fs::create_dir(&archive).unwrap();
            std::fs::write(archive.join("old.txt"), "old").unwrap();
            std::fs::write(root.join("draft.txt"), "draft").unwrap();
            std::fs::write(&rules, "archive/\ndraft.txt\n!new.txt\n").unwrap();
            let mut snapshot = Snapshot::start(root);
            if name == ".ignore" {
                std::fs::remove_file(&rules).unwrap();
            } else {
                std::fs::write(&rules, "# unignored\n!new.txt\n").unwrap();
            }
            let new = root.join("new.txt");
            std::fs::write(&new, "new").unwrap();
            let mut revision = 1;
            snapshot.finish(root, &mut revision);
            assert_eq!(snapshot.changed, BTreeSet::from([rules, new]));
        }
    }
}
