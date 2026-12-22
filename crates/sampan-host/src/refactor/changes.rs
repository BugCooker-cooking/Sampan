//! Changes to several files that belong together, and the way back.

mod created;

use self::created::Created;
use crate::breakpoints::read_text;
use crate::error::{ErrorCode, HostError, Result};
use crate::files::{self, encode};
use crate::project::Project;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use ts_rs::TS;

/// Replaces a part of a text. Offsets count the bytes of the file as it is,
/// with its own line ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Edit {
            range,
            text: text.into(),
        }
    }
}

/// Puts edits in order. Of several that overlap, the first one counts.
pub fn in_order(mut edits: Vec<Edit>) -> Vec<Edit> {
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    let mut end = 0;
    let mut last = None;
    edits.retain(|e| {
        let is_new = e.range.start >= end && last.as_ref() != Some(e);
        if is_new {
            end = e.range.end;
            last = Some(e.clone());
        }
        is_new
    });
    edits
}

/// `edits` must be in order.
pub fn edited(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len() + edits.len() * 8);
    let mut at = 0;
    for e in edits {
        out.push_str(&text[at..e.range.start]);
        out.push_str(&e.text);
        at = e.range.end;
    }
    out + &text[at..]
}

/// Where something that was at `offset` is after the edits. What was replaced
/// itself is at the start of its replacement.
pub fn shifted(offset: usize, edits: &[Edit]) -> usize {
    let before = edits
        .iter()
        .take_while(|e| e.range.end <= offset && e.range.start < offset);
    let moved: isize = before
        .map(|e| e.text.len() as isize - e.range.len() as isize)
        .sum();
    offset.saturating_add_signed(moved)
}

#[derive(Debug, Clone, Default)]
pub struct Changes {
    /// The texts as they were when the edits were made, and the edits.
    pub files: BTreeMap<PathBuf, (Arc<str>, Vec<Edit>)>,
    /// Files with another name afterwards.
    pub moves: BTreeMap<PathBuf, PathBuf>,
}

/// What has been done. With `undo` it can be taken back.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Done {
    pub undo: u32,
    /// The files that are different now, by their new names.
    pub files: Vec<String>,
    // The subset of `files` that no longer exists.
    pub removed: Vec<String>,
    pub moves: Vec<(String, String)>,
}

/// How to take something back.
#[derive(Debug)]
pub struct Undo {
    id: u32,
    change: Change,
}

#[derive(Debug)]
enum Change {
    Edited {
        files: Vec<Written>,
        moves: BTreeMap<PathBuf, PathBuf>,
        parents: Created,
    },
    Created(Created),
    Removed {
        path: PathBuf,
        bytes: Vec<u8>,
        mode: std::fs::Permissions,
    },
}

impl Change {
    fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Edited { files, .. } => files.iter().map(|f| f.path.clone()).collect(),
            Self::Created(group) => group.files.iter().map(|(p, _)| p.clone()).collect(),
            Self::Removed { path, .. } => vec![path.clone()],
        }
    }
}

#[derive(Debug)]
struct Written {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

/// How many changes can be taken back.
const REMEMBERED: usize = 20;

fn changed_meanwhile(path: &Path) -> HostError {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    HostError::new(ErrorCode::Conflict, format!("{name} was changed meanwhile"))
}

impl Written {
    fn bytes(&self, back: bool) -> (&[u8], &[u8]) {
        if back {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        }
    }

    // Keep permissions, line endings, encoding and file identity. Check the
    // same handle we write to, including during recovery from a failed batch.
    fn write(&self, project: &Project, back: bool) -> Result<()> {
        use std::io::{Read, Seek, Write};
        let path = checked_path(&project.root, &self.path)?;
        let (expected, bytes) = self.bytes(back);
        let (text, encoding) = files::decode(bytes.to_vec()).ok_or_else(|| changed_meanwhile(&path))?;
        let (text, ends) = files::LineEnds::split_off(text);
        project.while_writing(&path, &text, (encoding, ends), None, || {
            files::check_unlinked(&project.root, &path)?;
            let mut handle = std::fs::File::options().read(true).write(true).open(&path)?;
            let mut current = Vec::with_capacity(expected.len());
            Read::by_ref(&mut handle)
                .take(expected.len() as u64 + 1)
                .read_to_end(&mut current)?;
            if current != expected {
                return Err(changed_meanwhile(&path));
            }
            let mut replace = |data: &[u8]| -> std::io::Result<()> {
                handle.rewind()?;
                handle.write_all(data)?;
                handle.set_len(data.len() as u64)
            };
            if let Err(error) = replace(bytes) {
                replace(expected)?;
                return Err(error.into());
            }
            Ok(())
        })
    }
}

fn reverse(moves: &BTreeMap<PathBuf, PathBuf>) -> BTreeMap<PathBuf, PathBuf> {
    moves.iter().map(|(a, b)| (b.clone(), a.clone())).collect()
}

impl Project {
    /// Writes all changes or none.
    pub fn perform(self: &Arc<Self>, changes: Changes) -> Result<Done> {
        let mut files = Vec::new();
        for (path, (text, edits)) in &changes.files {
            if edits.is_empty() && !changes.moves.contains_key(path) {
                continue;
            }
            checked_path(&self.root, path)?;
            let meta = path.symlink_metadata()?;
            if !meta.is_file() || meta.len() > files::MAX_TEXT {
                return Err(changed_meanwhile(path));
            }
            let before = std::fs::read(path)?;
            let Some((now, encoding)) = files::decode(before.clone()) else {
                return Err(changed_meanwhile(path));
            };
            if now != **text {
                return Err(changed_meanwhile(path));
            }
            if meta.permissions().readonly() {
                return Err(HostError::new(
                    ErrorCode::Io,
                    format!("{} is read-only", path.display()),
                ));
            }
            files.push(Written {
                path: path.clone(),
                after: encode(&edited(text, edits), encoding)?.into_owned(),
                before,
            });
        }
        if changes.moves.keys().any(|p| !changes.files.contains_key(p)) {
            return Err(HostError::invalid("missing the source of a move"));
        }
        let mut parents = Created::default();
        let result = (|| {
            self.prepare_moves(&changes.moves, &mut parents)?;
            self.write_all(&files, false)?;
            if let Err(error) = self.move_all(&changes.moves) {
                self.write_all(&files, true)?;
                return Err(error);
            }
            Ok(())
        })();
        if let Err(e) = result {
            parents.clean_up(&self.root);
            return Err(e);
        }
        Ok(self.remember_change(Change::Edited {
            files,
            moves: changes.moves,
            parents,
        }))
    }

