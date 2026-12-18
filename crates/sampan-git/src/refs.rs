//! Branches, tags, servers and what was put aside.

use crate::error::Result;
use crate::log::revision;
use crate::{Change, ChangeKind, Repository, parts, text};
use serde::Serialize;
use std::hash::{DefaultHasher, Hash, Hasher};
use ts_rs::TS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitRefs")]
pub struct Refs {
    /// Those that were used last come first.
    pub branches: Vec<Branch>,
    pub tags: Vec<Tag>,
    pub remotes: Vec<Remote>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitBranch")]
pub struct Branch {
    /// `feature/pay`, without the name of the server.
    pub name: String,
    /// The server it is on, or `None` for a branch of one's own.
    pub remote: Option<String>,
    pub commit: String,
    pub subject: String,
    /// Seconds since 1970.
    #[ts(type = "number")]
    pub time: i64,
    /// `origin/feature/pay`.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// The branch on the server was deleted.
    pub gone: bool,
    pub current: bool,
    /// Another working tree that has checked it out.
    pub worktree: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitTag")]
pub struct Tag {
    pub name: String,
    pub commit: String,
    #[ts(type = "number")]
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitRemote")]
pub struct Remote {
    pub name: String,
    pub url: String,
}

/// Changes that were put aside.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitStash")]
pub struct Stash {
    pub id: String,
    pub branch: String,
    pub message: String,
    #[ts(type = "number")]
    pub time: i64,
}

impl Repository {
    pub fn refs(&self) -> Result<Refs> {
        let remotes = self.remotes()?;
        const FIELDS: [&str; 9] = [
            "%(refname)",
            "%(objectname)",
            "%(*objectname)",
            "%(upstream)",
            "%(upstream:track,nobracket)",
            "%(creatordate:unix)",
            "%(HEAD)",
            "%(symref)",
            "%(contents:subject)",
        ];
        let format = format!("--format={}", FIELDS.join("%00"));
        let out = self.read(&[
            "for-each-ref",
            "--sort=-creatordate",
            &format,
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])?;
        let elsewhere = self.worktrees();
        let mut refs = Refs::default();
        for line in text(&out).lines() {
            let fields: Vec<&str> = line.splitn(FIELDS.len(), '\0').collect();
            let [name, commit, tagged, upstream, track, time, head, link, subject] = fields[..] else {
                continue;
            };
            let time = time.parse().unwrap_or(0);
            if let Some(name) = name.strip_prefix("refs/tags/") {
                let commit = if tagged.is_empty() { commit } else { tagged };
                refs.tags.push(Tag {
                    name: name.to_owned(),
                    commit: commit.to_owned(),
                    time,
                });
                continue;
            }
            // `origin/HEAD` is only another name for the main branch.
            if !link.is_empty() {
                continue;
            }
            let (name, remote) = match (
                name.strip_prefix("refs/heads/"),
                name.strip_prefix("refs/remotes/"),
            ) {
                (Some(name), _) => (name, None),
                (_, Some(full)) => match split_remote(full, &remotes) {
                    Some((remote, name)) => (name, Some(remote.to_owned())),
                    None => continue,
                },
                _ => continue,
            };
            let count = |word: &str| {
                let rest = track.split(word).nth(1)?;
                rest.trim().split(',').next()?.trim().parse().ok()
            };
            let is_own = remote.is_none();
            refs.branches.push(Branch {
                name: name.to_owned(),
                remote,
                commit: commit.to_owned(),
                subject: subject.to_owned(),
                time,
                upstream: upstream.strip_prefix("refs/remotes/").map(str::to_owned),
                ahead: count("ahead ").unwrap_or(0),
                behind: count("behind ").unwrap_or(0),
                gone: track == "gone",
                current: head == "*",
                worktree: elsewhere
                    .iter()
                    .find(|(branch, _)| is_own && head != "*" && branch == name)
                    .map(|(_, path)| path.clone()),
            });
        }
        refs.remotes = remotes;
        Ok(refs)
    }

