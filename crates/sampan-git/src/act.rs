//! What the user asks for. Every one of these can refuse, and leaves things as
//! they were then, unless there are conflicts to resolve.

use crate::error::{Error, Result, Why};
use crate::log::revision;
use crate::run::Running;
use crate::{Change, ChangeKind, Commit, Git, LogQuery, OperationKind, Repository, text};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use ts_rs::TS;

/// Something the user wants done.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, rename = "GitAction")]
pub enum Action {
    Commit {
        request: CommitRequest,
    },
    /// Makes files what they are in the last commit.
    Rollback {
        paths: Vec<String>,
    },
    Undo {
        undo: Undo,
    },
    /// Makes files what they were at some time.
    Restore {
        id: String,
        paths: Vec<String>,
    },
    Resolve {
        paths: Vec<String>,
        side: Side,
    },

    /// With `carry`, changes that are in the way are put aside and come back.
    Checkout {
        to: StartPoint,
        carry: bool,
    },
    /// Without checking it out.
    NewBranch {
        name: String,
        from: String,
    },
    RenameBranch {
        name: String,
        to: String,
    },
    /// Without `force`, commits that are nowhere else keep a branch alive.
    DeleteBranch {
        name: String,
        force: bool,
    },
    DeleteRemoteBranch {
        remote: String,
        name: String,
    },
    /// `to` is a name such as `origin/main`.
    Follow {
        branch: String,
        to: String,
    },
    Merge {
        name: String,
    },
    Rebase {
        onto: String,
    },
    /// Goes on with a merge or the like, or gives it up.
    Operate {
        what: Operate,
    },
    CherryPick {
        id: String,
    },
    Revert {
        id: String,
    },
    Reset {
        id: String,
        how: Reset,
    },
    Tag {
        name: String,
        id: String,
        message: String,
    },
    DeleteTag {
        name: String,
    },

    /// Puts changes aside. Without paths, all of them.
    Stash {
        message: String,
        paths: Vec<String>,
    },
    /// Takes them back. With `keep` they also stay where they were.
    Unstash {
        id: String,
        keep: bool,
    },
    DropStash {
        id: String,
    },
    KeepStash {
        id: String,
        message: String,
    },

    Fetch,
    Pull {
        how: Pull,
        carry: bool,
    },
    /// Without `to`, where the branch usually goes.
    Push {
        to: Option<Target>,
        force: bool,
    },
    PushTag {
        remote: String,
        name: String,
    },
    /// Adds a server, or changes its address.
    Remote {
        name: String,
        url: String,
    },
    /// Who makes the commits: in all repositories, or only in this one.
    Identify {
        name: String,
        email: String,
        everywhere: bool,
    },
    /// Accepts that a folder belongs to another user of the computer.
    Trust,
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, rename = "GitCommitRequest")]
pub struct CommitRequest {
    /// What goes into the commit. Everything else stays as it is.
    pub paths: Vec<String>,
    pub message: String,
    /// Replaces the last commit.
    pub amend: bool,
    pub sign_off: bool,
    pub skip_hooks: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitPull")]
pub enum Pull {
    /// As git is set up. If it is not, only what needs no decision.
    Auto,
    Merge,
    Rebase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitOperate")]
pub enum Operate {
    Continue,
    Skip,
    Abort,
}

/// How a conflict is resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitSide")]
pub enum Side {
    /// The version of the branch that is checked out.
    Ours,
    Theirs,
    /// As the file is now.
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitReset")]
pub enum Reset {
    /// Keeps all changes, staged.
    Soft,
    Mixed,
    /// Throws away changes that are not committed.
    Hard,
}

/// What to check out.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, rename = "GitStartPoint")]
pub enum StartPoint {
    Branch {
        name: String,
    },
    /// A branch of one's own that follows it is created, if there is none.
    RemoteBranch {
        remote: String,
        name: String,
    },
    /// A commit or a tag, without any branch.
    Revision {
        id: String,
    },
    NewBranch {
        name: String,
        /// Empty for where one is.
        from: String,
    },
}

/// A branch on a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitTarget")]
pub struct Target {
    pub remote: String,
    pub name: String,
}

/// What pushing would send.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitOutgoing")]
pub struct Outgoing {
    pub branch: String,
    /// Where it can go. The first is the usual one.
    pub targets: Vec<Target>,
    /// Whether the server has that branch already.
    pub exists: bool,
    /// Commits that are only there.
    pub behind: u32,
    pub commits: Vec<Commit>,
}

/// How to get back what was thrown away.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitUndo")]
pub struct Undo {
    /// What was checked out, if that has changed.
    pub head: Option<String>,
    /// Holds what was not committed. No branch knows it, and git removes it
    /// after some weeks.
    pub changes: Option<String>,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitDone")]
pub struct Done {
    /// The commits that were checked out before and after.
    pub before: Option<String>,
    pub after: Option<String>,
    pub undo: Option<Undo>,
}

impl Repository {
    pub fn perform(&self, running: &Running, action: &Action) -> Result<Done> {
        let before = self.head()?;
        let undo = self.act_out(running, action)?;
        Ok(Done {
            before,
            after: self.head()?,
            undo,
        })
    }

