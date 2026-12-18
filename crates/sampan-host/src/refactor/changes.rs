//! Changes to several files that belong together, and the way back.

use crate::breakpoints::read_text;
use crate::error::{ErrorCode, HostError, Result};
use crate::files::{self, encode};
use crate::project::Project;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
    pub moves: Vec<(String, String)>,
}

/// How to take something back.
#[derive(Debug)]
pub struct Undo {
    id: u32,
    files: Vec<Written>,
    moves: BTreeMap<PathBuf, PathBuf>,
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

impl Project {
    /// Writes all changes or none.
    pub fn perform(self: &Arc<Self>, changes: Changes) -> Result<Done> {
        let mut files = Vec::new();
        for (path, (text, edits)) in &changes.files {
            if edits.is_empty() {
                continue;
            }
            let before = std::fs::read(path)?;
            let Some((now, encoding)) = files::decode(before.clone()) else {
                return Err(changed_meanwhile(path));
            };
            if now != **text {
                return Err(changed_meanwhile(path));
            }
            if std::fs::metadata(path)?.permissions().readonly() {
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
        for to in changes.moves.values() {
            let same = |from: &&PathBuf| {
                from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
            };
            if to.exists() && !changes.moves.keys().any(|from| same(&from)) {
                return Err(HostError::invalid(format!("{} already exists", to.display())));
            }
        }
        self.write_all(&files, false)?;
        self.move_all(&changes.moves)?;
        let id = {
            let mut undos = self.undos.lock();
            let id = undos.last().map_or(1, |u| u.id + 1);
            undos.push(Undo {
                id,
                files,
                moves: changes.moves,
            });
            let too_many = undos.len().saturating_sub(REMEMBERED);
            undos.drain(..too_many);
            id
        };
        Ok(self.after_changes(id))
    }

    /// Takes back what was done, unless someone has worked on it since.
    pub fn take_back(self: &Arc<Self>, id: u32) -> Result<Done> {
        let mut undos = self.undos.lock();
        let at = undos.iter().position(|u| u.id == id);
        let at = at.ok_or_else(|| HostError::new(ErrorCode::Gone, "this cannot be undone any more"))?;
        let undo = &undos[at];
        for file in &undo.files {
            let now = undo.moves.get(&file.path).unwrap_or(&file.path);
            if !std::fs::read(now).is_ok_and(|bytes| bytes == file.after) {
                return Err(changed_meanwhile(now));
            }
        }
        let undo = undos.remove(at);
        drop(undos);
        let back: BTreeMap<_, _> = undo.moves.iter().map(|(a, b)| (b.clone(), a.clone())).collect();
        self.move_all(&back)?;
        self.write_all(&undo.files, true)?;
        let files = undo.files.iter().map(|f| f.path.clone());
        self.announce(files, &back);
        Ok(Done {
            undo: 0,
            files: undo.files.iter().map(|f| name_of(&f.path)).collect(),
            moves: back.iter().map(|(a, b)| (name_of(a), name_of(b))).collect(),
        })
    }

    fn write_all(&self, files: &[Written], back: bool) -> Result<()> {
        for (i, file) in files.iter().enumerate() {
            let bytes = if back { &file.before } else { &file.after };
            let text = files::decode(bytes.clone()).map(|(t, _)| t).unwrap_or_default();
            let write = || Ok(std::fs::write(&file.path, bytes)?);
            if let Err(e) = self.while_writing(&file.path, &text, None, write) {
                for done in &files[..i] {
                    let bytes = if back { &done.after } else { &done.before };
                    let _ = std::fs::write(&done.path, bytes);
                }
                return Err(e);
            }
        }
        Ok(())
    }

    fn move_all(&self, moves: &BTreeMap<PathBuf, PathBuf>) -> Result<()> {
        for (from, to) in moves {
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder)?;
            }
            files::rename(from, to)?;
            self.moved(from, Some(to));
        }
        Ok(())
    }

    fn after_changes(self: &Arc<Self>, id: u32) -> Done {
        let undos = self.undos.lock();
        let undo = undos.iter().find(|u| u.id == id).expect("it was just added");
        let (moves, files) = (undo.moves.clone(), undo.files.iter().map(|f| f.path.clone()));
        let files: Vec<PathBuf> = files.collect();
        drop(undos);
        self.announce(files.iter().cloned(), &moves);
        let now = |p: &PathBuf| name_of(moves.get(p).unwrap_or(p));
        Done {
            undo: id,
            files: files.iter().map(now).collect(),
            moves: moves.iter().map(|(a, b)| (name_of(a), name_of(b))).collect(),
        }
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
