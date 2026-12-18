//! What is different from the last commit, and what git is in the middle of.

use crate::error::{Error, Result};
use crate::{Repository, parts};
use serde::Serialize;
use std::collections::HashMap;
use ts_rs::TS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitStatus")]
pub struct Status {
    /// `None` if no branch is checked out.
    pub branch: Option<String>,
    /// `None` before the first commit.
    pub commit: Option<String>,
    pub upstream: Option<Upstream>,
    pub operation: Option<Operation>,
    pub changes: Vec<Change>,
    /// Files and folders that git is told to leave alone.
    pub ignored: Vec<String>,
    pub stashes: u32,
}

/// The branch on the server that a branch belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitUpstream")]
pub struct Upstream {
    /// `origin/main`.
    pub name: String,
    /// Commits that are only here.
    pub ahead: u32,
    /// Commits that are only there.
    pub behind: u32,
    /// It was deleted on the server.
    pub gone: bool,
}

/// How a file differs from the last commit, whether it is staged or not.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitChange")]
pub struct Change {
    pub path: String,
    /// Where it was before.
    pub from: Option<String>,
    pub kind: ChangeKind,
    pub conflict: Option<Conflict>,
}

/// Which of the two sides still have a file, and whether it is dealt with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitConflict")]
pub struct Conflict {
    pub ours: bool,
    pub theirs: bool,
    /// Someone has edited the file until nothing was left of the conflict.
    pub resolved: bool,
}