    /// Only the single, verified compilation unit of a safe delete.
    pub(super) fn remove_unit(self: &Arc<Self>, path: &Path, expected: &str) -> Result<Done> {
        let path = checked_path(&self.root, path)?;
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.permissions().readonly() || meta.len() > files::MAX_TEXT {
            return Err(changed_meanwhile(&path));
        }
        let bytes = std::fs::read(&path)?;
        if !files::decode(bytes.clone()).is_some_and(|(text, _)| text == expected) {
            return Err(changed_meanwhile(&path));
        }
        self.with_history(&path, true, || {
            files::check_unlinked(&self.root, &path)?;
            if std::fs::read(&path)? != bytes {
                return Err(changed_meanwhile(&path));
            }
            files::delete(&path)
        })?;
        self.moved(&path, None);
        Ok(self.remember_change(Change::Removed {
            path,
            bytes,
            mode: meta.permissions(),
        }))
    }

    fn remember_change(self: &Arc<Self>, change: Change) -> Done {
        // A stale undo button must never refer to a newer change.
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let paths = change.paths();
        let none = BTreeMap::new();
        let moves = match &change {
            Change::Edited { moves, .. } => moves,
            _ => &none,
        };
        let files: Vec<_> = paths.iter().map(|p| name_of(moves.get(p).unwrap_or(p))).collect();
        let result = Done {
            undo: id,
            removed: if matches!(change, Change::Removed { .. }) {
                files.clone()
            } else {
                Vec::new()
            },
            files,
            moves: moves.iter().map(|(a, b)| (name_of(a), name_of(b))).collect(),
        };
        self.announce(paths.into_iter(), moves);
        let mut undos = self.undos.lock();
        undos.push(Undo { id, change });
        let too_many = undos.len().saturating_sub(REMEMBERED);
        undos.drain(..too_many);
        result
    }

