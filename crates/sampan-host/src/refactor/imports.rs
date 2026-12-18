//! Adds imports, and brings those that are there into order.

use super::changes::Edit;
use super::code::{CodeChange, Selection, TextEdit};
use crate::complete::ImportEdit;
use crate::error::{ErrorCode, HostError, Result};
use crate::nav::Document;
use crate::project::Project;
use sampan_java::decl::*;
use sampan_java::syntax::{children, text_of};
use sampan_java::types::{Graph, Types};
use std::collections::BTreeSet;
use std::ops::Range;
use tree_sitter::Node;

/// Decides how a type can be named in a file, and where its import goes.
pub struct Importer {
    package: String,
    /// The imports that are there, and their lines.
    imports: Vec<(Import, u32)>,
    package_line: Option<u32>,
    own_types: Vec<String>,
    added: Vec<String>,
}

impl Importer {
    pub fn new(document: &Document) -> Self {
        let root = document.tree.root_node();
        let lines = children(root)
            .filter(|n| n.kind() == "import_declaration")
            .map(|n| n.start_position().row as u32);
        Importer {
            package: document.unit.package.clone(),
            imports: document.unit.imports.iter().cloned().zip(lines).collect(),
            package_line: children(root)
                .find(|n| n.kind() == "package_declaration")
                .map(|n| n.end_position().row as u32),
            own_types: document.unit.types.iter().map(|t| t.name.clone()).collect(),
            added: Vec::new(),
        }
    }

    pub fn uses(&self, package: &str) -> bool {
        self.imports.iter().any(|(i, _)| {
            i.path
                .strip_prefix(package)
                .is_some_and(|r| r.is_empty() || r.starts_with('.'))
        })
    }

    /// The name of a class here, and the import it needs for that.
    pub fn plan(&self, canonical: &str) -> (Option<ImportEdit>, String) {
        let (package, simple) = canonical.rsplit_once('.').unwrap_or(("", canonical));
        let short = simple.to_owned();
        let known = package.is_empty()
            || package == "java.lang"
            || package == self.package
            || self.own_types.iter().any(|t| t == canonical)
            || self.added.iter().any(|t| t == canonical);
        let imported = |(i, _): &(Import, u32)| {
            !i.is_static
                && if i.wildcard {
                    i.path == package
                } else {
                    i.path == canonical
                }
        };
        if known || self.imports.iter().any(imported) {
            return (None, short);
        }
        // Another type with this name is in use already.
        let has_name = |path: &str| path.rsplit('.').next() == Some(simple);
        let taken = self
            .imports
            .iter()
            .any(|(i, _)| !i.wildcard && !i.is_static && has_name(&i.path))
            || self.own_types.iter().chain(&self.added).any(|t| has_name(t));
        if taken {
            return (None, canonical.to_owned());
        }
        (Some(self.edit(&[canonical.to_owned()])), short)
    }

    /// Like [`Self::plan`], and remembers the import.
    pub fn take(&mut self, canonical: &str) -> String {
        let (import, name) = self.plan(canonical);
        if import.is_some() {
            self.added.push(canonical.to_owned());
        }
        name
    }

    /// Where imports go that belong next to each other.
    fn edit(&self, names: &[String]) -> ImportEdit {
        let first = &names[0];
        let mut text: String = names.iter().map(|n| format!("import {n};\n")).collect();
        let plain = self.imports.iter().filter(|(i, _)| !i.is_static);
        // Next to the one that has most in common with it, and otherwise where
        // the alphabet wants it.
        let shared = |path: &str| {
            path.split('.')
                .zip(first.split('.'))
                .take_while(|(a, b)| a == b)
                .count()
        };
        let near = plain.clone().map(|(i, _)| shared(&i.path)).max().unwrap_or(0);
        let before = plain
            .clone()
            .filter(|(i, _)| i.path.as_str() < first.as_str() && (near == 0 || shared(&i.path) == near))
            .map(|(_, l)| *l)
            .max();
        let after = plain
            .clone()
            .filter(|(i, _)| near == 0 || shared(&i.path) == near)
            .map(|(_, l)| *l)
            .min();
        let line = match (before, after, self.package_line) {
            (Some(line), ..) => line + 1,
            (None, Some(first), _) => first,
            (None, None, Some(package)) => {
                text.insert(0, '\n');
                package + 1
            }
            (None, None, None) => {
                text.push('\n');
                0
            }
        };
        ImportEdit { line, text }
    }

