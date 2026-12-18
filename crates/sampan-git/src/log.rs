//! What has happened so far.

use crate::error::{Error, Result};
use crate::{Change, ChangeKind, Repository, parts, text};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The tree without files, for a commit without parents.
fn nothing(id: &str) -> &'static str {
    match id.len() {
        64 => "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
        _ => "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitCommit")]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since 1970.
    #[ts(type = "number")]
    pub time: i64,
    pub subject: String,
    pub labels: Vec<Label>,
    /// In the history of a file: what it was called then.
    pub path: Option<String>,
}

/// A name that points to a commit.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitLabel")]
pub struct Label {
    pub kind: LabelKind,
    /// `main`, `origin/main` or `v1.0`.
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitLabelKind")]
pub enum LabelKind {
    /// The branch that is checked out, or `HEAD` without one.
    Current,
    Local,
    Remote,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitDetails")]
pub struct CommitDetails {
    pub commit: Commit,
    pub message: String,
    pub committer: String,
    #[ts(type = "number")]
    pub committed: i64,
    /// Compared with the first parent.
    pub files: Vec<Change>,
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, rename = "GitLogQuery")]
pub struct LogQuery {
    /// A branch, a tag or a commit. Empty for everything there is.
    pub revision: String,
    /// Only commits that changed this file or folder.
    pub path: Option<String>,
    /// Words of the message, or the start of an id.
    pub text: String,
    pub author: String,
    pub skip: u32,
    pub count: u32,
}

const FORMAT: &str = "--format=tformat:%H%x00%P%x00%aN%x00%aE%x00%at%x00%s%x00%D";
const FIELDS: usize = 7;

/// Refuses what git would take for an option.
pub(crate) fn revision(name: &str) -> Result<&str> {
    let is_odd = name.is_empty() || name.starts_with('-') || name.contains(|c: char| c.is_control());
    match is_odd {
        true => Err(Error::Malformed(format!("{name:?} is not a revision"))),
        false => Ok(name),
    }
}

impl Repository {
    /// The newest commits first, but children always come before their parents.
    pub fn log(&self, query: &LogQuery) -> Result<Vec<Commit>> {
        self.log_without(query, &[])
    }

    /// `without` are more revisions, which can be left out of the others.
    pub(crate) fn log_without(&self, query: &LogQuery, without: &[&str]) -> Result<Vec<Commit>> {
        let (skip, count) = (
            format!("--skip={}", query.skip),
            format!("-{}", query.count.max(1)),
        );
        let mut args = vec!["log", "-z", "--decorate=full", FORMAT, &skip, &count];
        let (grep, author) = (
            format!("--grep={}", query.text),
            format!("--author={}", query.author),
        );
        if let Some(id) = self.commit_named(&query.text) {
            return match query.skip {
                0 => Ok(vec![self.details(&id)?.commit]),
                _ => Ok(Vec::new()),
            };
        }
        if !query.text.is_empty() || !query.author.is_empty() {
            args.extend(["--regexp-ignore-case", "--fixed-strings"]);
            args.extend((!query.text.is_empty()).then_some(grep.as_str()));
            args.extend((!query.author.is_empty()).then_some(author.as_str()));
        }
        let only_file = query
            .path
            .as_ref()
            .filter(|p| self.absolute(p).is_file() || self.is_gone(p));
        if only_file.is_some() {
            args.extend(["--follow", "--name-status", "-M"]);
        } else if query.path.is_none() {
            // Commits can have been made within one second, or with a wrong clock.
            args.push("--date-order");
        }
        if query.revision.is_empty() {
            args.extend(["--branches", "--remotes", "--tags", "HEAD"]);
        } else {
            args.push(revision(&query.revision)?);
        }
        args.extend(without);
        args.push("--");
        args.extend(query.path.as_deref());
        let out = match self.read(&args) {
            Err(Error::Refused { .. }) if self.head()?.is_none() => return Ok(Vec::new()),
            out => out?,
        };
        match only_file {
            Some(_) => read_followed(&out),
            None => read_commits(&out),
        }
    }

    /// Someone who looks for an id wants that commit.
    fn commit_named(&self, text: &str) -> Option<String> {
        if text.len() < 7 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let name = format!("{text}^{{commit}}");
        let out = self.read(&["rev-parse", "--verify", "--quiet", &name]).ok()?;
        Some(crate::text(&out).trim().to_owned())
    }

    fn is_gone(&self, path: &str) -> bool {
        !self.absolute(path).exists()
    }

    pub fn details(&self, id: &str) -> Result<CommitDetails> {
        let format = format!("{FORMAT}%x00%cN%x00%ct%x00%B");
        let out = self.read(&[
            "show",
            "-s",
            "-z",
            "--decorate=full",
            &format,
            revision(id)?,
            "--",
        ])?;
        let all: Vec<String> = parts(&out).collect();
        let [.., committer, committed, message] = all.as_slice() else {
            return Err(Error::Malformed("a commit".into()));
        };
        let commit = commit_of(&all[..FIELDS.min(all.len())])?;
        let before = commit.parents.first().map_or(nothing(&commit.id), String::as_str);
        Ok(CommitDetails {
            files: self.between(before, &commit.id)?,
            message: message.trim_end().to_owned(),
            committer: committer.clone(),
            committed: committed.parse().unwrap_or(0),
            commit,
        })
    }

