//! Files of a project. Every path is checked against the project folder.

use crate::error::{ErrorCode, HostError, Result};
use crate::search::HitKind;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use ts_rs::TS;

/// Larger files are not opened; an editor for them needs a different design.
pub const MAX_TEXT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DirEntry {
    /// `com/acme/shop` if the folders in between hold nothing else.
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    /// Build output and the like: shown, but not indexed.
    pub excluded: bool,
    /// What a Java file declares.
    pub kind: Option<HitKind>,
    /// What a folder is for.
    pub role: Option<FolderRole>,
    /// Whether the tests in it can be run.
    pub has_tests: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FolderRole {
    Module,
    Sources,
    Tests,
    Resources,
    TestResources,
}

/// What is known about a file or folder besides its name.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    pub kind: Option<HitKind>,
    pub role: Option<FolderRole>,
    pub has_tests: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextFile {
    pub path: String,
    pub text: String,
    /// Pass it back when saving, so that changes made by others are noticed.
    pub version: String,
    /// `UTF-8` or `GB18030`. The file is saved the way it was read.
    pub encoding: String,
    /// In the text all of them are `\n`.
    pub line_ends: LineEnds,
    pub read_only: bool,
}

/// How the lines of a file end: usually with `\r\n` on Windows, and with `\r`
/// in very old files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LineEnds {
    #[default]
    Lf,
    Crlf,
    Cr,
}

impl LineEnds {
    /// Editors only know `\n`. Returns such a text, and what most lines of the
    /// file have ended with.
    pub fn split_off(text: String) -> (String, Self) {
        if !text.contains('\r') {
            return (text, LineEnds::Lf);
        }
        let count = |end: &str| text.matches(end).count();
        let crlf = count("\r\n");
        let (lf, cr) = (count("\n") - crlf, count("\r") - crlf);
        let most = match crlf.max(cr) {
            n if n < lf => LineEnds::Lf,
            n if n == crlf => LineEnds::Crlf,
            _ => LineEnds::Cr,
        };
        (text.replace("\r\n", "\n").replace('\r', "\n"), most)
    }

    pub fn put_back(self, text: &str) -> Cow<'_, str> {
        match self {
            LineEnds::Lf => text.into(),
            LineEnds::Crlf => text.replace('\n', "\r\n").into(),
            LineEnds::Cr => text.replace('\n', "\r").into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NewEntry {
    File,
    Folder,
}

/// Folders that never contain sources of the project itself.
pub fn is_excluded_dir(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match &*name {
        ".git" | ".svn" | ".hg" | ".idea" | ".vscode" | ".gradle" | ".mvn" | ".DS_Store" | "node_modules" => {
            true
        }
        "target" => path
            .parent()
            .is_some_and(|p| p.join("pom.xml").is_file() || p.join("Cargo.toml").is_file()),
        "build" => path
            .parent()
            .is_some_and(|p| p.join("build.gradle").is_file() || p.join("build.gradle.kts").is_file()),
        "dist" => path.parent().is_some_and(|p| p.join("package.json").is_file()),
        // A linked Git worktree is a second copy of a project. Agents like to
        // create them inside the project itself.
        _ => std::fs::read_to_string(path.join(".git")).is_ok_and(|link| link.contains("/worktrees/")),
    }
}

/// Checks that a path lies in the project, also after following links.
pub fn resolve(root: &Path, path: &str) -> Result<PathBuf> {
    let path = Path::new(path);
    let forbidden = || {
        HostError::new(
            ErrorCode::Forbidden,
            format!("{} is outside the project", path.display()),
        )
    };
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) || !path.starts_with(root)
    {
        return Err(forbidden());
    }
    // A new file does not exist yet, so its closest existing folder is checked.
    let existing = path.ancestors().find(|p| p.exists()).unwrap_or(root);
    let real_root = std::fs::canonicalize(root)?;
    if !std::fs::canonicalize(existing)?.starts_with(&real_root) {
        return Err(forbidden());
    }
    Ok(path.to_path_buf())
}

fn visible(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let hidden = |p: &Path| {
        matches!(
            p.file_name().and_then(|n| n.to_str()),
            Some(".git" | ".svn" | ".DS_Store")
        )
    };
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| !hidden(p))
        .collect())
}