    /// Something that is different after any branch, tag or stash has changed.
    pub fn fingerprint(&self) -> Result<String> {
        let out = self.read(&["for-each-ref", "--format=%(objectname) %(refname)"])?;
        let mut hasher = DefaultHasher::new();
        out.hash(&mut hasher);
        Ok(format!("{:x}", hasher.finish()))
    }

    pub fn remotes(&self) -> Result<Vec<Remote>> {
        let out = self.read(&["config", "--list", "--includes", "-z"])?;
        let mut remotes: Vec<Remote> = Vec::new();
        for setting in parts(&out) {
            let (key, url) = setting.split_once('\n').unwrap_or((&setting, ""));
            let name = key.strip_prefix("remote.").and_then(|k| k.strip_suffix(".url"));
            // A second URL is only used for pushing.
            if let Some(name) = name
                && !remotes.iter().any(|r| r.name == name)
            {
                remotes.push(Remote {
                    name: name.to_owned(),
                    url: url.to_owned(),
                });
            }
        }
        Ok(remotes)
    }

    /// The branches of other working trees, and where those are.
    fn worktrees(&self) -> Vec<(String, String)> {
        let Ok(out) = self.read(&["worktree", "list", "--porcelain"]) else {
            return Vec::new();
        };
        let (mut list, mut path) = (Vec::new(), String::new());
        for line in text(&out).lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = p.to_owned();
            } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                list.push((branch.to_owned(), path.clone()));
            }
        }
        list
    }

    pub fn stashes(&self) -> Result<Vec<Stash>> {
        let out = self.read(&["stash", "list", "-z", "--format=tformat:%H%x00%ct%x00%gs"])?;
        let all: Vec<String> = parts(&out).collect();
        let stashes = all.chunks(3).filter_map(|fields| {
            let [id, time, title] = fields else { return None };
            // `WIP on main: 5ed91e5 Subject` or `On main: What I wrote`.
            let (place, message) = title.split_once(": ").unwrap_or(("", title));
            let branch = place.rsplit("n ").next().unwrap_or_default();
            let is_unnamed = place.starts_with("WIP on ");
            Some(Stash {
                id: id.clone(),
                branch: branch.to_owned(),
                message: if is_unnamed {
                    String::new()
                } else {
                    message.to_owned()
                },
                time: time.parse().unwrap_or(0),
            })
        });
        Ok(stashes.collect())
    }

    /// What was put aside, compared with the commit it was made on.
    pub fn stashed(&self, id: &str) -> Result<Vec<Change>> {
        let id = revision(id)?;
        let mut files = self.between(&format!("{id}^1"), id)?;
        // Files that git did not know are in a commit of their own.
        if let Ok(out) = self.read(&["ls-tree", "-r", "-z", "--name-only", &format!("{id}^3")]) {
            files.extend(parts(&out).map(|path| Change::new(path, ChangeKind::Untracked)));
        }
        Ok(files)
    }
}

/// The name of a server can contain slashes, like that of a branch.
pub(crate) fn split_remote<'a>(full: &'a str, remotes: &'a [Remote]) -> Option<(&'a str, &'a str)> {
    let known = remotes.iter().filter_map(|r| {
        let name = full.strip_prefix(&r.name)?.strip_prefix('/')?;
        Some((r.name.as_str(), name))
    });
    known
        .max_by_key(|(remote, _)| remote.len())
        .or_else(|| full.split_once('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_with_slashes() {
        let remotes = ["origin", "team", "team/fork"].map(|name| Remote {
            name: name.into(),
            url: String::new(),
        });
        let split = |full| split_remote(full, &remotes);
        assert_eq!(split("origin/feature/pay"), Some(("origin", "feature/pay")));
        assert_eq!(split("team/fork/main"), Some(("team/fork", "main")));
        assert_eq!(split("gone/main"), Some(("gone", "main")));
    }
}
