//! Files with statements, and the databases they are for.
//!
//! What somebody types into a console is kept in a file outside of the project.
//! It is a file like any other, so it can be edited, searched and saved. Files
//! of the project can be tied to a database as well.

use super::sources::FileTarget;
use crate::error::Result;
use crate::files::{self, NewEntry};
use crate::project::Project;
use serde::Serialize;
use std::path::{Path, PathBuf};
use ts_rs::TS;

/// A file outside of the project that has statements in it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Console {
    pub path: String,
    /// Without `.sql`.
    pub name: String,
    pub target: FileTarget,
}

/// A name that every system accepts for a file.
fn cleaned(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(['.', ' ']);
    // Windows has devices with these names.
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let is_device = DEVICES.contains(&name.to_lowercase().as_str());
    match name {
        "" => "console".to_owned(),
        _ if is_device => format!("{name}_"),
        _ => name.chars().take(80).collect(),
    }
}

impl Project {
    /// The folder with the consoles of this project.
    pub(crate) fn console_folder(&self) -> PathBuf {
        let name = crate::compile::folder_name(&self.root);
        self.shared.dirs.data.join("consoles").join(name)
    }

    /// Checks the path of a file that can be read and written: one of the
    /// project, or a console.
    pub fn editable(&self, path: &str) -> Result<PathBuf> {
        let folder = self.console_folder();
        if Path::new(path).starts_with(&folder) {
            return files::resolve(&folder, path);
        }
        files::resolve(&self.root, path)
    }

    fn console(&self, path: &str) -> Result<PathBuf> {
        files::resolve(&self.console_folder(), path)
    }

    /// All consoles, by name.
    pub fn consoles(&self) -> Vec<Console> {
        let targets = self.database_settings().files;
        let found = std::fs::read_dir(self.console_folder())
            .into_iter()
            .flatten()
            .flatten();
        let mut consoles: Vec<Console> = found
            .map(|entry| entry.path())
            .filter(|p| p.extension().is_some_and(|e| e == "sql"))
            .map(|p| {
                let path = p.to_string_lossy().into_owned();
                Console {
                    name: p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                    target: targets.get(&path).cloned().unwrap_or_default(),
                    path,
                }
            })
            .collect();
        consoles.sort_by_cached_key(|c| natural(&c.name));
        consoles
    }

    /// A path for a new console that is not taken yet.
    fn free_console(&self, name: &str) -> PathBuf {
        let (folder, name) = (self.console_folder(), cleaned(name));
        let numbered = (2..).map(|n| format!("{name} {n}"));
        std::iter::once(name.clone())
            .chain(numbered)
            .map(|name| folder.join(format!("{name}.sql")))
            .find(|path| !path.exists())
            .unwrap_or(folder)
    }

    /// A console for a database: the one there is, or a new one.
    pub fn open_console(&self, source: &str, schema: &str, text: Option<&str>) -> Result<Console> {
        let of_source = |c: &Console| c.target.source == source;
        if text.is_none()
            && let Some(known) = self.consoles().into_iter().find(of_source)
        {
            return Ok(known);
        }
        let view = self.source(source)?.view;
        let path = self.free_console(&view.name);
        files::create(&path, NewEntry::File, text.unwrap_or_default())?;
        let target = FileTarget {
            source: source.to_owned(),
            schema: schema.to_owned(),
        };
        let path = path.to_string_lossy().into_owned();
        self.send_to(&path, Some(target.clone()))?;
        let name = Path::new(&path).file_stem().unwrap_or_default();
        Ok(Console {
            name: name.to_string_lossy().into_owned(),
            target,
            path,
        })
    }

    pub fn rename_console(&self, path: &str, name: &str) -> Result<Console> {
        let from = self.console(path)?;
        let name = cleaned(name);
        let to = from.with_file_name(format!("{name}.sql"));
        if to != from {
            files::rename(&from, &to)?;
        }
        let target = self.file_target(path);
        self.send_to(path, None)?;
        let path = to.to_string_lossy().into_owned();
        self.send_to(&path, Some(target.clone()))?;
        Ok(Console { path, name, target })
    }

    /// Moves a console to the trash.
    pub fn delete_console(&self, path: &str) -> Result<()> {
        files::delete(&self.console(path)?)?;
        self.send_to(path, None)
    }

    /// The database that the statements in a file are for.
    pub fn file_target(&self, path: &str) -> FileTarget {
        let mut settings = self.database_settings();
        settings.files.remove(path).unwrap_or_default()
    }

    /// Ties a file to a database, or unties it.
    pub fn send_to(&self, path: &str, target: Option<FileTarget>) -> Result<()> {
        self.change_databases(|d| match target.filter(|t| !t.source.is_empty()) {
            Some(target) => drop(d.files.insert(path.to_owned(), target)),
            None => drop(d.files.remove(path)),
        })
    }
}

/// For an order in which `shop 10` comes after `shop 9`.
pub(super) fn natural(name: &str) -> Vec<(String, u64)> {
    let mut parts: Vec<(String, u64)> = vec![(String::new(), 0)];
    let mut was_digit = false;
    for c in name.to_lowercase().chars() {
        let last = parts.last_mut().expect("there is always one");
        match c.to_digit(10) {
            Some(digit) => last.1 = last.1.saturating_mul(10).saturating_add(u64::from(digit)),
            None if was_digit => parts.push((c.to_string(), 0)),
            None => last.0.push(c),
        }
        was_digit = c.is_ascii_digit();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_fit_for_files() {
        assert_eq!(cleaned("shop (dev)"), "shop (dev)");
        assert_eq!(cleaned(" a/b:c "), "a b c");
        assert_eq!(cleaned("..\\..\\x"), "x");
        assert_eq!(cleaned("订单库"), "订单库");
        assert_eq!(cleaned("NUL"), "NUL_");
        assert_eq!(cleaned("///"), "console");
    }

    #[test]
    fn numbers_are_sorted_as_numbers() {
        let mut names = ["shop 10", "Shop 9", "shop", "order 2"];
        names.sort_by_cached_key(|n| natural(n));
        assert_eq!(names, ["order 2", "shop", "Shop 9", "shop 10"]);
    }
}
