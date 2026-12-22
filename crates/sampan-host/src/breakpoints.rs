//! Breakpoints as the user sees them: marks at lines of source files. They
//! stay with their code when a file changes, in the IDE or outside of it.

use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::files::decode;
use crate::index::binary_name;
use crate::lines::LineMap;
use crate::project::Project;
use sampan_debug::session::{ExceptionRule, Halt, LineScope, Place};
use sampan_java::decl::SourceUnit;
use sampan_java::places::{self, What};
use sampan_java::syntax;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

/// Lines are kept for finding them again. Nobody needs all of a long one.
const MAX_CODE: usize = 200;

/// What is remembered for the debugger of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DebugSettings {
    pub breakpoints: Vec<Breakpoint>,
    pub exceptions: Vec<ExceptionRule>,
    /// Nothing stops the program while this is set.
    pub muted: bool,
    /// Expressions that are shown at every stop.
    pub watches: Vec<String>,
    /// The program on another computer that was debugged last: `host:port`.
    pub remote: String,
}

impl Default for DebugSettings {
    fn default() -> Self {
        // An exception that nobody catches is always worth a look.
        let uncaught = ExceptionRule {
            class: String::new(),
            caught: false,
            uncaught: true,
        };
        DebugSettings {
            breakpoints: Vec::new(),
            exceptions: vec![uncaught],
            muted: false,
            watches: Vec::new(),
            remote: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Breakpoint {
    pub id: u32,
    /// The file, or the archive for library code.
    pub path: String,
    pub library_type: Option<String>,
    /// Counted from 0.
    pub line: u32,
    /// The code in that line, by which it is found again.
    pub code: String,
    pub kind: BreakpointKind,
    /// Whether lambdas start in this line, so that `scope` makes a difference.
    pub lambdas: bool,
    pub scope: LineScope,
    pub enabled: bool,
    /// Only stops if this is true. May be empty.
    pub condition: String,
    /// Written to the console at every hit. May be empty.
    pub log: String,
    pub halt: Halt,
    /// Does not stop before it was hit this often.
    pub from_hit: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BreakpointKind {
    #[default]
    Line,
    /// Stops when the method is called.
    Method,
    /// Stops when the field gets a new value.
    Field,
}

impl Default for Breakpoint {
    fn default() -> Self {
        Breakpoint {
            id: 0,
            path: String::new(),
            library_type: None,
            line: 0,
            code: String::new(),
            kind: BreakpointKind::Line,
            lambdas: false,
            scope: LineScope::Line,
            enabled: true,
            condition: String::new(),
            log: String::new(),
            halt: Halt::All,
            from_hit: 0,
        }
    }
}

impl From<&What> for BreakpointKind {
    fn from(what: &What) -> Self {
        match what {
            What::Line => BreakpointKind::Line,
            What::Method { .. } => BreakpointKind::Method,
            What::Field { .. } => BreakpointKind::Field,
        }
    }
}

impl Breakpoint {
    pub fn is_in(&self, path: &Path, library_type: Option<&str>) -> bool {
        Path::new(&self.path) == path && self.library_type.as_deref() == library_type
    }

    /// Takes over what the user can choose. The place stays.
    pub fn change(&mut self, new: Breakpoint) {
        self.scope = new.scope;
        self.enabled = new.enabled;
        self.condition = new.condition;
        self.log = new.log;
        self.halt = new.halt;
        self.from_hit = new.from_hit;
    }

    /// Takes over what can be read in the line.
    fn look_at(&mut self, text: &str, tree: &tree_sitter::Tree) {
        self.code = code_at(text, self.line);
        self.lambdas = places::has_lambda(tree, self.line);
        if let Some(place) = places::place(text, tree, self.line, None)
            && place.line == self.line
        {
            self.kind = (&place.what).into();
        }
    }
}

fn code_at(text: &str, line: u32) -> String {
    let code = text.lines().nth(line as usize).unwrap_or("").trim();
    code.chars().take(MAX_CODE).collect()
}

/// A version of a source file, taken apart.
pub struct Version {
    text: Arc<str>,
    tree: tree_sitter::Tree,
    unit: SourceUnit,
}

impl Version {
    pub fn new(text: Arc<str>) -> Self {
        let tree = syntax::parse(&text);
        let unit = syntax::read_tree(&text, &tree);
        Version { text, tree, unit }
    }

    /// The types at the top of the file.
    fn types(&self) -> Vec<String> {
        let depth = |name: &str| name.matches('.').count();
        let top = match self.unit.package.as_str() {
            "" => 0,
            package => depth(package) + 1,
        };
        let names = self.unit.types.iter().map(|t| &t.name);
        names.filter(|n| depth(n) == top).cloned().collect()
    }

    /// Where a breakpoint is for the JVM. `line` is its line in this version.
    pub fn place(&self, kind: BreakpointKind, scope: LineScope, line: u32) -> Option<Place> {
        let types = self.types();
        let plain = Place::Line {
            types: types.clone(),
            line: line + 1,
            scope,
        };
        if kind == BreakpointKind::Line {
            return Some(plain);
        }
        Some(match places::place(&self.text, &self.tree, line, None)?.what {
            What::Line => plain,
            What::Method { name, last_line } => Place::Method {
                types,
                name,
                from: line + 1,
                to: last_line + 1,
            },
            What::Field { owner, name } => Place::Field {
                class: binary_name(&self.unit.package, &owner),
                name,
            },
        })
    }

    /// The line if it has code, or the next one that does.
    pub fn next_code(&self, line: u32) -> Option<Place> {
        let found = places::place(&self.text, &self.tree, line, None)?;
        match found.what {
            What::Field { .. } => None,
            what => self.place((&what).into(), LineScope::All, found.line),
        }
    }
}

impl Project {
    pub fn debug_settings(&self) -> DebugSettings {
        self.shared.settings.lock().project(&self.root).debug
    }

    /// Changes what is remembered for the debugger, and tells everyone.
    pub fn change_debug<T>(&self, change: impl FnOnce(&mut DebugSettings) -> T) -> Result<T> {
        let key = self.root.to_string_lossy().into_owned();
        let before = self.debug_settings();
        let (result, now) = self.shared.change_settings(|s| {
            let debug = &mut s.projects.entry(key).or_default().debug;
            (change(debug), debug.clone())
        })?;
        if now != before {
            self.shared.sink.send(Event::Breakpoints {
                project: self.id,
                debug: Box::new(now),
            });
            self.shared.debugger.breakpoints_changed(self);
        }
        Ok(result)
    }

    /// Removes the breakpoint in a line, or sets one at the line or at the
    /// next one with code. Returns the new one.
    pub fn toggle_breakpoint(
        &self,
        path: &Path,
        library_type: Option<&str>,
        line: u32,
    ) -> Result<Option<Breakpoint>> {
        let debug = self.debug_settings();
        let find = |line: u32| {
            let here = |b: &&Breakpoint| b.is_in(path, library_type) && b.line == line;
            debug.breakpoints.iter().find(here)
        };
        if let Some(old) = find(line) {
            self.change_debug(|d| d.breakpoints.retain(|b| b.id != old.id))?;
            return Ok(None);
        }
        let nothing = || HostError::new(ErrorCode::NoCode, "there is no code in this line");
        let text = match library_type {
            Some(name) => Some(self.library_text(path, name))
                .filter(|t| t.is_source)
                .map(|t| t.text),
            None => self.noted_text(path),
        }
        .ok_or_else(nothing)?;
        let tree = syntax::parse(&text);
        let exact = library_type.map_or_else(|| self.code_lines(path), |_| None);
        let place = places::place(&text, &tree, line, exact.as_ref()).ok_or_else(nothing)?;
        if let Some(known) = find(place.line) {
            return Ok(Some(known.clone()));
        }
        let mut new = Breakpoint {
            path: path.to_string_lossy().into_owned(),
            library_type: library_type.map(str::to_owned),
            line: place.line,
            ..Default::default()
        };
        new.look_at(&text, &tree);
        new.kind = (&place.what).into();
        self.change_debug(|d| {
            new.id = d.breakpoints.iter().map(|b| b.id).max().unwrap_or(0) + 1;
            d.breakpoints.push(new.clone());
        })?;
        Ok(Some(new))
    }

    /// The lines with code according to the compiler, if the file was compiled
    /// since it was changed.
    fn code_lines(&self, path: &Path) -> Option<BTreeSet<u32>> {
        let reactor = self.snapshot().reactor;
        // Nobody should have to wait for a build to set a breakpoint.
        self.builder
            .try_lock()?
            .code_lines(reactor.module_of(path)?, path)
    }

    /// The text of a file whose lines matter from now on.
    pub fn noted_text(&self, path: &Path) -> Option<Arc<str>> {
        let mut noted = self.noted.lock();
        if let Some(text) = noted.get(path) {
            return Some(text.clone());
        }
        let text: Arc<str> = read_text(path)?.into();
        noted.insert(path.to_path_buf(), text.clone());
        Some(text)
    }

    /// Writes a file with `write`, and lets everything that belongs to its
    /// lines move along. `lines` says where breakpoints are now, as pairs of
    /// their number and line. Those that are missing in it are gone.
    pub fn while_writing<T>(
        &self,
        path: &Path,
        text: &str,
        format: (&str, crate::files::LineEnds),
        lines: Option<&[(u32, u32)]>,
        write: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let result;
        let changed = {
            let mut noted = self.noted.lock();
            let matters = noted.contains_key(path) || self.shared.debugger.is_active(self.id);
            let before = match noted.get(path) {
                Some(text) => Some(text.clone()),
                None if matters => read_text(path).map(Arc::from),
                None => None,
            };
            result = self.with_history(path, false, write)?;
            self.track_written(path, text, format);
            if let Some(noted) = noted.get_mut(path) {
                *noted = text.into();
            }
            before
        };
        if let Some(before) = changed {
            self.text_changed(path, &before, text, lines);
        }
        Ok(result)
    }

    /// Looks at files and folders that were changed by others.
    pub fn changed_outside(&self, changed: &[PathBuf]) {
        let mut found = Vec::new();
        {
            let mut noted = self.noted.lock();
            for (path, text) in noted.iter_mut() {
                if changed.iter().any(|c| path.starts_with(c))
                    && let Some(now) = read_text(path)
                    && *now != **text
                {
                    let now: Arc<str> = now.into();
                    found.push((path.clone(), std::mem::replace(text, now.clone()), now));
                }
            }
        }
        for (path, before, now) in found {
            self.text_changed(&path, &before, &now, None);
        }
    }

    fn text_changed(&self, path: &Path, before: &Arc<str>, now: &str, lines: Option<&[(u32, u32)]>) {
        self.shared.debugger.text_changed(self.id, path, before);
        let mut debug = self.debug_settings().breakpoints;
        if !debug.iter().any(|b| b.is_in(path, None)) {
            return;
        }
        let map = LineMap::new(before, now);
        let tree = syntax::parse(now);
        let mut taken = BTreeSet::new();
        debug.retain_mut(|b| {
            if !b.is_in(path, None) {
                return true;
            }
            match lines {
                Some(lines) => match lines.iter().find(|(id, _)| *id == b.id) {
                    Some((_, line)) => b.line = *line,
                    None => return false,
                },
                None => b.line = map.nearest(b.line),
            }
            b.look_at(now, &tree);
            taken.insert(b.line)
        });
        let _ = self.change_debug(|d| d.breakpoints = debug);
    }

    /// Files may have changed while the project was closed.
    pub fn find_breakpoints_again(&self) {
        let mut debug = self.debug_settings().breakpoints;
        let mut versions: HashMap<String, Option<(Arc<str>, tree_sitter::Tree)>> = HashMap::new();
        for b in debug.iter_mut().filter(|b| b.library_type.is_none()) {
            let version = versions.entry(b.path.clone()).or_insert_with(|| {
                let text = self.noted_text(Path::new(&b.path))?;
                let tree = syntax::parse(&text);
                Some((text, tree))
            });
            // A file that is gone may come back with another branch.
            let Some((text, tree)) = version else { continue };
            if code_at(text, b.line) != b.code {
                let same = (0..).zip(text.lines()).filter(|(_, l)| l.trim() == b.code);
                let closest = same.map(|(i, _)| i).min_by_key(|i: &u32| i.abs_diff(b.line));
                let last = text.lines().count().saturating_sub(1) as u32;
                b.line = closest.unwrap_or(b.line).min(last);
            }
            b.look_at(text, tree);
        }
        let _ = self.change_debug(|d| d.breakpoints = debug);
    }

    /// After a build the lines with code are known, so nothing has to be
    /// guessed any more.
    pub fn place_breakpoints_exactly(&self) {
        let mut debug = self.debug_settings().breakpoints;
        for b in &mut debug {
            if b.library_type.is_some() || b.kind != BreakpointKind::Line {
                continue;
            }
            let path = PathBuf::from(&b.path);
            let (Some(text), Some(exact)) = (self.noted_text(&path), self.code_lines(&path)) else {
                continue;
            };
            if exact.contains(&b.line) {
                continue;
            }
            let tree = syntax::parse(&text);
            if let Some(place) = places::place(&text, &tree, b.line, Some(&exact)) {
                b.line = place.line;
                b.look_at(&text, &tree);
            }
        }
        let _ = self.change_debug(|d| d.breakpoints = debug);
    }

    /// A file or folder has a new name. Without one it was deleted.
    pub fn moved(&self, from: &Path, to: Option<&Path>) {
        self.noted.lock().retain(|p, _| !p.starts_with(from));
        self.track_move(from, to);
        let _ = self.change_debug(|d| {
            d.breakpoints.retain_mut(|b| {
                let path = PathBuf::from(&b.path);
                let Ok(rest) = path.strip_prefix(from) else {
                    return true;
                };
                let Some(to) = to else { return false };
                let path = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
                b.path = path.to_string_lossy().into_owned();
                true
            });
        });
    }
}

pub fn read_text(path: &Path) -> Option<String> {
    decode(std::fs::read(path).ok()?).map(|(text, _)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_for_the_jvm() {
        let text = "package shop;\nclass Order {\n  int total;\n  static class Item {\n    long id;\n    void pay() {\n      id++;\n    }\n  }\n}\nclass Second {}\n";
        let version = Version::new(text.into());
        let types = vec!["shop.Order".to_owned(), "shop.Second".to_owned()];
        assert_eq!(version.types(), types);
        let place = |kind, line| version.place(kind, LineScope::All, line).unwrap();
        assert_eq!(
            place(BreakpointKind::Field, 4),
            Place::Field {
                class: "shop.Order$Item".into(),
                name: "id".into()
            }
        );
        assert_eq!(
            place(BreakpointKind::Method, 5),
            Place::Method {
                types: types.clone(),
                name: "pay".into(),
                from: 6,
                to: 8
            }
        );
        assert_eq!(
            place(BreakpointKind::Line, 6),
            Place::Line {
                types,
                line: 7,
                scope: LineScope::All
            }
        );
        assert_eq!(Version::new("class A { class B {} }".into()).types(), ["A"]);
    }
}
