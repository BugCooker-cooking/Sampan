//! What names stand for, in a form that can be compared, and where in the
//! project they are used.

use crate::files::decode;
use crate::index::source_path;
use crate::nav::{Document, overrides};
use crate::project::{Snapshot, View};
use rayon::prelude::*;
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::types::{Found, Graph, Origin, TypeEntry, same_erasure};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use tree_sitter::Node;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Thing {
    /// Declared in the project. The offset is that of its name. What Lombok
    /// makes has no name of its own, and belongs to what it is made from.
    Own(Arc<Path>, u32),
    /// A type of a library, or a member with its signature.
    Library(String, Option<String>),
    Package(String),
}

impl Thing {
    /// `path` is the file in which the symbol was found. The constructors of a
    /// class count as the class, because they share its name.
    pub fn of(symbol: &Symbol, path: &Arc<Path>) -> Self {
        match symbol {
            Symbol::Type(entry) => Self::of_type(entry),
            Symbol::Member(found) if found.member().kind == MemberKind::Constructor => {
                Self::of_type(&found.owner)
            }
            Symbol::Member(found) => Self::of_member(found),
            Symbol::Local { span, .. } | Symbol::TypeParam { span, .. } => {
                Thing::Own(path.clone(), span.offset)
            }
            Symbol::Package(name) => Thing::Package(name.clone()),
        }
    }

    pub fn of_type(entry: &TypeEntry) -> Self {
        match &entry.origin {
            Origin::Source { path, .. } => Thing::Own(path.clone(), entry.decl.span.offset),
            Origin::Library { .. } => Thing::Library(entry.decl.name.clone(), None),
        }
    }

    pub fn of_member(found: &Found) -> Self {
        let m = found.member();
        match &found.owner.origin {
            Origin::Source { path, .. } => Thing::Own(path.clone(), m.span.offset),
            Origin::Library { .. } => {
                let params: Vec<_> = m
                    .params
                    .iter()
                    .map(|p| format!("{}{}", p.ty.name, "[]".repeat(p.ty.dims.into())))
                    .collect();
                let signature = match m.kind.is_callable() {
                    true => format!("{}({})", m.name, params.join(",")),
                    false => m.name.clone(),
                };
                Thing::Library(found.owner.decl.name.clone(), Some(signature))
            }
        }
    }
}

/// Methods that override each other, so that they can only have one name.
#[derive(Debug, Default)]
pub struct Family {
    pub members: HashSet<Thing>,
    /// Methods of libraries among them, such as `java.lang.Runnable.run`.
    pub library: BTreeSet<String>,
}

/// Finds the methods that override a method or are overridden by it. Two that
/// only have a method of a library in common do not belong together.
pub fn family(snapshot: &Snapshot, found: &Found) -> Family {
    method_family(snapshot, found, Match::Possible)
}

/// Refactoring must still consider every possible link before it writes.
/// Read-only navigation should only report confirmed relationships.
#[derive(Clone, Copy)]
enum Match {
    Possible,
    Confirmed,
}

pub(crate) fn linked_methods(snapshot: &Snapshot, found: &Found) -> HashSet<Thing> {
    method_family(snapshot, found, Match::Confirmed).members
}

fn method_family(snapshot: &Snapshot, found: &Found, matching: Match) -> Family {
    let m = found.member();
    let mut family = Family {
        members: HashSet::from([Thing::of_member(found)]),
        library: BTreeSet::new(),
    };
    if m.kind != MemberKind::Method || m.flags.intersects(Flags::PRIVATE | Flags::STATIC) {
        return family;
    }
    let groups: Vec<Vec<Named>> = {
        let all: Vec<_> = snapshot.index.types().collect();
        all.into_par_iter()
            .flat_map_iter(|t| same_methods(snapshot, t, &m.name, m.params.len(), matching))
            .collect()
    };
    let mut left: Vec<_> = groups.iter().collect();
    loop {
        let before = left.len();
        left.retain(|group| {
            let is_related = group.iter().any(|(thing, _)| family.members.contains(thing));
            if is_related {
                for (thing, library) in group.iter() {
                    match library {
                        Some(name) => drop(family.library.insert(name.clone())),
                        None => drop(family.members.insert(thing.clone())),
                    }
                }
            }
            !is_related
        });
        if left.len() == before {
            return family;
        }
    }
}

/// A method, and its full name if it is one of a library.
type Named = (Thing, Option<String>);