    /// What is different in a later revision.
    pub fn between(&self, from: &str, to: &str) -> Result<Vec<Change>> {
        let out = self.read(&[
            "diff-tree",
            "-r",
            "-z",
            "-M",
            "--name-status",
            "--no-ext-diff",
            revision(from)?,
            revision(to)?,
            "--",
        ])?;
        let mut all = parts(&out);
        let mut changes = Vec::new();
        while let Some(letter) = all.next() {
            changes.extend(change_of(&letter, &mut all));
        }
        Ok(changes)
    }

    /// The contents of a file at some time. `None` if it was not there. An
    /// empty revision is the index, `:1`, `:2` and `:3` are the sides of a
    /// conflict.
    pub fn contents(&self, at: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let Some((size, out)) = self.look_up("--batch", at, path)? else {
            return Ok(None);
        };
        Ok(out.get(..size).map(<[u8]>::to_vec))
    }

    /// How long a file was at some time.
    pub fn size(&self, at: &str, path: &str) -> Result<Option<usize>> {
        Ok(self.look_up("--batch-check", at, path)?.map(|(size, _)| size))
    }

    /// Returns the size, and what comes after the line that names it.
    fn look_up(&self, how: &str, at: &str, path: &str) -> Result<Option<(usize, Vec<u8>)>> {
        if !at.is_empty() {
            revision(at)?;
        }
        if path.contains('\n') {
            return Ok(None);
        }
        let mut out = self.read_with(&["cat-file", how], format!("{at}:{path}\n").as_bytes())?;
        let Some(end) = out.iter().position(|b| *b == b'\n') else {
            return Ok(None);
        };
        let head = text(&out[..end]);
        let mut words = head.rsplit(' ');
        let (size, kind) = (words.next().and_then(|n| n.parse().ok()), words.next());
        out.drain(..=end);
        Ok(size.filter(|_| kind == Some("blob")).map(|size| (size, out)))
    }
}

/// Reads one entry of `--name-status -z`.
fn change_of(letter: &str, rest: &mut impl Iterator<Item = String>) -> Option<Change> {
    let path = rest.next()?;
    Some(match letter.as_bytes().first()? {
        b'A' => Change::new(path, ChangeKind::Added),
        b'C' => Change::new(rest.next()?, ChangeKind::Added),
        b'D' => Change::new(path, ChangeKind::Deleted),
        b'R' => Change {
            from: Some(path),
            ..Change::new(rest.next()?, ChangeKind::Renamed)
        },
        _ => Change::new(path, ChangeKind::Modified),
    })
}

fn commit_of(fields: &[String]) -> Result<Commit> {
    let [id, parents, author, email, time, subject, labels] = fields else {
        return Err(Error::Malformed("a commit".into()));
    };
    Ok(Commit {
        id: id.clone(),
        parents: parents.split_whitespace().map(str::to_owned).collect(),
        author: author.clone(),
        email: email.clone(),
        time: time.parse().unwrap_or(0),
        subject: subject.clone(),
        labels: labels.split(", ").filter_map(label).collect(),
        path: None,
    })
}

fn read_commits(out: &[u8]) -> Result<Vec<Commit>> {
    let all: Vec<String> = parts(out).collect();
    all.chunks(FIELDS).map(commit_of).collect()
}

/// After every commit comes the one file that is followed.
fn read_followed(out: &[u8]) -> Result<Vec<Commit>> {
    let mut all = parts(out).peekable();
    let mut commits = Vec::new();
    while all.peek().is_some() {
        let fields: Vec<String> = all.by_ref().take(FIELDS).collect();
        let mut commit = commit_of(&fields)?;
        // A merge has no list of files. What follows then is an id.
        if let Some(letter) = all.next_if(|next| next.trim_start().len() < 5) {
            commit.path = change_of(letter.trim_start(), &mut all).map(|c| c.path);
        }
        commits.push(commit);
    }
    Ok(commits)
}

fn label(text: &str) -> Option<Label> {
    let (kind, name) = match text.strip_prefix("HEAD -> ") {
        Some(branch) => (LabelKind::Current, branch.strip_prefix("refs/heads/")?),
        None if text == "HEAD" => (LabelKind::Current, text),
        None => match text.strip_prefix("tag: refs/tags/") {
            Some(tag) => (LabelKind::Tag, tag),
            None => match text.strip_prefix("refs/heads/") {
                Some(branch) => (LabelKind::Local, branch),
                None => (LabelKind::Remote, text.strip_prefix("refs/remotes/")?),
            },
        },
    };
    // Where the server's main branch is says nothing new.
    (!name.ends_with("/HEAD")).then(|| Label {
        kind,
        name: name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_of_a_commit() {
        let text = "HEAD -> refs/heads/main, tag: refs/tags/v1.0, refs/remotes/origin/main, refs/remotes/origin/HEAD, refs/heads/a/b, refs/stash";
        let labels: Vec<_> = text
            .split(", ")
            .filter_map(label)
            .map(|l| (l.kind, l.name))
            .collect();
        assert_eq!(
            labels,
            [
                (LabelKind::Current, "main".to_owned()),
                (LabelKind::Tag, "v1.0".to_owned()),
                (LabelKind::Remote, "origin/main".to_owned()),
                (LabelKind::Local, "a/b".to_owned()),
            ]
        );
        assert_eq!(label("HEAD").unwrap().name, "HEAD");
        assert_eq!(label(""), None);
    }

    #[test]
    fn options_are_not_revisions() {
        assert!(revision("main").is_ok() && revision("HEAD~2").is_ok());
        assert!(revision("--output=/tmp/x").is_err() && revision("").is_err() && revision("a\nb").is_err());
    }
}