impl Change {
    pub(crate) fn new(path: String, kind: ChangeKind) -> Self {
        Change {
            path,
            from: None,
            kind,
            conflict: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitChangeKind")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// Git does not know this file yet.
    Untracked,
    /// Someone has to decide between two versions.
    Conflict,
}

/// Something that has to be finished or given up.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitOperation")]
pub struct Operation {
    pub kind: OperationKind,
    /// The branch that is rebased.
    pub branch: Option<String>,
    pub step: u32,
    pub steps: u32,
    /// The message git has prepared for the commit.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitOperationKind")]
pub enum OperationKind {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Repository {
    /// `scope` is a folder below the top, or empty for everything.
    pub fn status(&self, scope: &str) -> Result<Status> {
        let mut args = vec![
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--show-stash",
            "--untracked-files=all",
            "--ignored=matching",
            "--ahead-behind",
            "--find-renames",
            // Looking into submodules would obey their settings.
            "--ignore-submodules=dirty",
        ];
        if !scope.is_empty() {
            args.extend(["--", scope]);
        }
        let mut status = parse(&self.read(&args)?)?;
        if let Some(changes) = self.with_moves(&status.changes, &args) {
            status.changes = changes;
        }
        for change in &mut status.changes {
            if let Some(sides) = &mut change.conflict {
                sides.resolved = sides.ours && sides.theirs && self.is_settled(&change.path);
            }
        }
        status.operation = self.operation();
        Ok(status)
    }

    /// Whether git's description of a conflict is gone from a file. There never
    /// is one in other files than texts.
    fn is_settled(&self, path: &str) -> bool {
        let Ok(bytes) = std::fs::read(self.absolute(path)) else {
            return true;
        };
        let mut lines = bytes.split(|b| *b == b'\n');
        let is_marker = |line: &[u8]| line.starts_with(b"<<<<<<< ") || line.starts_with(b">>>>>>> ");
        !bytes.iter().take(8000).any(|b| *b == 0) && !lines.any(is_marker)
    }

    /// Git only compares files it knows, so one that was moved without telling
    /// it is gone in one place and new in another. It is told about the new
    /// ones in a copy of its index.
    fn with_moves(&self, changes: &[Change], args: &[&str]) -> Option<Vec<Change>> {
        const MANY: usize = 2000;
        let of = |kind| {
            changes
                .iter()
                .filter(move |c| c.kind == kind)
                .map(|c| c.path.clone())
        };
        let new: Vec<String> = of(ChangeKind::Untracked).collect();
        if new.is_empty() || new.len() > MANY || of(ChangeKind::Deleted).next().is_none() {
            return None;
        }
        let folder = tempfile::tempdir().ok()?;
        let index = folder.path().join("index");
        std::fs::copy(self.dir.join("index"), &index).ok()?;
        let add = [
            "add",
            "--intent-to-add",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        self.read_in(Some(&index), &add, new.join("\0").as_bytes()).ok()?;
        let mut found = parse(&self.read_in(Some(&index), args, b"").ok()?).ok()?.changes;
        // Only the copy knows the files that have not been moved.
        for change in &mut found {
            if change.kind == ChangeKind::Added && new.contains(&change.path) {
                change.kind = ChangeKind::Untracked;
            }
        }
        Some(found)
    }

    pub fn operation(&self) -> Option<Operation> {
        let has = |name: &str| self.dir.join(name).exists();
        let read = |name: &str| {
            let text = std::fs::read_to_string(self.dir.join(name)).ok()?;
            Some(text.trim().to_owned())
        };
        // Without the list of conflicts that git adds as a comment.
        let message = || {
            let text = read("MERGE_MSG").unwrap_or_default();
            let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
            lines.join("\n").trim_end().to_owned()
        };
        let simple = |kind| Operation {
            kind,
            branch: None,
            step: 0,
            steps: 0,
            message: message(),
        };
        for (folder, step, steps) in [
            ("rebase-merge", "msgnum", "end"),
            ("rebase-apply", "next", "last"),
        ] {
            if has(folder) {
                let number = |name| {
                    read(&format!("{folder}/{name}"))
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0)
                };
                let branch = read(&format!("{folder}/head-name"));
                return Some(Operation {
                    kind: OperationKind::Rebase,
                    branch: branch.map(|b| b.trim_start_matches("refs/heads/").to_owned()),
                    step: number(step),
                    steps: number(steps),
                    message: message(),
                });
            }
        }
        [
            ("MERGE_HEAD", OperationKind::Merge),
            ("CHERRY_PICK_HEAD", OperationKind::CherryPick),
            ("REVERT_HEAD", OperationKind::Revert),
        ]
        .into_iter()
        .find(|(file, _)| has(file))
        .map(|(_, kind)| simple(kind))
    }
}

fn parse(bytes: &[u8]) -> Result<Status> {
    let mut status = Status::default();
    let mut all = parts(bytes);
    while let Some(entry) = all.next() {
        let wrong = || Error::Malformed(entry.clone());
        // The path is the last field and can contain spaces.
        let path_after = |fields: usize| entry.splitn(fields + 1, ' ').nth(fields).map(str::to_owned);
        match entry.as_bytes().first() {
            Some(b'#') => header(&mut status, &entry),
            Some(b'1') => {
                let path = path_after(8).ok_or_else(wrong)?;
                if let Some(kind) = combine(entry.get(2..4).ok_or_else(wrong)?) {
                    status.changes.push(Change::new(path, kind));
                }
            }
            Some(b'2') => {
                let path = path_after(9).ok_or_else(wrong)?;
                let from = all.next().ok_or_else(wrong)?;
                let xy = entry.get(2..4).ok_or_else(wrong)?;
                status.changes.push(match xy {
                    // What was copied is simply new.
                    _ if xy.contains('C') => Change::new(path, ChangeKind::Added),
                    "RD" => Change::new(from, ChangeKind::Deleted),
                    _ => Change {
                        from: Some(from),
                        ..Change::new(path, ChangeKind::Renamed)
                    },
                });
            }
            Some(b'u') => {
                // The type of the file in the common version, here, and there.
                let has = |field| entry.split(' ').nth(field).is_some_and(|mode| mode != "000000");
                status.changes.push(Change {
                    conflict: Some(Conflict {
                        ours: has(4),
                        theirs: has(5),
                        resolved: false,
                    }),
                    ..Change::new(path_after(10).ok_or_else(wrong)?, ChangeKind::Conflict)
                });
            }
            Some(b'?') => {
                let path = path_after(1).ok_or_else(wrong)?;
                status.changes.push(Change::new(path, ChangeKind::Untracked));
            }
            Some(b'!') => {
                let path = path_after(1).ok_or_else(wrong)?;
                status.ignored.push(path.trim_end_matches('/').to_owned());
            }
            _ => return Err(wrong()),
        }
    }
    status.changes = without_twins(status.changes);
    status
        .changes
        .sort_by_cached_key(|change| change.path.to_lowercase());
    Ok(status)
}

fn header(status: &mut Status, line: &str) {
    let mut words = line.split(' ').skip(1);
    let (Some(name), Some(value)) = (words.next(), words.next()) else {
        return;
    };
    let number = |word: Option<&str>| word.and_then(|w| w[1..].parse().ok()).unwrap_or(0);
    match name {
        "branch.oid" => status.commit = Some(value.to_owned()).filter(|v| v != "(initial)"),
        "branch.head" => status.branch = Some(value.to_owned()).filter(|v| v != "(detached)"),
        "branch.upstream" => {
            status.upstream = Some(Upstream {
                name: value.to_owned(),
                ahead: 0,
                behind: 0,
                // Unless it is followed by how far away it is.
                gone: true,
            });
        }
        "branch.ab" => {
            if let Some(upstream) = &mut status.upstream {
                upstream.ahead = number(Some(value));
                upstream.behind = number(words.next());
                upstream.gone = false;
            }
        }
        "stash" => status.stashes = value.parse().unwrap_or(0),
        _ => {}
    }
}

/// From the last commit to the index and on to the file, in one step.
fn combine(xy: &str) -> Option<ChangeKind> {
    Some(match xy {
        "AD" => return None,
        x if x.starts_with('A') || x == ".A" => ChangeKind::Added,
        x if x.starts_with('D') || x.ends_with('D') => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    })
}

/// A file that git was told to forget, but that is still there, is listed as
/// deleted and as unknown.
fn without_twins(changes: Vec<Change>) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::with_capacity(changes.len());
    let mut deleted: HashMap<String, usize> = HashMap::new();
    for change in changes {
        match (change.kind, deleted.get(&change.path)) {
            (ChangeKind::Untracked, Some(at)) => out[*at].kind = ChangeKind::Modified,
            (kind, _) => {
                if kind == ChangeKind::Deleted {
                    deleted.insert(change.path.clone(), out.len());
                }
                out.push(change);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &[&str]) -> Status {
        let text: String = lines.iter().map(|l| format!("{l}\0")).collect();
        parse(text.as_bytes()).unwrap()
    }

    const HASHES: &str = "100644 100644 100644 1111111 2222222";

    #[test]
    fn where_the_branch_is() {
        let status = read(&[
            "# branch.oid 5ed91e5",
            "# branch.head feature/pay",
            "# branch.upstream origin/feature/pay",
            "# branch.ab +3 -12",
            "# stash 2",
        ]);
        assert_eq!(status.branch.as_deref(), Some("feature/pay"));
        let upstream = status.upstream.unwrap();
        assert_eq!((upstream.ahead, upstream.behind, upstream.gone), (3, 12, false));
        assert_eq!(status.stashes, 2);

        let new = read(&["# branch.oid (initial)", "# branch.head main"]);
        assert_eq!((new.commit, new.upstream), (None, None));
        let detached = read(&["# branch.oid 5ed91e5", "# branch.head (detached)"]);
        assert_eq!(detached.branch, None);
        let gone = read(&["# branch.head a", "# branch.upstream origin/a"]);
        assert!(gone.upstream.unwrap().gone);
    }

    #[test]
    fn staged_or_not_a_change_is_a_change() {
        use ChangeKind::*;
        let one = |xy: &str, path: &str| format!("1 {xy} N... {HASHES} {path}");
        let status = read(&[
            &one(".M", "src/b c.txt"),
            &one("M.", "src/A.java"),
            &one("AM", "new.txt"),
            &one("AD", "never.txt"),
            &one(".D", "gone.txt"),
            &one("D.", "kept.txt"),
            &format!("2 R. N... {HASHES} R100 to.txt"),
            "from.txt",
            "u UU N... 100644 100644 100644 100644 1 2 3 both.txt",
            "? kept.txt",
            "? notes.txt",
            "! target/",
        ]);
        let list: Vec<_> = status.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(
            list,
            [
                ("both.txt", Conflict),
                ("gone.txt", Deleted),
                ("kept.txt", Modified),
                ("new.txt", Added),
                ("notes.txt", Untracked),
                ("src/A.java", Modified),
                ("src/b c.txt", Modified),
                ("to.txt", Renamed),
            ]
        );
        assert_eq!(status.changes[7].from.as_deref(), Some("from.txt"));
        assert_eq!(status.ignored, ["target"]);
    }

    #[test]
    fn nonsense_is_an_error() {
        assert!(parse(b"1 .M\0").is_err());
        assert!(parse(b"hello\0").is_err());
        assert_eq!(parse(b"").unwrap(), Status::default());
    }
}