/// Lists a folder: folders first, then files, by name.
pub fn list(dir: &Path, facts: impl Fn(&Path) -> Facts) -> Result<Vec<DirEntry>> {
    let mut entries: Vec<DirEntry> = visible(dir)?
        .into_iter()
        .map(|mut path| {
            let is_dir = path.is_dir();
            let excluded = is_dir && is_excluded_dir(&path);
            // Nobody wants to open `com`, `acme` and `shop` one by one. Packages
            // are kept apart from the folder they start in.
            let is_root = |p: &Path| {
                let looks_like_it = ["java", "resources"].iter().any(|n| p.ends_with(n))
                    && p.ancestors().nth(2).is_some_and(|a| a.ends_with("src"));
                looks_like_it || facts(p).role.is_some()
            };
            while is_dir && !excluded && !is_root(&path) {
                match visible(&path).unwrap_or_default().as_slice() {
                    [only] if only.is_dir() && !only.is_symlink() && !is_excluded_dir(only) => {
                        path = only.clone()
                    }
                    _ => break,
                }
            }
            let Facts {
                kind,
                role,
                has_tests,
            } = facts(&path);
            DirEntry {
                name: path
                    .strip_prefix(dir)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/"),
                kind,
                role,
                has_tests,
                path: path.to_string_lossy().into_owned(),
                excluded,
                is_dir,
            }
        })
        .collect();
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(entries)
}

fn version(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    Ok(format!("{}-{}", modified.as_nanos(), meta.len()))
}

pub fn decode(bytes: Vec<u8>) -> Option<(String, &'static str)> {
    if bytes.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    match String::from_utf8(bytes) {
        Ok(text) => Some((text, "UTF-8")),
        // The encodings of Chinese Windows are subsets of GB18030.
        Err(e) => encoding_rs::GB18030
            .decode_without_bom_handling_and_without_replacement(e.as_bytes())
            .map(|text| (text.into_owned(), "GB18030")),
    }
}

pub fn encode<'a>(text: &'a str, encoding: &str) -> Result<Cow<'a, [u8]>> {
    match encoding {
        "UTF-8" => Ok(text.as_bytes().into()),
        "GB18030" => Ok(encoding_rs::GB18030.encode(text).0),
        other => Err(HostError::invalid(format!("cannot write {other}"))),
    }
}

pub fn read(path: &Path) -> Result<TextFile> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_TEXT {
        return Err(HostError::invalid("the file is too large to edit"));
    }
    let version = version(path)?;
    let Some((text, encoding)) = decode(std::fs::read(path)?) else {
        return Err(HostError::invalid("this is not a text file"));
    };
    let (text, line_ends) = LineEnds::split_off(text);
    Ok(TextFile {
        path: path.to_string_lossy().into_owned(),
        text,
        version,
        encoding: encoding.to_owned(),
        line_ends,
        read_only: meta.permissions().readonly(),
    })
}

/// Saves a file and returns its new version. With `expected`, the file must
/// still be the one that was read.
pub fn write(
    path: &Path,
    text: &str,
    encoding: &str,
    line_ends: LineEnds,
    expected: Option<&str>,
) -> Result<String> {
    if let Some(expected) = expected
        && path.exists()
        && version(path)? != expected
    {
        return Err(HostError::new(
            ErrorCode::Conflict,
            "the file was changed by another program",
        ));
    }
    let text = line_ends.put_back(text);
    let bytes = encode(&text, encoding)?;
    // Written in place rather than through a temporary file: this keeps the
    // permissions, hard links and file watchers of other programs intact.
    std::fs::write(path, bytes)?;
    version(path)
}

pub fn create(path: &Path, what: NewEntry, text: &str) -> Result<()> {
    if path.exists() {
        return Err(HostError::invalid(format!("{} already exists", path.display())));
    }
    match what {
        NewEntry::Folder => std::fs::create_dir_all(path)?,
        NewEntry::File => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)?;
        }
    }
    Ok(())
}

pub fn rename(from: &Path, to: &Path) -> Result<()> {
    // On a case-insensitive disk `order.java` and `Order.java` are one file.
    let only_case = from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase();
    if to.exists() && !only_case {
        return Err(HostError::invalid(format!("{} already exists", to.display())));
    }
    Ok(std::fs::rename(from, to)?)
}

/// Moves to the trash, so that a mistake can be undone.
pub fn delete(path: &Path) -> Result<()> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut context = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        // The default asks Finder to do it, which needs a permission.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context
        .delete(path)
        .map_err(|e| HostError::new(ErrorCode::Io, e.to_string()))
}

