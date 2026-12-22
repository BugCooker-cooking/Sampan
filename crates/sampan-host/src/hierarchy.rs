//! Who is above and below a type, and who calls a method and what it calls.

mod impact;
pub(crate) use impact::{Impact, ReviewSource};

use crate::error::{ErrorCode, HostError, Result};
use crate::files::{byte_offset, decode};
use crate::index::{nature_of, source_path};
use crate::insight::line_start;
use crate::nav::{Cursor, Document, Location, OutlineItem, item_of, item_of_type, subtypes, usage, wanted};
use crate::project::{Project, Snapshot, View};
use crate::refactor::thing::{Thing, own_type};
use crate::search::TextMatch;
use rayon::prelude::*;
use sampan_java::decl::*;
use sampan_java::infer::Symbol;
use sampan_java::syntax::{children, type_kind};
use sampan_java::types::{Graph, TypeEntry, Types};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tree_sitter::Node;
use ts_rs::TS;

/// The place of a name, as a [`Location`] has it.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Spot {
    pub path: String,
    pub library_type: Option<String>,
    pub span: Span,
}

/// A type together with those above or below it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Relative {
    pub item: OutlineItem,
    pub location: Location,
    pub children: Vec<Relative>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Family {
    pub own: Relative,
    /// What it extends and implements, each with what is above that.
    pub above: Vec<Relative>,
    /// The types of the project that extend or implement it.
    pub below: Vec<Relative>,
}

/// A method at the other end of a call.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Call {
    /// The method, or the field or the type if it happens outside of methods.
    pub item: OutlineItem,
    pub location: Location,
    /// Where it is called.
    pub sites: Vec<TextMatch>,
}

const MAX_BELOW: usize = 1000;

fn no_method() -> HostError {
    HostError::new(ErrorCode::NoMethod, "there is no method here")
}

impl Project {
    /// The text a place is in, and the place in bytes.
    fn text_at(&self, at: &Spot) -> Result<(String, usize)> {
        let text = match &at.library_type {
            Some(name) => self.library_text(Path::new(&at.path), name).text.to_string(),
            None => {
                decode(std::fs::read(&at.path)?)
                    .ok_or_else(|| HostError::invalid("this is not a text"))?
                    .0
            }
        };
        let start = line_start(&text, at.span.line as usize)
            .ok_or_else(|| HostError::invalid("the file has changed"))?;
        let line = text[start..].lines().next().unwrap_or("");
        let offset = start + byte_offset(line, at.span.column as usize);
        Ok((text, offset))
    }

    /// The types related to the one at a place.
    pub fn family_of(&self, at: &Spot) -> Result<Family> {
        let (text, offset) = self.text_at(at)?;
        let snapshot = self.snapshot();
        let is_unsaved = at.library_type.is_none();
        let document = Document::new(&snapshot, Path::new(&at.path), text, is_unsaved);
        self.related(&snapshot, &document, offset)
    }

    /// The types related to the one at the cursor, or to the one around it.
    pub fn family(&self, at: &Cursor) -> Result<Family> {
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        self.related(&snapshot, &document, byte_offset(&at.text, at.offset))
    }

    fn related(&self, snapshot: &Snapshot, document: &Document, offset: usize) -> Result<Family> {
        let analysis = document.analysis();
        let named = analysis.identifier_at(offset).and_then(|n| analysis.symbol(n));
        let entry = match named {
            Some(Symbol::Type(t)) => Some(t),
            Some(Symbol::Member(f)) if f.member().kind == MemberKind::Constructor => Some(f.owner),
            _ => {
                let mut node = document
                    .tree
                    .root_node()
                    .descendant_for_byte_range(offset, offset);
                while let Some(here) = node.filter(|n| type_kind(*n).is_none()) {
                    node = here.parent();
                }
                node.and_then(|n| document.view.find(&analysis.enclosing_type(n)))
            }
        };
        let entry = entry.ok_or_else(|| HostError::new(ErrorCode::NoClass, "there is no class here"))?;
        let mut visited = HashSet::from([entry.decl.name.clone()]);
        Ok(Family {
            above: self.ancestors(snapshot, &entry, &mut visited),
            below: self.descendants(snapshot, &entry),
            own: self.relative(&entry, Vec::new()),
        })
    }

    fn relative(&self, entry: &TypeEntry, children: Vec<Relative>) -> Relative {
        let location = self.locate_type(entry);
        Relative {
            item: OutlineItem {
                span: location.span,
                nature: nature_of(&entry.decl),
                ..item_of_type(&entry.decl, 0, location.span.line)
            },
            location,
            children,
        }
    }