    fn act_out(&self, running: &Running, action: &Action) -> Result<Option<Undo>> {
        let is_local = !matches!(
            action,
            Action::Fetch | Action::Push { .. } | Action::PushTag { .. } | Action::DeleteRemoteBranch { .. }
        );
        let _one_at_a_time = is_local.then(|| self.writing.lock());
        let run = |args: &[&str]| self.act(running, args).map(drop);
        match action {
            Action::Commit { request } => self.commit(running, request)?,
            Action::Rollback { paths } => return self.rollback(running, paths).map(Some),
            Action::Undo { undo } => self.undo(running, undo)?,
            Action::Restore { id, paths } => {
                let undo = Undo {
                    changes: self.keep(running),
                    paths: paths.clone(),
                    ..Undo::default()
                };
                let source = format!("--source={}", revision(id)?);
                self.act_on(running, &["restore", &source, "--worktree"], paths)?;
                return Ok(undo.changes.is_some().then_some(undo));
            }
            Action::Resolve { paths, side } => self.resolve(running, paths, *side)?,

            Action::Checkout { to, carry } => self.checkout(running, to, *carry)?,
            Action::NewBranch { name, from } => {
                run(&["branch", "--no-track", revision(name)?, revision(from)?])?;
            }
            Action::RenameBranch { name, to } => run(&["branch", "-m", revision(name)?, revision(to)?])?,
            Action::DeleteBranch { name, force } => {
                run(&["branch", if *force { "-D" } else { "-d" }, "--", name])?;
            }
            Action::DeleteRemoteBranch { remote, name } => {
                let branch = format!("refs/heads/{name}");
                run(&["push", "--progress", "--delete", revision(remote)?, &branch])?;
            }
            Action::Follow { branch, to } => {
                run(&["branch", &format!("--set-upstream-to={to}"), revision(branch)?])?;
            }
            Action::Merge { name } => run(&["merge", "--no-edit", revision(name)?])?,
            Action::Rebase { onto } => run(&["rebase", "--autostash", revision(onto)?])?,
            Action::Operate { what } => self.operate(running, *what)?,
            Action::CherryPick { id } => self.redo(running, &["cherry-pick"], id)?,
            Action::Revert { id } => self.redo(running, &["revert", "--no-edit"], id)?,
            Action::Reset { id, how } => return self.reset(running, id, *how).map(Some),
            Action::Tag { name, id, message } => {
                let mut args = vec!["tag"];
                if !message.trim().is_empty() {
                    args.extend(["--annotate", "--message", message]);
                }
                args.extend([revision(name)?, revision(id)?]);
                run(&args)?;
            }
            Action::DeleteTag { name } => run(&["tag", "--delete", revision(name)?])?,

            Action::Stash { message, paths } => self.stash(running, message, paths)?,
            Action::Unstash { id, keep } => self.unstash(running, id, *keep)?,
            Action::DropStash { id } => run(&["stash", "drop", &self.stash_name(id)?])?,
            Action::KeepStash { id, message } => {
                run(&["stash", "store", "--message", message, revision(id)?])?;
            }

            Action::Fetch => run(&["fetch", "--all", "--prune", "--progress"])?,
            Action::Pull { how, carry } => self.pull(running, *how, *carry)?,
            Action::Push { to, force } => self.push(running, to.as_ref(), *force)?,
            Action::PushTag { remote, name } => {
                run(&[
                    "push",
                    "--progress",
                    revision(remote)?,
                    &format!("refs/tags/{name}"),
                ])?;
            }
            Action::Remote { name, url } => {
                let known = self.remotes()?.iter().any(|r| r.name == *name);
                let command = if known { "set-url" } else { "add" };
                run(&["remote", command, "--", name, url.trim()])?;
            }
            Action::Identify {
                name,
                email,
                everywhere,
            } => {
                let scope = if *everywhere { "--global" } else { "--local" };
                run(&["config", scope, "user.name", name.trim()])?;
                run(&["config", scope, "user.email", email.trim()])?;
            }
            Action::Trust => {
                let folder = self.top.to_string_lossy().replace('\\', "/");
                run(&["config", "--global", "--add", "safe.directory", &folder])?;
            }
        }
        Ok(None)
    }