/// Converts an offset in UTF-16 units, which editors count in, to bytes.
pub fn byte_offset(text: &str, utf16: usize) -> usize {
    if text.is_ascii() {
        return utf16.min(text.len());
    }
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= utf16 {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_must_stay_inside_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap().join("project");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.parent().unwrap().join("secret"), "x").unwrap();
        let at = |p: &str| resolve(&root, &root.join(p).to_string_lossy());

        assert!(at("src").is_ok());
        assert!(
            at("src/new/Deep.java").is_ok(),
            "files that do not exist yet are fine"
        );
        assert_eq!(at("../secret").unwrap_err().code, ErrorCode::Forbidden);
        assert_eq!(
            resolve(&root, "/etc/passwd").unwrap_err().code,
            ErrorCode::Forbidden
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.parent().unwrap(), root.join("link")).unwrap();
            assert_eq!(at("link/secret").unwrap_err().code, ErrorCode::Forbidden);
        }
    }

    #[test]
    fn saving_notices_changes_made_by_others() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("A.java");
        std::fs::write(&file, "one").unwrap();
        let read_first = read(&file).unwrap();
        let after = write(&file, "two!", "UTF-8", LineEnds::Lf, Some(&read_first.version)).unwrap();
        assert_ne!(after, read_first.version);
        let stale = write(&file, "three", "UTF-8", LineEnds::Lf, Some(&read_first.version)).unwrap_err();
        assert_eq!(stale.code, ErrorCode::Conflict);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two!");
    }

    #[test]
    fn gbk_files_keep_their_encoding() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("old.properties");
        let (bytes, _, _) = encoding_rs::GBK.encode("名称=订单");
        std::fs::write(&file, &bytes).unwrap();
        let opened = read(&file).unwrap();
        assert_eq!(
            (opened.text.as_str(), opened.encoding.as_str()),
            ("名称=订单", "GB18030")
        );
        write(&file, &opened.text, &opened.encoding, opened.line_ends, None).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), &*bytes);

        std::fs::write(&file, [1, 0, 2]).unwrap();
        assert!(read(&file).is_err(), "binary files are refused");
    }

    #[test]
    fn line_ends_survive() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("A.java");
        let there_and_back = |before: &str| {
            std::fs::write(&file, before).unwrap();
            let opened = read(&file).unwrap();
            assert!(!opened.text.contains('\r'), "{:?}", opened.text);
            write(&file, &opened.text, "UTF-8", opened.line_ends, None).unwrap();
            (opened.line_ends, std::fs::read_to_string(&file).unwrap())
        };
        for (text, ends) in [
            ("a\nb\n", LineEnds::Lf),
            ("a\r\nb\r\n", LineEnds::Crlf),
            ("a\rb\r", LineEnds::Cr),
            ("no end", LineEnds::Lf),
        ] {
            assert_eq!(there_and_back(text), (ends, text.to_owned()));
        }
        // With several kinds, the one that is there most often wins.
        let (ends, after) = there_and_back("a\r\nb\r\nc\n");
        assert_eq!((ends, after.as_str()), (LineEnds::Crlf, "a\r\nb\r\nc\r\n"));
    }

    #[test]
    fn nested_worktrees_are_excluded() {
        let tmp = tempfile::tempdir().unwrap();
        let copy = tmp.path().join("agent-task");
        std::fs::create_dir(&copy).unwrap();
        assert!(!is_excluded_dir(&copy));
        std::fs::write(copy.join(".git"), "gitdir: /repo/.git/worktrees/agent-task\n").unwrap();
        assert!(is_excluded_dir(&copy));
    }

    #[test]
    fn folders_in_between_are_joined() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("src/main/java/com/acme/shop/web")).unwrap();
        std::fs::write(tmp.path().join("src/main/java/com/acme/shop/App.java"), "").unwrap();
        std::fs::write(tmp.path().join("Readme.md"), "").unwrap();
        let names = |dir: &str| {
            list(&tmp.path().join(dir), |_| Facts::default())
                .unwrap()
                .into_iter()
                .map(|e| e.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(""), ["src/main/java", "Readme.md"]);
        assert_eq!(names("src/main/java"), ["com/acme/shop"]);
        assert_eq!(names("src/main/java/com/acme/shop"), ["web", "App.java"]);
    }

    #[test]
    fn offsets() {
        assert_eq!(byte_offset("a订😀b", 0), 0);
        assert_eq!(byte_offset("a订😀b", 2), 4);
        assert_eq!(byte_offset("a订😀b", 4), 8);
        assert_eq!(byte_offset("abc", 9), 3);
    }
}