/// A call through a supertype may reach this implementation. Calling a
/// sibling implementation directly cannot, even though renaming them
/// would require changing the same interface.
pub(crate) fn overridden(snapshot: &Snapshot, owner: &TypeEntry, member: &Member) -> Vec<Thing> {
    if member.kind != MemberKind::Method
        || member.flags.intersects(Flags::PRIVATE | Flags::STATIC)
        || (owner.decl.superclass.is_none() && owner.decl.interfaces.is_empty())
    {
        return Vec::new();
    }
    let Origin::Source { path, .. } = &owner.origin else {
        return Vec::new();
    };
    let own = Thing::Own(path.clone(), member.span.offset);
    same_methods(
        snapshot,
        owner,
        &member.name,
        member.params.len(),
        Match::Possible,
    )
    .into_iter()
    .filter(|group| group.iter().any(|(thing, _)| *thing == own))
    .flatten()
    .filter(|(thing, library)| library.is_none() && *thing != own)
    .map(|(thing, _)| thing)
    .collect()
}

/// The methods with a name that a type has or inherits, those with the same
/// signature together. Only groups with several methods are of interest.
fn same_methods(
    snapshot: &Snapshot,
    t: &TypeEntry,
    name: &str,
    arity: usize,
    matching: Match,
) -> Vec<Vec<Named>> {
    if t.decl.superclass.is_none()
        && t.decl.interfaces.is_empty()
        && !t.decl.members.iter().any(|m| m.name == name)
    {
        return Vec::new();
    }
    let view = View::new(snapshot, source_path(t).unwrap_or(Path::new("")));
    let graph = Graph { types: &view };
    let mut groups: Vec<(Vec<TypeRef>, Vec<Named>)> = Vec::new();
    graph.walk(&own_type(t), |ty, entry| {
        for (index, m) in entry.decl.members.iter().enumerate() {
            let is_one = m.kind == MemberKind::Method && m.name == name && m.params.len() == arity;
            if !is_one || m.flags.intersects(Flags::PRIVATE | Flags::STATIC) {
                continue;
            }
            let found = Found {
                owner: entry.clone(),
                index,
                generics: graph.generics(entry, ty),
            };
            let params: Vec<_> = match matching {
                Match::Possible => m
                    .params
                    .iter()
                    .map(|p| graph.member_type(&found, &p.ty))
                    .collect(),
                Match::Confirmed => {
                    if !overrides::inherited(entry, m, t) {
                        continue;
                    }
                    let Some(params) = overrides::parameters(graph, &found) else {
                        continue;
                    };
                    params
                }
            };
            let library = entry
                .unit()
                .is_none()
                .then(|| format!("{}.{name}", entry.decl.name));
            let member = (Thing::of_member(&found), library);
            let same = |known: &&mut (Vec<TypeRef>, _)| match matching {
                Match::Possible => known.0.iter().zip(&params).all(|(a, b)| same_erasure(a, b)),
                Match::Confirmed => overrides::same(&known.0, &params),
            };
            match groups.iter_mut().find(same) {
                Some((_, group)) => group.push(member),
                None => groups.push((params, vec![member])),
            }
        }
        None::<()>
    });
    groups
        .into_iter()
        .map(|(_, g)| g)
        .filter(|g| g.len() > 1)
        .collect()
}

/// A type as it is inside of its own declaration: `Page<T>`.
pub fn own_type(t: &TypeEntry) -> TypeRef {
    TypeRef {
        name: t.decl.name.clone(),
        args: t
            .decl
            .type_params
            .iter()
            .map(|p| TypeRef::new(format!("#{}", p.name)))
            .collect(),
        dims: 0,
        ..Default::default()
    }
}

/// What to look for.
pub struct Wanted {
    pub things: HashSet<Thing>,
    /// The names it can appear under. A field is also used through the
    /// accessors Lombok makes for it.
    pub names: BTreeSet<String>,
    /// Only the calls of this constructor, which has no name of its own.
    pub constructor: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub range: Range<usize>,
    pub thing: Thing,
    pub in_comment: bool,
}

/// What was found in one file.
pub struct InFile {
    pub path: Arc<Path>,
    pub text: Arc<str>,
    pub hits: Vec<Hit>,
    /// Members with such a name of something whose type is not known.
    pub unsure: Vec<Range<usize>>,
}

impl Wanted {
    pub fn new(things: HashSet<Thing>, names: impl IntoIterator<Item = String>) -> Self {
        Wanted {
            things,
            names: names.into_iter().collect(),
            constructor: None,
        }
    }

    /// Looks through all Java files of the project.
    pub fn find(&self, snapshot: &Snapshot) -> Vec<InFile> {
        self.find_files(snapshot, None, Match::Possible)
    }

    /// Only read-only navigation passes an editor buffer. Refactoring must
    /// keep using the exact bytes that will be checked and written to disk.
    pub(crate) fn find_with_editor(
        &self,
        snapshot: &Snapshot,
        editor: Option<(&Path, &Document)>,
    ) -> Vec<InFile> {
        self.find_files(snapshot, editor, Match::Confirmed)
    }