    fn ancestors(
        &self,
        snapshot: &Snapshot,
        entry: &TypeEntry,
        visited: &mut HashSet<String>,
    ) -> Vec<Relative> {
        let view = View::new(snapshot, source_path(entry).unwrap_or(Path::new("")));
        let mut out = Vec::new();
        for ty in (Graph { types: &view }).supertypes(&own_type(entry)) {
            // Everything is an `Object`, so that does not need to be said.
            if ty.name == "java.lang.Object" || !visited.insert(ty.name.clone()) {
                continue;
            }
            if let Some(above) = view.find(&ty.name) {
                let children = self.ancestors(snapshot, &above, visited);
                out.push(self.relative(&above, children));
            }
        }
        out
    }

    /// All subtypes, each below the ones it directly extends.
    fn descendants(&self, snapshot: &Snapshot, entry: &TypeEntry) -> Vec<Relative> {
        let mut all = subtypes(snapshot, &entry.decl.name);
        all.sort_by(|a, b| a.decl.name.cmp(&b.decl.name));
        all.truncate(MAX_BELOW);
        let mut directly: HashMap<String, Vec<&TypeEntry>> = HashMap::new();
        for t in &all {
            let view = View::new(snapshot, source_path(t).unwrap_or(Path::new("")));
            for above in (Graph { types: &view }).supertypes(&own_type(t)) {
                directly.entry(above.name).or_default().push(t);
            }
        }
        fn below(
            project: &Project,
            name: &str,
            directly: &HashMap<String, Vec<&TypeEntry>>,
            path: &mut Vec<String>,
        ) -> Vec<Relative> {
            if path.iter().any(|p| p == name) {
                return Vec::new();
            }
            path.push(name.to_owned());
            let found = directly.get(name).into_iter().flatten();
            let out = found
                .map(|t| project.relative(t, below(project, &t.decl.name, directly, path)))
                .collect();
            path.pop();
            out
        }
        below(self, &entry.decl.name, &directly, &mut Vec::new())
    }

    /// The method or field at the cursor, or the method around it: where a
    /// hierarchy of calls begins.
    pub fn callable(&self, at: &Cursor) -> Result<Call> {
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let offset = byte_offset(&at.text, at.offset);
        let named = analysis.identifier_at(offset).and_then(|n| analysis.symbol(n));
        let found = match named {
            Some(Symbol::Member(f)) => Some(f),
            _ => {
                let mut node = document
                    .tree
                    .root_node()
                    .descendant_for_byte_range(offset, offset);
                let is_method =
                    |n: &Node| matches!(n.kind(), "method_declaration" | "constructor_declaration");
                while let Some(here) = node.filter(|n| !is_method(n)) {
                    node = here.parent();
                }
                let name = node.and_then(|n| n.child_by_field_name("name"));
                match name.and_then(|n| analysis.symbol(n)) {
                    Some(Symbol::Member(f)) => Some(f),
                    _ => None,
                }
            }
        };
        let found = found.ok_or_else(no_method)?;
        let location = self.locate_member(&found);
        Ok(Call {
            item: OutlineItem {
                span: location.span,
                ..item_of(found.member(), &found.owner.decl, 0, location.span.line)
            },
            location,
            sites: Vec::new(),
        })
    }

    /// The methods that call the one at a place, or use the field there. Calls
    /// of a method it overrides may mean it as well.
    pub fn callers(&self, at: &Spot) -> Result<Vec<Call>> {
        let (text, offset) = self.text_at(at)?;
        let snapshot = self.snapshot();
        let document = Document::new(&snapshot, Path::new(&at.path), text, at.library_type.is_none());
        let analysis = document.analysis();
        let symbol = analysis.identifier_at(offset).and_then(|n| analysis.symbol(n));
        let Some(symbol @ (Symbol::Member(_) | Symbol::Type(_))) = symbol else {
            return Err(no_method());
        };
        let (_, wanted) = wanted(&snapshot, &symbol);
        let mut calls: Vec<Call> = wanted
            .find(&snapshot)
            .into_par_iter()
            .flat_map_iter(|file| {
                let path = file.path.to_string_lossy().into_owned();
                let tree = sampan_java::syntax::parse(&file.text);
                let unit = sampan_java::syntax::read_tree(&file.text, &tree);
                let mut found: Vec<(u32, Call)> = Vec::new();
                for hit in file.hits.iter().filter(|h| !h.in_comment) {
                    let node = tree
                        .root_node()
                        .descendant_for_byte_range(hit.range.start, hit.range.end);
                    let Some((name, is_declared)) = node.and_then(declared_around) else {
                        continue;
                    };
                    if is_declared {
                        continue;
                    }
                    let site = usage(&path, &file.text, hit.range.clone());
                    if let Some((_, known)) = found.iter_mut().find(|(o, _)| *o == name) {
                        known.sites.push(site);
                        continue;
                    }
                    let Some((item, container)) = item_at(&unit, name) else {
                        continue;
                    };
                    let location = Location {
                        path: path.clone(),
                        library_type: None,
                        span: item.span,
                        title: item.name.clone(),
                        container,
                    };
                    found.push((
                        name,
                        Call {
                            item,
                            location,
                            sites: vec![site],
                        },
                    ));
                }
                found.into_iter().map(|(_, call)| call)
            })
            .collect();
        calls.sort_by(|a, b| {
            (&a.location.container, a.item.span.line).cmp(&(&b.location.container, b.item.span.line))
        });
        Ok(calls)
    }