    /// A failed undo remains available. A destination or source modified
    /// since the refactoring is a conflict, including a recreated old name.
    pub fn take_back(self: &Arc<Self>, id: u32) -> Result<Done> {
        let mut undos = self.undos.lock();
        let at = undos
            .iter()
            .position(|u| u.id == id)
            .ok_or_else(|| HostError::new(ErrorCode::Gone, "this cannot be undone any more"))?;
        let change = &undos[at].change;
        let paths = change.paths();
        let mut back = BTreeMap::new();
        match change {
            Change::Created(group) => group.undo(self)?,
            Change::Removed { path, bytes, mode } => {
                use std::io::Write;
                checked_path(&self.root, path)?;
                if path.symlink_metadata().is_ok() {
                    return Err(changed_meanwhile(path));
                }
                let dir = path.parent().ok_or_else(|| changed_meanwhile(path))?;
                std::fs::create_dir_all(dir)?;
                let mut temp = tempfile::NamedTempFile::new_in(dir)?;
                temp.write_all(bytes)?;
                temp.as_file().set_permissions(mode.clone())?;
                files::check_unlinked(&self.root, path)?;
                temp.persist_noclobber(path)
                    .map_err(|e| HostError::from(e.error))?;
                if let Some((text, encoding)) = files::decode(bytes.clone()) {
                    self.track_written(path, &text, (encoding, files::LineEnds::Lf));
                }
            }
            Change::Edited {
                files,
                moves,
                parents,
            } => {
                for file in files {
                    let now = moves.get(&file.path).unwrap_or(&file.path);
                    checked_path(&self.root, now)?;
                    if !now.symlink_metadata().is_ok_and(|m| {
                        m.is_file() && m.len() == file.after.len() as u64 && !m.permissions().readonly()
                    }) || !std::fs::read(now).is_ok_and(|bytes| bytes == file.after)
                    {
                        return Err(changed_meanwhile(now));
                    }
                }
                back = reverse(moves);
                let mut created = Created::default();
                let result = (|| {
                    self.prepare_moves(&back, &mut created)?;
                    self.move_all(&back)?;
                    if let Err(error) = self.write_all(files, true) {
                        self.move_all(moves)?;
                        return Err(error);
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    created.clean_up(&self.root);
                    return Err(error);
                }
                parents.clean_up(&self.root);
            }
        }
        let files: Vec<_> = paths.iter().map(|p| name_of(p)).collect();
        let removed = if matches!(change, Change::Created(_)) {
            files.clone()
        } else {
            Vec::new()
        };
        undos.remove(at);
        drop(undos);
        self.announce(paths.into_iter(), &back);
        Ok(Done {
            undo: 0,
            files,
            removed,
            moves: back.iter().map(|(a, b)| (name_of(a), name_of(b))).collect(),
        })
    }

    fn write_all(&self, files: &[Written], back: bool) -> Result<()> {
        for (i, file) in files.iter().enumerate() {
            if let Err(error) = file.write(self, back) {
                let mut failed = None;
                for done in files[..i].iter().rev() {
                    if let Err(e) = done.write(self, !back) {
                        failed = Some(e);
                    }
                }
                return Err(failed.unwrap_or(error));
            }
        }
        Ok(())
    }

    fn prepare_moves(&self, moves: &BTreeMap<PathBuf, PathBuf>, made: &mut Created) -> Result<()> {
        let mut seen = BTreeSet::new();
        for (from, to) in moves {
            checked_path(&self.root, from)?;
            checked_path(&self.root, to)?;
            if !seen.insert(to) || !from.symlink_metadata()?.is_file() {
                return Err(changed_meanwhile(from));
            }
            files::check_rename(from, to)?;
            made.make_parents(&self.root, to)?;
        }
        Ok(())
    }

    fn move_all(&self, moves: &BTreeMap<PathBuf, PathBuf>) -> Result<()> {
        let rename = |from: &Path, to: &Path| -> Result<()> {
            checked_path(&self.root, from)?;
            checked_path(&self.root, to)?;
            files::rename(from, to)
        };
        let mut moved: Vec<(&Path, &Path)> = Vec::new();
        for (from, to) in moves {
            if let Err(error) = rename(from, to) {
                let mut failed = None;
                for (a, b) in moved.into_iter().rev() {
                    if let Err(e) = rename(b, a) {
                        failed = Some(e);
                    }
                }
                return Err(failed.unwrap_or(error));
            }
            moved.push((from, to));
        }
        for (from, to) in moved {
            self.moved(from, Some(to));
        }
        Ok(())
    }

    /// Takes the changes over at once, without waiting for the file system to
    /// tell about them.
    fn announce(self: &Arc<Self>, files: impl Iterator<Item = PathBuf>, moves: &BTreeMap<PathBuf, PathBuf>) {
        let moved = moves.iter().flat_map(|(a, b)| [a.clone(), b.clone()]);
        self.apply_changes(files.chain(moved).collect::<BTreeSet<_>>());
    }

    /// The text of a file, as it has to be for edits. It must be what the
    /// editor shows, apart from the line ends.
    pub(crate) fn text_to_edit(&self, path: &Path, shown: &str) -> Result<String> {
        let text = read_text(path).ok_or_else(|| HostError::not_found(path.display()))?;
        let same = text == shown || files::LineEnds::split_off(text.clone()).0 == shown;
        if same {
            Ok(text)
        } else {
            Err(changed_meanwhile(path))
        }
    }
}

/// Plans and undo records refer to the original paths. Resolving a link
/// to a different directory in this project would redirect the operation.
fn checked_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let path = files::resolve(root, &name_of(path))?;
    files::check_unlinked(root, &path)?;
    Ok(path)
}

fn name_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_move_what_comes_after_them() {
        let text = "int a = a + b;";
        let edits = in_order(vec![
            Edit::new(8..9, "count"),
            Edit::new(4..5, "count"),
            Edit::new(8..9, "count"),
        ]);
        assert_eq!(edited(text, &edits), "int count = count + b;");
        assert_eq!(shifted(0, &edits), 0);
        assert_eq!(shifted(4, &edits), 4, "the start of what was replaced");
        assert_eq!(shifted(8, &edits), 12);
        assert_eq!(shifted(12, &edits), 20);
    }

    #[test]
    fn something_inserted_moves_what_is_at_the_same_place() {
        let edits = vec![Edit::new(3..3, "this.")];
        assert_eq!(shifted(2, &edits), 2);
        assert_eq!(shifted(3, &edits), 3);
        assert_eq!(shifted(4, &edits), 9);
    }
}