    fn find_files(
        &self,
        snapshot: &Snapshot,
        editor: Option<(&Path, &Document)>,
        matching: Match,
    ) -> Vec<InFile> {
        let mut files: Vec<_> = snapshot.index.java_files().map(|(p, _)| p.clone()).collect();
        files.sort();
        files
            .into_par_iter()
            .filter_map(|path| {
                if let Some((_, document)) = editor.filter(|(current, _)| *current == path.as_ref()) {
                    Some(self.look_at(document, path, matching))
                } else {
                    self.read(snapshot, path, matching)
                }
            })
            .filter(|f| !f.hits.is_empty() || !f.unsure.is_empty())
            .collect()
    }

    pub fn find_in(&self, snapshot: &Snapshot, path: Arc<Path>) -> Option<InFile> {
        self.read(snapshot, path, Match::Possible)
    }

    fn read(&self, snapshot: &Snapshot, path: Arc<Path>, matching: Match) -> Option<InFile> {
        let text = decode(std::fs::read(&path).ok()?)?.0;
        if !self.names.iter().any(|n| text.contains(n.as_str())) {
            return None;
        }
        Some(self.look_at(&Document::new(snapshot, &path, text, false), path, matching))
    }

    fn look_at(&self, document: &Document, path: Arc<Path>, matching: Match) -> InFile {
        let analysis = document.analysis();
        let (mut hits, mut unsure) = (Vec::new(), Vec::new());
        for name in &self.names {
            each_identifier(document.tree.root_node(), &document.text, name, &mut |node| {
                let symbol = match matching {
                    Match::Possible => analysis.symbol(node),
                    Match::Confirmed => {
                        crate::nav::identifier_symbols(document.view.snapshot, &analysis, node)
                            .find(|s| self.is(s, &path))
                    }
                };
                match symbol {
                    Some(symbol) if self.is(&symbol, &path) => hits.push(Hit {
                        range: node.byte_range(),
                        thing: Thing::of(&symbol, &path),
                        in_comment: false,
                    }),
                    Some(Symbol::Package(_)) | None
                        if matches!(matching, Match::Possible) && is_member_name(node) =>
                    {
                        unsure.push(node.byte_range())
                    }
                    _ => {}
                }
            });
        }
        if document.text.contains("/**") {
            for found in analysis.doc_references() {
                let is_named = self.names.contains(&document.text[found.range.clone()]);
                if is_named && self.is(&found.symbol, &path) {
                    hits.push(Hit {
                        range: found.range,
                        thing: Thing::of(&found.symbol, &path),
                        in_comment: true,
                    });
                }
            }
        }
        hits.sort_by_key(|h| h.range.start);
        unsure.sort_by_key(|r| r.start);
        InFile {
            path,
            text: document.text.as_str().into(),
            hits,
            unsure,
        }
    }

    fn is(&self, symbol: &Symbol, path: &Arc<Path>) -> bool {
        match (symbol, self.constructor) {
            (Symbol::Member(f), Some(span)) if f.member().kind == MemberKind::Constructor => {
                f.member().span == span && self.things.contains(&Thing::of(symbol, path))
            }
            (_, Some(_)) => false,
            _ => self.things.contains(&Thing::of(symbol, path)),
        }
    }
}

/// Whether a node names a member of something, as in `order.total`.
fn is_member_name(node: Node) -> bool {
    let Some(parent) = node.parent() else { return false };
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    match parent.kind() {
        "field_access" => is("field"),
        "method_invocation" => is("name"),
        "element_value_pair" => is("key"),
        "method_reference" => node.prev_sibling().is_some(),
        _ => false,
    }
}

pub fn each_identifier<'t>(root: Node<'t>, text: &str, name: &str, visit: &mut dyn FnMut(Node<'t>)) {
    for (at, _) in text.match_indices(name) {
        let is_name = |n: &Node| {
            matches!(n.kind(), "identifier" | "type_identifier") && n.byte_range() == (at..at + name.len())
        };
        if let Some(node) = root
            .descendant_for_byte_range(at, at + name.len())
            .filter(is_name)
        {
            visit(node);
        }
    }
}

/// The names of a field and of everything Lombok makes from it.
pub fn names_of_field(found: &Found) -> BTreeSet<String> {
    let m = found.member();
    let mut names = BTreeSet::from([m.name.clone()]);
    if found.owner.unit().is_some() {
        let twins = found.owner.decl.members.iter().filter(|o| o.span == m.span);
        names.extend(twins.map(|o| o.name.clone()));
    }
    names
}

/// The symbol at a byte offset, in the code or in a comment, and its place.
pub fn symbol_at(analysis: &Analysis, offset: usize) -> Option<(Span, Symbol)> {
    match analysis.identifier_at(offset) {
        Some(node) => Some((
            sampan_java::syntax::span_of(node, analysis.text),
            analysis.symbol(node)?,
        )),
        None => analysis.doc_reference_at(offset),
    }
}
