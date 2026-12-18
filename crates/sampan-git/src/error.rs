use serde::Serialize;
use ts_rs::TS;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("git is not installed")]
    NoGit,
    /// `message` is what git has said.
    #[error("{message}")]
    Refused { why: Why, message: String },
    #[error("{0}")]
    Io(String),
    #[error("git has said something that makes no sense: {0}")]
    Malformed(String),
}

/// Why git has refused something, as far as there is something to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitWhy")]
pub enum Why {
    /// The folder belongs to another user of the computer.
    Distrusted,
    /// Git does not know the name of the user.
    Identity,
    /// Changes that are not committed would be lost.
    LocalChanges,
    /// Files that git does not know are in the way.
    UntrackedFiles,
    /// The other side has commits that are missing here.
    Rejected,
    /// Both sides have commits of their own.
    Diverged,
    /// The same lines were changed on both sides. Someone has to decide.
    Conflicts,
    /// The password is wrong, or there is none.
    Access,
    /// The server cannot be reached.
    Network,
    NoRemote,
    /// The branch belongs to none on a server.
    NoUpstream,
    NothingToCommit,
    Exists,
    /// The commits of a branch are nowhere else.
    NotMerged,
    /// Another git is at work, or one has crashed.
    Locked,
    Cancelled,
    Other,
}

/// What git says when it refuses. The first that fits counts. This works
/// because git is told to speak English.
#[rustfmt::skip]
const SAYS: &[(Why, &[&str])] = &[
    (Why::Cancelled, &["unable to read askpass response"]),
    (Why::Distrusted, &["detected dubious ownership"]),
    (Why::Identity, &[
        "Please tell me who you are", "unable to auto-detect email address", "empty ident name",
        "was given and auto-detection is disabled",
    ]),
    (Why::UntrackedFiles, &["untracked working tree files would be", "untracked files would be"]),
    (Why::LocalChanges, &[
        "our local changes to the following files would be", "local changes would be overwritten",
        "commit your changes or stash them", "You have unstaged changes",
        "Your index contains uncommitted changes",
    ]),
    (Why::Diverged, &[
        "Need to specify how to reconcile divergent branches", "Not possible to fast-forward",
        "Diverging branches can't be fast-forwarded",
    ]),
    (Why::Rejected, &["[rejected]", "(fetch first)", "(non-fast-forward)", "(stale info)"]),
    (Why::Conflicts, &[
        "CONFLICT (", "fix conflicts and", "after resolving the conflicts", "Resolve all conflicts manually",
        "you need to resolve your current index first", "unmerged files", "could not apply",
    ]),
    (Why::NothingToCommit, &["nothing to commit", "nothing added to commit", "no changes added to commit"]),
    (Why::Access, &[
        "Authentication failed", "Permission denied (", "could not read Username", "could not read Password",
        "Invalid username or", "HTTP Basic: Access denied", "Host key verification failed",
        "The requested URL returned error: 401", "The requested URL returned error: 403",
        "Repository not found", "fatal: repository '",
    ]),
    (Why::NoRemote, &[
        "No configured push destination", "No remote repository specified",
        "does not appear to be a git repository",
    ]),
    (Why::Network, &[
        "Could not resolve host", "Failed to connect to", "Connection refused", "Connection timed out",
        "Operation timed out", "Network is unreachable", "SSL_connect", "SSL_ERROR", "Recv failure",
        "The remote end hung up unexpectedly", "early EOF",
    ]),
    (Why::NoUpstream, &["There is no tracking information for the current branch"]),
    (Why::NotMerged, &["is not fully merged"]),
    (Why::Exists, &["already exists"]),
    (Why::Locked, &[".lock': File exists", "Another git process seems to be running"]),
];

impl Why {
    pub(crate) fn of(said: &str) -> Why {
        let fits = |texts: &[&str]| texts.iter().any(|text| said.contains(text));
        SAYS.iter()
            .find(|(_, texts)| fits(texts))
            .map_or(Why::Other, |(why, _)| *why)
    }
}

impl Error {
    pub(crate) fn refused(said: &str) -> Self {
        Error::Refused {
            why: Why::of(said),
            message: clean(said),
        }
    }

    pub fn why(&self) -> Option<Why> {
        match self {
            Error::Refused { why, .. } => Some(*why),
            _ => None,
        }
    }
}

/// What people want to read of an answer: without advice for the command line.
fn clean(said: &str) -> String {
    let lines: Vec<&str> = said
        .lines()
        .map(|l| l.rsplit('\r').next().unwrap_or(l).trim_end())
        .filter(|l| !l.starts_with("hint:") && !l.is_empty())
        .collect();
    lines.join("\n").trim().to_owned()
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_cleaned_up() {
        let said = "Counting: 10%\rCounting: 100%, done.\nTo github.com:a/b\n ! [rejected]  main -> main (fetch first)\nerror: failed to push\nhint: Updates were rejected\nhint: See the note\n";
        let e = Error::refused(said);
        assert_eq!(e.why(), Some(Why::Rejected));
        assert_eq!(
            e.to_string(),
            "Counting: 100%, done.\nTo github.com:a/b\n ! [rejected]  main -> main (fetch first)\nerror: failed to push"
        );
    }
}
