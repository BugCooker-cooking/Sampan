//! Who has written a line, when and why.

use crate::Repository;
use crate::error::{Error, Result};
use crate::text;
use serde::Serialize;
use std::collections::HashMap;
use ts_rs::TS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitBlame")]
pub struct Blame {
    pub commits: Vec<BlameCommit>,
    /// For every line the position of its commit.
    pub lines: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "GitBlameCommit")]
pub struct BlameCommit {
    /// Empty for lines that are not committed yet.
    pub id: String,
    pub author: String,
    #[ts(type = "number")]
    pub time: i64,
    pub subject: String,
    /// What the file was called then.
    pub path: String,
    /// The commit before that one, to look further back.
    pub previous: Option<String>,
}

impl Repository {
    /// `contents` is the file as it is in the editor, which may not be saved.
    pub fn blame(&self, path: &str, contents: &[u8]) -> Result<Blame> {
        let args = [
            "blame",
            "--porcelain",
            "-w",
            "--no-textconv",
            "--contents",
            "-",
            "--",
            path,
        ];
        // An empty input would be taken for none.
        if contents.is_empty() {
            return Ok(Blame::default());
        }
        parse(&text(&self.read_with(&args, contents)?))
    }
}

fn parse(out: &str) -> Result<Blame> {
    let mut blame = Blame::default();
    let mut known: HashMap<String, u32> = HashMap::new();
    let mut current = 0;
    for line in out.lines() {
        if line.starts_with('\t') {
            blame.lines.push(current);
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key.len() >= 40 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
            current = *known.entry(key.to_owned()).or_insert_with(|| {
                let is_new = key.bytes().all(|b| b == b'0');
                blame.commits.push(BlameCommit {
                    id: if is_new { String::new() } else { key.to_owned() },
                    ..BlameCommit::default()
                });
                blame.commits.len() as u32 - 1
            });
            continue;
        }
        let commit = blame
            .commits
            .get_mut(current as usize)
            .ok_or_else(|| Error::Malformed(line.to_owned()))?;
        match key {
            "author" => commit.author = value.to_owned(),
            "author-time" => commit.time = value.parse().unwrap_or(0),
            "summary" => commit.subject = value.to_owned(),
            "filename" => commit.path = value.to_owned(),
            "previous" => commit.previous = value.split(' ').next().map(str::to_owned),
            _ => {}
        }
    }
    Ok(blame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_is_described_once() {
        let a = "a".repeat(40);
        let none = "0".repeat(40);
        let out = format!(
            "{a} 1 1 2\nauthor Li\nauthor-time 1700000000\nsummary First\nfilename A.java\n\tclass A {{\n{a} 2 2\n\t}}\n{none} 3 3 1\nauthor Not Committed Yet\nauthor-time 1800000000\nsummary Version of A.java\nprevious {a} A.java\nfilename A.java\n\t// new\n{a} 3 4 1\n\tend\n"
        );
        let blame = parse(&out).unwrap();
        assert_eq!(blame.lines, [0, 0, 1, 0]);
        assert_eq!(
            (blame.commits[0].author.as_str(), blame.commits[0].time),
            ("Li", 1_700_000_000)
        );
        assert_eq!(blame.commits[1].id, "");
        assert_eq!(blame.commits[1].previous.as_deref(), Some(a.as_str()));
    }
}