    /// What the method at a place calls, in the order in which it does.
    pub fn callees(&self, at: &Spot) -> Result<Vec<Call>> {
        let (text, offset) = self.text_at(at)?;
        let snapshot = self.snapshot();
        let document = Document::new(&snapshot, Path::new(&at.path), text, at.library_type.is_none());
        let analysis = document.analysis();
        let mut around = analysis.identifier_at(offset);
        while let Some(here) = around {
            if here.kind().ends_with("_declaration") || here.kind() == "enum_constant" {
                break;
            }
            around = here.parent();
        }
        let around = around.ok_or_else(no_method)?;
        let mut names = Vec::new();
        let mut stack = vec![around];
        while let Some(node) = stack.pop() {
            match node.kind() {
                "method_invocation" => names.extend(node.child_by_field_name("name")),
                "object_creation_expression" => {
                    let ty = node.child_by_field_name("type");
                    names.extend(ty.and_then(last_name));
                }
                "method_reference" => {
                    names.extend(children(node).last().filter(|n| n.kind() == "identifier"))
                }
                _ => {}
            }
            stack.extend(children(node));
        }
        names.sort_by_key(|n| n.start_byte());
        let path: std::sync::Arc<Path> = std::sync::Arc::from(Path::new(&at.path));
        let mut calls: Vec<(Thing, Call)> = Vec::new();
        for name in names {
            let Some(symbol) = analysis.symbol(name) else {
                continue;
            };
            let thing = Thing::of(&symbol, &path);
            let site = usage(&at.path, &document.text, name.byte_range());
            if let Some((_, known)) = calls.iter_mut().find(|(t, _)| *t == thing) {
                known.sites.push(site);
                continue;
            }
            let (item, location) = match &symbol {
                Symbol::Member(f) => {
                    let location = self.locate_member(f);
                    (
                        item_of(f.member(), &f.owner.decl, 0, location.span.line),
                        location,
                    )
                }
                // A constructor that nobody has written.
                Symbol::Type(t) => {
                    let location = self.locate_type(t);
                    (item_of_type(&t.decl, 0, location.span.line), location)
                }
                _ => continue,
            };
            let call = Call {
                item: OutlineItem {
                    span: location.span,
                    ..item
                },
                location,
                sites: vec![site],
            };
            calls.push((thing, call));
        }
        Ok(calls.into_iter().map(|(_, c)| c).collect())
    }
}

/// `Entry` of `Map.Entry<K, V>`.
fn last_name(ty: Node) -> Option<Node> {
    match ty.kind() {
        "type_identifier" => Some(ty),
        "generic_type" => children(ty).next().and_then(last_name),
        "scoped_type_identifier" => children(ty).filter(|c| c.kind() == "type_identifier").last(),
        _ => None,
    }
}

/// Where the name of the method, field or type around a node begins, and
/// whether the node is that name itself.
fn declared_around(node: Node) -> Option<(u32, bool)> {
    let mut at = node.parent();
    let mut from = node;
    while let Some(here) = at {
        let name = match here.kind() {
            "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => {
                // Those of anonymous classes are not in the outline.
                let is_local = here
                    .parent()
                    .and_then(|b| b.parent())
                    .is_some_and(|p| p.kind() == "object_creation_expression");
                here.child_by_field_name("name").filter(|_| !is_local)
            }
            "enum_constant" => here.child_by_field_name("name"),
            "variable_declarator" => here.child_by_field_name("name").filter(|_| {
                here.parent()
                    .is_some_and(|p| matches!(p.kind(), "field_declaration" | "constant_declaration"))
            }),
            // Its type and its annotations belong to the field as well.
            "field_declaration" | "constant_declaration" => {
                let declarator = here.child_by_field_name("declarator");
                declarator
                    .filter(|d| *d != from)
                    .and_then(|d| d.child_by_field_name("name"))
            }
            _ if type_kind(here).is_some() => here.child_by_field_name("name"),
            _ => None,
        };
        if let Some(name) = name {
            return Some((name.start_byte() as u32, name == node));
        }
        from = here;
        at = here.parent();
    }
    None
}

/// The declaration whose name is at a byte, and the type it is in.
fn item_at(unit: &SourceUnit, offset: u32) -> Option<(OutlineItem, String)> {
    for t in &unit.types {
        if t.span.offset == offset {
            let container = t.name.rsplit_once('.').map_or("", |(p, _)| p).to_owned();
            return Some((item_of_type(t, 0, t.span.line), container));
        }
        let is_it = |m: &&Member| m.span.offset == offset && !m.flags.contains(Flags::GENERATED);
        if let Some(m) = t.members.iter().find(is_it) {
            return Some((item_of(m, t, 0, m.span.line), t.name.clone()));
        }
    }
    None
}
