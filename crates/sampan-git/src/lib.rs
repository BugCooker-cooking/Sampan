//! Git, as far as an IDE needs it.
//!
//! All the work is done by the `git` that the user has installed, so that
//! settings, hooks, credentials and file formats are the ones they know.
//!
//! There are two ways to start it. [`Repository::read`] is for what happens
//! without being asked for: it runs none of the programs a repository can name
//! in its settings, and uses no network. [`Repository::act`] is for what the
//! user has asked for, and behaves like a terminal.

mod act;
pub mod ask;
mod blame;
mod error;
mod log;
mod refs;
mod run;
mod status;

pub use act::{Action, CommitRequest, Done, Operate, Outgoing, Pull, Reset, Side, StartPoint, Target, Undo};
pub use blame::{Blame, BlameCommit};
pub use error::{Error, Result, Why};
pub use log::{Commit, CommitDetails, Label, LabelKind, LogQuery};
pub use refs::{Branch, Refs, Remote, Stash, Tag};
pub use run::{Git, Running, no_window};
pub use status::{Change, ChangeKind, Conflict, Operation, OperationKind, Status, Upstream};

use parking_lot::Mutex;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// A working tree with everything that belongs to it.
pub struct Repository {
    git: Arc<Git>,
    /// The top folder of the working tree.
    pub top: PathBuf,
    /// What belongs to this working tree only: `HEAD` and the index.
    pub dir: PathBuf,
    /// What all working trees share: branches, tags and settings.
    pub common: PathBuf,
    /// Commands that change something do not run at the same time.
    writing: Mutex<()>,
    /// What to say instead of settings that name programs, and when the
    /// settings were read.
    silenced: Mutex<Option<(Option<SystemTime>, Vec<String>)>>,
}

impl Repository {
    /// Opens the repository whose working tree starts at a folder.
    pub fn at(git: Arc<Git>, top: &Path) -> Option<Self> {
        let dir = git_dir(top)?;
        // Only linked working trees have this file.
        let common = match std::fs::read_to_string(dir.join("commondir")) {
            Ok(path) => straight(&dir.join(path.trim())),
            Err(_) => dir.clone(),
        };
        Some(Repository {
            git,
            top: top.to_path_buf(),
            dir,
            common,
            writing: Mutex::default(),
            silenced: Mutex::default(),
        })
    }

    /// The repository a folder belongs to.
    pub fn around(git: Arc<Git>, folder: &Path) -> Option<Self> {
        folder
            .ancestors()
            .find(|dir| git_dir(dir).is_some())
            .and_then(|top| Self::at(git, top))
    }

    /// `src/Order.java`, also on Windows. `None` for files of others.
    pub fn relative(&self, path: &Path) -> Option<String> {
        let path = path.strip_prefix(&self.top).ok()?;
        let parts: Vec<_> = path.iter().map(|p| p.to_string_lossy()).collect();
        Some(parts.join("/"))
    }

    /// Never leads out of the repository.
    pub fn absolute(&self, path: &str) -> PathBuf {
        let parts = path.split('/').flat_map(|part| Path::new(part).components());
        let inside = parts.filter(|part| matches!(part, Component::Normal(_)));
        self.top.join(inside.collect::<PathBuf>())
    }

    /// Whether a change in the folders of git can make a difference for what
    /// is shown. Most of them are about how it stores things.
    pub fn is_concerned_by(&self, path: &Path) -> bool {
        let Some(inside) = [&self.dir, &self.common]
            .into_iter()
            .find_map(|dir| path.strip_prefix(dir).ok())
        else {
            return false;
        };
        let first = inside.iter().next().unwrap_or_default().to_string_lossy();
        let is_storage = matches!(
            &*first,
            "" | "objects" | "logs" | "hooks" | "info" | "lfs" | "modules" | "worktrees"
        );
        let is_for_git = matches!(
            &*first,
            "COMMIT_EDITMSG" | "FETCH_HEAD" | "ORIG_HEAD" | "gc.pid" | "gc.log" | "MERGE_RR" | "rr-cache"
        );
        !is_storage && !is_for_git && path.extension().is_none_or(|x| x != "lock")
    }
}

/// What is checked out around a folder, found without git: the branch, or else
/// the start of an id.
pub fn checked_out(folder: &Path) -> Option<String> {
    let dir = folder.ancestors().find_map(git_dir)?;
    let head = std::fs::read_to_string(dir.join("HEAD")).ok()?;
    let head = head.trim();
    Some(
        head.strip_prefix("ref: refs/heads/")
            .map_or_else(|| head.chars().take(8).collect(), str::to_owned),
    )
}

/// Where the `.git` of a working tree leads.
fn git_dir(top: &Path) -> Option<PathBuf> {
    let entry = top.join(".git");
    if entry.is_dir() {
        return entry.join("HEAD").exists().then_some(entry);
    }
    // Linked working trees and submodules have a file instead.
    let link = std::fs::read_to_string(&entry).ok()?;
    let dir = straight(&top.join(link.strip_prefix("gitdir:")?.trim()));
    dir.join("HEAD").exists().then_some(dir)
}

/// Without any `..`, so that it can be compared.
fn straight(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => drop(out.pop()),
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The text of a program, whatever its encoding is.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The parts of an output that ends every part with a zero.
fn parts(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    let end = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    // Splitting nothing leaves one empty part.
    let nothing = usize::from(bytes.is_empty());
    end.split(|b| *b == 0).map(text).skip(nothing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_things_are() {
        let tmp = tempfile::tempdir().unwrap();
        let main = tmp.path().join("main");
        let linked = tmp.path().join("linked");
        let place = main.join(".git/worktrees/linked");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::create_dir_all(linked.join("src")).unwrap();
        std::fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(place.join("HEAD"), "ref: refs/heads/task\n").unwrap();
        std::fs::write(place.join("commondir"), "../..\n").unwrap();
        std::fs::write(linked.join(".git"), "gitdir: ../main/.git/worktrees/linked\n").unwrap();
        let git = Arc::new(Git {
            program: "git".into(),
            vars: Vec::new(),
        });

        let repo = Repository::around(git, &linked.join("src")).unwrap();
        assert_eq!((&repo.top, &repo.dir), (&linked, &place));
        assert_eq!(checked_out(&linked.join("src")).as_deref(), Some("task"));
        assert_eq!(repo.common, main.join(".git"));
        assert_eq!(
            repo.relative(&linked.join("src/A.java")).as_deref(),
            Some("src/A.java")
        );
        assert_eq!(repo.absolute("src/A.java"), linked.join("src").join("A.java"));
        assert_eq!(
            repo.absolute("../../etc/passwd"),
            linked.join("etc").join("passwd")
        );

        for (file, concerns) in [
            ("HEAD", true),
            ("refs/heads/main", true),
            ("refs/heads/main.lock", false),
            ("objects/pack/1.pack", false),
            ("worktrees/linked/index", true),
            ("worktrees/other/index", false),
        ] {
            assert_eq!(
                repo.is_concerned_by(&main.join(".git").join(file)),
                concerns,
                "{file}"
            );
        }
        assert!(!repo.is_concerned_by(&linked.join("src/A.java")));
    }
}