    // ---- files ------------------------------------------------------------------

    fn commit(&self, running: &Running, request: &CommitRequest) -> Result<()> {
        self.take_resolved(running)?;
        // In the middle of a merge git only commits everything that is staged.
        let in_between = self.operation().is_some();
        let chosen = self.chosen(&request.paths)?;
        // A file that was moved counts with both of its names.
        let paths = names(&chosen);
        let is_unknown =
            |c: &&Change| in_between || matches!(c.kind, ChangeKind::Untracked | ChangeKind::Renamed);
        let unknown: Vec<String> = chosen.iter().filter(is_unknown).map(|c| c.path.clone()).collect();
        if !unknown.is_empty() {
            self.act_on(running, &["add", "-A"], &unknown)?;
        }
        if paths.is_empty() && !in_between && !request.amend {
            return Err(Error::Refused {
                why: Why::NothingToCommit,
                message: "nothing to commit".into(),
            });
        }

        // The input is taken by the paths already.
        let mut message = tempfile::NamedTempFile::new()?;
        message.write_all(request.message.as_bytes())?;
        message.flush()?;
        let file = format!("--file={}", message.path().display());
        let mut args = vec!["commit", &file];
        for (wanted, option) in [
            (request.amend, "--amend"),
            (request.sign_off, "--signoff"),
            (request.skip_hooks, "--no-verify"),
            (!in_between, "--only"),
        ] {
            args.extend(wanted.then_some(option));
        }
        if in_between || paths.is_empty() {
            self.act(running, &args).map(drop)
        } else {
            self.act_on(running, &args, &paths).map(drop)
        }
    }

    fn chosen(&self, paths: &[String]) -> Result<Vec<Change>> {
        let paths: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
        let mut changes = self.status("")?.changes;
        changes.retain(|c| paths.contains(c.path.as_str()));
        Ok(changes)
    }

    /// Tells git about the conflicts that are resolved. Where one side has
    /// deleted a file there is nothing to see in it, so that has to be decided.
    fn take_resolved(&self, running: &Running) -> Result<()> {
        let mut conflicts = self.status("")?.changes;
        conflicts.retain(|c| c.kind == ChangeKind::Conflict);
        let is_open = |c: &&Change| !c.conflict.is_some_and(|sides| sides.resolved);
        let open: Vec<&str> = conflicts
            .iter()
            .filter(is_open)
            .map(|c| c.path.as_str())
            .collect();
        if !open.is_empty() {
            return Err(Error::Refused {
                why: Why::Conflicts,
                message: open.join("\n"),
            });
        }
        if conflicts.is_empty() {
            return Ok(());
        }
        let paths: Vec<String> = conflicts.into_iter().map(|c| c.path).collect();
        self.act_on(running, &["add", "-A"], &paths).map(drop)
    }