    /// The edits for all imports that were taken.
    pub fn edits(&self, text: &str) -> Vec<Edit> {
        let mut names = self.added.clone();
        names.sort();
        let is_first = self.imports.iter().all(|(i, _)| i.is_static);
        // They are the only ones, and so they stay together.
        let groups: Vec<_> = match is_first && !names.is_empty() {
            true => vec![names],
            false => names.into_iter().map(|n| vec![n]).collect(),
        };
        groups
            .iter()
            .map(|names| {
                let ImportEdit { line, text: new } = self.edit(names);
                let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1));
                match starts.clone().nth(line as usize) {
                    Some(at) => Edit::new(at..at, new),
                    None => Edit::new(text.len()..text.len(), format!("\n{new}")),
                }
            })
            .collect()
    }
}

/// The line that imports a static member, behind the others of its kind.
pub fn static_import(document: &Document, path: &str) -> Edit {
    let root = document.tree.root_node();
    let nodes = children(root).filter(|n| n.kind() == "import_declaration");
    let all: Vec<_> = nodes.zip(&document.unit.imports).collect();
    let last_static = all.iter().rfind(|(_, i)| i.is_static);
    let line = format!("import static {path};");
    if let Some((node, _)) = last_static.or(all.last()) {
        let gap = if last_static.is_some() { "\n" } else { "\n\n" };
        return Edit::new(node.end_byte()..node.end_byte(), format!("{gap}{line}"));
    }
    match children(root).find(|n| n.kind() == "package_declaration") {
        Some(p) => Edit::new(p.end_byte()..p.end_byte(), format!("\n\n{line}")),
        None => Edit::new(0..0, format!("{line}\n\n")),
    }
}

/// The names in the code that can come from an import, with those in comments
/// that are links.
fn used_names(document: &Document) -> BTreeSet<String> {
    let text = &document.text;
    let mut out = BTreeSet::new();
    let mut stack = vec![document.tree.root_node()];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "import_declaration" | "package_declaration" => continue,
            "identifier" | "type_identifier" => {
                // `java.util.List` needs no import, and neither does `order.List`.
                let is_behind_dot = node.prev_sibling().is_some_and(|p| p.kind() == ".");
                if !is_behind_dot {
                    out.insert(text_of(node, text).to_owned());
                }
            }
            "block_comment" => {
                let comment = text_of(node, text);
                if comment.starts_with("/**") {
                    let words = comment.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$');
                    let is_class = |w: &&str| w.starts_with(char::is_uppercase);
                    // Only links, but a word too many does no harm.
                    if comment.contains("{@")
                        || comment.contains("@see")
                        || comment.contains("@throws")
                        || comment.contains("@exception")
                    {
                        out.extend(words.filter(is_class).map(str::to_owned));
                    }
                }
            }
            _ => {}
        }
        stack.extend(children(node));
    }
    out
}