    /// The commit that is checked out. `None` before the first one.
    pub fn head(&self) -> Result<Option<String>> {
        match self.read(&["rev-parse", "--verify", "--quiet", "HEAD"]) {
            Ok(out) => Ok(Some(text(&out).trim().to_owned())),
            // Said without any words.
            Err(Error::Refused { message, .. }) if message.is_empty() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Files that are not in the last commit are only forgotten by git.
    fn rollback(&self, running: &Running, paths: &[String]) -> Result<Undo> {
        let chosen = self.chosen(paths)?;
        let of = |kind| {
            chosen
                .iter()
                .filter(move |c| c.kind == kind)
                .map(|c| c.path.clone())
        };
        let moved: Vec<String> = of(ChangeKind::Renamed).collect();
        if !moved.is_empty() {
            // Otherwise they would not be kept, and not be removed.
            self.act_on(running, &["add", "-A"], &moved)?;
        }
        let mut undo = Undo {
            changes: self.keep(running),
            ..Undo::default()
        };
        let new: Vec<String> = of(ChangeKind::Added).collect();
        if !new.is_empty() {
            self.act_on(running, &["rm", "--cached", "--force", "--quiet"], &new)?;
        }
        let known = chosen
            .iter()
            .filter(|c| !matches!(c.kind, ChangeKind::Added | ChangeKind::Untracked))
            .cloned();
        undo.paths = names(&known.collect::<Vec<_>>());
        if !undo.paths.is_empty() {
            let args = ["restore", "--source=HEAD", "--staged", "--worktree"];
            self.act_on(running, &args, &undo.paths)?;
        }
        Ok(undo)
    }

    /// Puts all changes into a commit that no branch knows, and changes
    /// nothing.
    fn keep(&self, running: &Running) -> Option<String> {
        let id = self
            .act(running, &["stash", "create", "Before something was undone"])
            .ok()?;
        Some(id.trim().to_owned()).filter(|id| !id.is_empty())
    }

    fn undo(&self, running: &Running, undo: &Undo) -> Result<()> {
        if let Some(head) = &undo.head {
            // Refuses to lose what was changed in the meantime.
            self.act(running, &["reset", "--keep", revision(head)?])?;
            if let Some(changes) = &undo.changes {
                self.act(running, &["stash", "apply", revision(changes)?])?;
            }
            return Ok(());
        }
        let Some(changes) = &undo.changes else {
            return Ok(());
        };
        let (there, gone) = self.sort_out(revision(changes)?, &undo.paths)?;
        if !there.is_empty() {
            let source = format!("--source={changes}");
            self.act_on(running, &["restore", &source, "--worktree"], &there)?;
        }
        for path in gone {
            let _ = std::fs::remove_file(self.absolute(&path));
        }
        Ok(())
    }

    /// The files that a revision has, and those it has not.
    fn sort_out(&self, at: &str, paths: &[String]) -> Result<(Vec<String>, Vec<String>)> {
        let (mut there, mut gone) = (Vec::new(), Vec::new());
        for path in paths {
            let list = match self.contents(at, path)? {
                Some(_) => &mut there,
                None => &mut gone,
            };
            list.push(path.clone());
        }
        Ok((there, gone))
    }

    fn resolve(&self, running: &Running, paths: &[String], side: Side) -> Result<()> {
        let version = match side {
            Side::Ours => Some((":2", "--ours")),
            Side::Theirs => Some((":3", "--theirs")),
            Side::File => None,
        };
        if let Some((stage, option)) = version {
            let (there, gone) = self.sort_out(stage, paths)?;
            if !there.is_empty() {
                self.act_on(running, &["checkout", option], &there)?;
            }
            // That side has deleted the file.
            for path in gone {
                let _ = std::fs::remove_file(self.absolute(&path));
            }
        }
        self.act_on(running, &["add", "-A"], paths).map(drop)
    }

    // ---- branches ------------------------------------------------------------------

    fn checkout(&self, running: &Running, to: &StartPoint, carry: bool) -> Result<()> {
        let full;
        let args = match to {
            StartPoint::Branch { name } => vec!["checkout", revision(name)?, "--"],
            StartPoint::Revision { id } => vec!["checkout", "--detach", revision(id)?, "--"],
            StartPoint::RemoteBranch { remote, name } => {
                let local = format!("refs/heads/{name}");
                let exists = self.read(&["show-ref", "--verify", "--quiet", &local]).is_ok();
                full = format!("{}/{name}", revision(remote)?);
                match exists {
                    true => vec!["checkout", revision(name)?, "--"],
                    false => vec!["checkout", "-b", revision(name)?, "--track", &full],
                }
            }
            StartPoint::NewBranch { name, from } if from.is_empty() => {
                vec!["checkout", "-b", revision(name)?]
            }
            // It is not meant to be pushed to the branch it starts from.
            StartPoint::NewBranch { name, from } => {
                vec!["checkout", "-b", revision(name)?, "--no-track", revision(from)?]
            }
        };
        if !carry {
            return self.act(running, &args).map(drop);
        }
        let before = self.stashes()?.len();
        self.act(running, &["stash", "push", "--include-untracked"])?;
        let is_kept = self.stashes()?.len() > before;
        let done = self.act(running, &args);
        if is_kept {
            self.act(running, &["stash", "pop"])?;
        }
        done.map(drop)
    }

    fn operate(&self, running: &Running, what: Operate) -> Result<()> {
        let Some(operation) = self.operation() else {
            return Ok(());
        };
        if what == Operate::Continue {
            self.take_resolved(running)?;
        }
        let command = match operation.kind {
            OperationKind::Merge => "merge",
            OperationKind::Rebase => "rebase",
            OperationKind::CherryPick => "cherry-pick",
            OperationKind::Revert => "revert",
        };
        let option = match what {
            Operate::Continue => "--continue",
            Operate::Skip => "--skip",
            Operate::Abort => "--abort",
        };
        self.act(running, &[command, option]).map(drop)
    }

    /// Does again, or takes back, what a commit has done.
    fn redo(&self, running: &Running, command: &[&str], id: &str) -> Result<()> {
        let mut args = command.to_vec();
        // For a merge, git has to know which parent it is compared with.
        let parents = self.details(id)?.commit.parents.len();
        args.extend((parents > 1).then_some("--mainline=1"));
        args.push(revision(id)?);
        self.act(running, &args).map(drop)
    }

    fn reset(&self, running: &Running, id: &str, how: Reset) -> Result<Undo> {
        let option = match how {
            Reset::Soft => "--soft",
            Reset::Mixed => "--mixed",
            Reset::Hard => "--hard",
        };
        let undo = match how {
            Reset::Hard => Undo {
                head: self.head()?,
                changes: self.keep(running),
                paths: Vec::new(),
            },
            // The files stay as they are.
            _ => Undo::default(),
        };
        self.act(running, &["reset", option, revision(id)?, "--"])?;
        Ok(undo)
    }

    // ---- putting aside ------------------------------------------------------------------

    fn stash(&self, running: &Running, message: &str, paths: &[String]) -> Result<()> {
        let mut args = vec!["stash", "push", "--include-untracked"];
        if !message.trim().is_empty() {
            args.extend(["--message", message.trim()]);
        }
        let said = match paths {
            [] => self.act(running, &args),
            _ => self.act_on(running, &args, &names(&self.chosen(paths)?)),
        }?;
        match said.contains("No local changes to save") {
            true => Err(Error::Refused {
                why: Why::NothingToCommit,
                message: said.trim().to_owned(),
            }),
            false => Ok(()),
        }
    }

    fn unstash(&self, running: &Running, id: &str, keep: bool) -> Result<()> {
        let name = self.stash_name(id)?;
        let command = if keep { "apply" } else { "pop" };
        match self.act(running, &["stash", command, "--index", &name]) {
            // What was staged does not fit any more.
            Err(Error::Refused { message, .. }) if message.contains("without --index") => {
                self.act(running, &["stash", command, &name]).map(drop)
            }
            done => done.map(drop),
        }
    }

    /// Git counts them, and the numbers may have changed in the meantime.
    fn stash_name(&self, id: &str) -> Result<String> {
        let at = self.stashes()?.iter().position(|s| s.id == id);
        at.map(|n| format!("stash@{{{n}}}"))
            .ok_or_else(|| Error::Malformed(id.to_owned()))
    }

    // ---- servers ------------------------------------------------------------------

    fn pull(&self, running: &Running, how: Pull, carry: bool) -> Result<()> {
        let mut args = vec!["pull", "--no-edit", "--progress"];
        match how {
            Pull::Merge => args.push("--no-rebase"),
            Pull::Rebase => args.push("--rebase"),
            Pull::Auto => {
                let branch = self.branch()?.unwrap_or_default();
                let names = ["pull.rebase", "pull.ff", &format!("branch.{branch}.rebase")];
                if names.iter().all(|name| self.setting(name).is_none()) {
                    args.push("--ff-only");
                }
            }
        }
        args.extend(carry.then_some("--autostash"));
        self.act(running, &args).map(drop)
    }

    fn push(&self, running: &Running, to: Option<&Target>, force: bool) -> Result<()> {
        let branch = self.branch()?.ok_or_else(no_branch)?;
        let target = match to {
            Some(target) => target.clone(),
            None => self.targets(&branch)?.into_iter().next().ok_or_else(no_remote)?,
        };
        let mut args = vec!["push", "--progress"];
        // Not if someone else has pushed in the meantime.
        args.extend(force.then_some("--force-with-lease"));
        // Who pushes to one server and pulls from another wants to keep that.
        if self.upstream(&branch)?.as_ref() != Some(&target) && self.push_remote(&branch).is_none() {
            args.push("--set-upstream");
        }
        let names = format!("refs/heads/{branch}:refs/heads/{}", target.name);
        args.extend([revision(&target.remote)?, &names]);
        self.act(running, &args).map(drop)
    }

    /// What pushing would send to a branch, or to where the branch usually goes.
    pub fn outgoing(&self, to: Option<Target>) -> Result<Outgoing> {
        const MANY: u32 = 200;
        let branch = self.branch()?.ok_or_else(no_branch)?;
        let targets = self.targets(&branch)?;
        let target = to.or_else(|| targets.first().cloned()).ok_or_else(no_remote)?;
        let there = format!("refs/remotes/{}/{}", target.remote, target.name);
        let exists = self.read(&["show-ref", "--verify", "--quiet", &there]).is_ok();
        let behind = match exists {
            true => self.read(&["rev-list", "--count", &format!("HEAD..{there}")])?,
            false => Vec::new(),
        };
        let query = LogQuery {
            revision: "HEAD".into(),
            count: MANY,
            ..LogQuery::default()
        };
        let known = match exists {
            true => there,
            // What other branches of that server have is there already.
            false => format!("--remotes={}", target.remote),
        };
        Ok(Outgoing {
            branch,
            targets,
            exists,
            behind: text(&behind).trim().parse().unwrap_or(0),
            commits: self.log_without(&query, &["--not", &known])?,
        })
    }

    /// The branch that is checked out, also before its first commit.
    pub fn branch(&self) -> Result<Option<String>> {
        match self.read(&["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Ok(out) => Ok(Some(text(&out).trim().to_owned())),
            Err(Error::Refused { message, .. }) if message.is_empty() => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn upstream(&self, branch: &str) -> Result<Option<Target>> {
        let format = "--format=%(upstream:remotename)%00%(upstream:remoteref)";
        let out = self.read(&["for-each-ref", format, &format!("refs/heads/{branch}")])?;
        Ok(text(&out).trim_end().split_once('\0').and_then(|(remote, name)| {
            Some(Target {
                remote: remote.to_owned(),
                name: name.strip_prefix("refs/heads/")?.to_owned(),
            })
        }))
    }

    fn push_remote(&self, branch: &str) -> Option<String> {
        self.setting(&format!("branch.{branch}.pushRemote"))
            .or_else(|| self.setting("remote.pushDefault"))
    }

    /// A branch is sent to one of the same name, unless git is told otherwise:
    /// one that was started from `origin/main` is not meant to change that.
    fn targets(&self, branch: &str) -> Result<Vec<Target>> {
        let remotes = self.remotes()?;
        let upstream = self.upstream(branch)?;
        let push_remote = self.push_remote(branch);
        let follows = push_remote.is_none()
            && matches!(
                self.setting("push.default").as_deref(),
                Some("upstream" | "tracking")
            );
        let usual = [
            push_remote,
            upstream.as_ref().map(|u| u.remote.clone()),
            Some("origin".to_owned()),
        ];
        let usual = usual.into_iter().flatten();
        let servers = usual.chain(remotes.iter().map(|r| r.name.clone()));
        let same_name = servers.map(|remote| Target {
            remote,
            name: branch.to_owned(),
        });
        let mut all: Vec<Target> = same_name.collect();
        if let Some(upstream) = upstream {
            all.insert(usize::from(!follows), upstream);
        }
        let mut seen = Vec::new();
        all.retain(|target| {
            let is_new = remotes.iter().any(|r| r.name == target.remote) && !seen.contains(target);
            seen.push(target.clone());
            is_new
        });
        Ok(all)
    }

    // ---- settings ------------------------------------------------------------------

    pub fn setting(&self, name: &str) -> Option<String> {
        self.look_up_setting(&["config", "--get", name])
    }

    /// One that names a file, which can start with `~`.
    pub fn setting_path(&self, name: &str) -> Option<String> {
        self.look_up_setting(&["config", "--type=path", "--get", name])
    }

    fn look_up_setting(&self, args: &[&str]) -> Option<String> {
        let out = self.read(args).ok()?;
        Some(text(&out).trim_end_matches('\n').to_owned())
    }
}

impl Git {
    /// Makes a folder a repository.
    pub fn init(&self, running: &Running, folder: &Path) -> Result<()> {
        let mut command = self.command(folder);
        command.args(["config", "--get", "init.defaultBranch"]);
        let is_chosen = command.output().is_ok_and(|o| o.status.success());
        let mut command = self.command(folder);
        if !is_chosen {
            command.args(["-c", "init.defaultBranch=main"]);
        }
        command.arg("init");
        running.run(self, command, b"").map(drop)
    }

    /// Copies a repository into a folder that does not exist yet.
    pub fn clone_to(&self, running: &Running, url: &str, folder: &Path) -> Result<()> {
        let above = folder.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(above)?;
        let mut command = self.command(above);
        command
            .args(["clone", "--progress", "--", url.trim()])
            .arg(folder);
        running.run(self, command, b"").map(drop)
    }
}

/// All names of files, also those they had before.
fn names(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .flat_map(|c| c.from.iter().chain([&c.path]))
        .cloned()
        .collect()
}

fn no_branch() -> Error {
    Error::Refused {
        why: Why::Other,
        message: "no branch is checked out".into(),
    }
}

fn no_remote() -> Error {
    Error::Refused {
        why: Why::NoRemote,
        message: "there is no server to push to".into(),
    }
}