/// The imports nobody needs.
pub fn unused(document: &Document) -> Vec<bool> {
    let used = used_names(document);
    let graph = Graph {
        types: &document.view,
    };
    let mut seen: BTreeSet<(&str, bool, bool)> = BTreeSet::new();
    let imports = &document.unit.imports;
    let unused = imports.iter().map(|import| {
        let Import {
            path,
            is_static,
            wildcard,
        } = import;
        if !seen.insert((path, *is_static, *wildcard)) {
            return true;
        }
        if !wildcard {
            let (owner, name) = path.rsplit_once('.').unwrap_or(("", path));
            // The classes of the own package are there without it.
            let is_own = !is_static && owner == document.unit.package && !owner.is_empty();
            return is_own || !used.contains(name);
        }
        let ty = TypeRef::new(path.as_str());
        if *is_static {
            let Some(_) = document.view.find(path) else {
                return false;
            };
            let members = graph.members(&ty);
            let nested = used
                .iter()
                .any(|n| document.view.find(&format!("{path}.{n}")).is_some());
            return !nested && !members.iter().any(|m| used.contains(&m.member().name));
        }
        // Nothing can be said about a package that is not on the class path.
        let is_known = document.view.snapshot.index.has_package(path)
            || document.view.snapshot.classes.library.archives.iter().any(|a| {
                a.type_names()
                    .any(|t| t.rsplit_once('.').is_some_and(|(p, _)| p == path))
            });
        is_known
            && !used
                .iter()
                .any(|n| document.view.find(&format!("{path}.{n}")).is_some())
    });
    unused.collect()
}

/// `javax` and `java` come last before the static ones, as in IDEA.
fn group(import: &Import) -> u8 {
    match import.path.split('.').next() {
        _ if import.is_static => 3,
        Some("javax") => 1,
        Some("java") => 2,
        _ => 0,
    }
}

/// What has to change so that only imports that are needed are left, in order.
pub fn organized(document: &Document) -> Option<(Range<usize>, String)> {
    let text = &document.text;
    let nodes: Vec<Node> = children(document.tree.root_node())
        .filter(|n| n.kind() == "import_declaration")
        .collect();
    let (first, last) = (nodes.first()?, nodes.last()?);
    let range = first.start_byte()..last.end_byte();
    let unused = unused(document);
    let is_comment = |n: Node| matches!(n.kind(), "line_comment" | "block_comment");
    let between = |n: &Node| range.contains(&n.start_byte());
    let has_comments = children(document.tree.root_node())
        .filter(between)
        .any(is_comment);
    let mut kept: Vec<(&Import, &str)> = document
        .unit
        .imports
        .iter()
        .zip(&nodes)
        .zip(&unused)
        .filter(|(_, unused)| !**unused)
        .map(|((import, node), _)| (import, text_of(*node, text)))
        .collect();
    let new = if has_comments {
        // Nobody knows what they belong to, so nothing moves.
        let mut out = text[range.clone()].to_owned();
        for (node, _) in nodes.iter().zip(&unused).rev().filter(|(_, unused)| **unused) {
            let start = node.start_byte() - range.start;
            let mut end = node.end_byte() - range.start;
            end += usize::from(out[end..].starts_with('\n'));
            out.replace_range(start..end, "");
        }
        out
    } else {
        kept.sort_by_key(|(i, _)| (group(i), i.path.clone(), i.wildcard));
        let mut out = String::new();
        let mut before = None;
        for (import, line) in kept {
            let group = group(import);
            let apart = before.is_some_and(|b: u8| b != group && (b, group) != (1, 2));
            if before.is_some() {
                out += if apart { "\n\n" } else { "\n" };
            }
            out += line;
            before = Some(group);
        }
        out
    };
    let mut range = range;
    if new.is_empty() {
        // Not an empty line more than before.
        let rest = &text[range.end..];
        range.end += rest.len() - rest.trim_start().len();
    }
    (new != text[range.clone()]).then_some((range, new))
}

impl Project {
    pub fn organize_imports(&self, at: &Selection) -> Result<CodeChange> {
        let snapshot = self.snapshot();
        let document = at.document(&snapshot);
        if document.tree.root_node().has_error() {
            return Err(HostError::new(ErrorCode::Syntax, "the code has mistakes"));
        }
        let units = |end: usize| at.text[..end].encode_utf16().count();
        let change = organized(&document).map(|(range, text)| TextEdit {
            from: units(range.start),
            to: units(range.end),
            text,
        });
        Ok(CodeChange {
            edits: change.into_iter().collect(),
            ..Default::default()
        })
    }
}
