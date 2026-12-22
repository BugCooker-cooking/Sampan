//! Gives something another name wherever it is used.
//!
//! The places are found first, and stay the same whatever the new name is. For
//! each name that is tried, the files are changed in memory and looked at once
//! more: every name in them has to stand for the same thing as before. This
//! finds all the ways in which a new name can collide with others.

use super::changes::{Changes, Done, Edit, edited, in_order, shifted};
use super::thing::{Hit, Thing, Wanted, each_identifier, family, names_of_field, own_type, symbol_at};
use crate::error::{ErrorCode, HostError, Result};
use crate::files::{byte_offset, decode};
use crate::index::source_path;
use crate::nav::{Cursor, Document, usage};
use crate::project::{Project, Snapshot, View};
use crate::search::TextMatch;
use rayon::prelude::*;
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::types::{Found, Graph, Origin, TypeEntry, same_erasure};
use sampan_java::{lombok, names, syntax};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tree_sitter::Node;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NameKind {
    Type,
    Method,
    Field,
    Variable,
    TypeParameter,
}

/// What can be renamed along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ExtraKind {
    /// The methods and parameters that belong to a field.
    Accessors,
    /// `OrderTest` of `Order`.
    Tests,
    /// Variables that are called like their class.
    Variables,
    /// The same word in comments and strings.
    Text,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Extra {
    pub kind: ExtraKind,
    pub count: usize,
    /// Whether most people want it.
    pub on: bool,
}

/// The answer to the wish to rename something.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RenameStart {
    pub id: u32,
    pub name: String,
    pub kind: NameKind,
    /// Where the name is that was asked about.
    pub span: Span,
    /// `Order.total()`
    pub title: String,
    pub suggestions: Vec<String>,
    pub extras: Vec<Extra>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConflictKind {
    /// Something has this name already.
    Exists,
    /// The code would mean something else here.
    Changes,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Conflict {
    pub kind: ConflictKind,
    /// What is in the way.
    pub what: String,
    pub place: Option<TextMatch>,
}

/// What would happen with a certain name.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RenamePlan {
    /// Whether this can be a name at all.
    pub valid: bool,
    pub matches: Vec<TextMatch>,
    pub files: usize,
    pub conflicts: Vec<Conflict>,
    /// Places with this name of which nobody knows whether they are meant.
    pub unsure: Vec<TextMatch>,
    /// Old and new names of files.
    pub moves: Vec<(String, String)>,
}

/// How the old name becomes the new one.
#[derive(Debug, Clone)]
enum Naming {
    Plain,
    /// The name of a class is also in that of its builder, and the aliases of
    /// MyBatis begin with a small letter.
    Type {
        name: String,
    },
    /// With the accessors Lombok makes.
    Field {
        owner: Arc<TypeDecl>,
        offset: u32,
    },
    /// `getName`, `OrderTest`.
    Around {
        before: String,
        after: String,
    },
    /// `order` of an `Order`.
    Small,
}

impl Naming {
    /// The old names and what becomes of them.
    fn names(&self, olds: &BTreeSet<String>, new: &str) -> HashMap<String, String> {
        let pairs = |to: &dyn Fn(&str) -> String| olds.iter().map(|old| (old.clone(), to(old))).collect();
        match self {
            Naming::Plain => pairs(&|_| new.to_owned()),
            Naming::Small => pairs(&|_| names::small(new)),
            Naming::Around { before, after } => {
                let middle = if before.is_empty() {
                    new.to_owned()
                } else {
                    names::capital(new)
                };
                pairs(&|_| format!("{before}{middle}{after}"))
            }
            Naming::Type { name } => pairs(&|old| match old.strip_prefix(name.as_str()) {
                Some(rest) => format!("{new}{rest}"),
                None => names::small(new),
            }),
            Naming::Field { owner, offset } => {
                let twins = |owner: &TypeDecl| -> Vec<String> {
                    let made = lombok::generated_members(owner).into_iter();
                    made.filter(|m| m.span.offset == *offset)
                        .map(|m| m.name)
                        .collect()
                };
                let mut written = TypeDecl::clone(owner);
                written.members.retain(|m| !m.flags.contains(Flags::GENERATED));
                let before = twins(&written);
                let mut old = String::new();
                for m in written.members.iter_mut().filter(|m| m.span.offset == *offset) {
                    old = std::mem::replace(&mut m.name, new.to_owned());
                }
                let mut out: HashMap<_, _> = before.into_iter().zip(twins(&written)).collect();
                out.insert(old, new.to_owned());
                out
            }
        }
    }
}

/// Things that are renamed together.
#[derive(Debug, Clone)]
struct Group {
    /// `None` for what was asked for.
    extra: Option<ExtraKind>,
    naming: Naming,
    olds: BTreeSet<String>,
    spots: Vec<Spot>,
    /// The names of files that contain the name.
    files: Vec<Arc<Path>>,
}

#[derive(Debug, Clone)]
struct Spot {
    path: Arc<Path>,
    range: Range<usize>,
    /// `None` for mere text.
    thing: Option<Thing>,
}

impl Group {
    fn new(naming: Naming, olds: BTreeSet<String>) -> Self {
        Group {
            extra: None,
            naming,
            olds,
            spots: Vec::new(),
            files: Vec::new(),
        }
    }

    fn extra(self, kind: ExtraKind) -> Self {
        Group {
            extra: Some(kind),
            ..self
        }
    }
}

enum Subject {
    Type(TypeEntry),
    Field(Found),
    Method(Found, HashSet<Thing>),
    /// A variable or a type parameter.
    Local(Arc<Path>, u32),
}

/// What was found out about a name that shall be changed.
pub struct Prepared {
    id: u32,
    name: String,
    subject: Subject,
    snapshot: Snapshot,
    groups: Vec<Group>,
    texts: BTreeMap<Arc<Path>, Arc<str>>,
    unsure: Vec<TextMatch>,
}

/// What a new name leads to.
struct Outcome {
    changes: Changes,
    conflicts: Vec<Conflict>,
}

impl Project {
    pub fn start_rename(&self, at: &Cursor) -> Result<RenameStart> {
        if self.status().loading {
            // Some of the places would be missing.
            return Err(HostError::new(
                ErrorCode::Loading,
                "the project is still being read",
            ));
        }
        let snapshot = self.snapshot();
        let path: Arc<Path> = Arc::from(Path::new(&at.path));
        if at.library_type.is_some() {
            return Err(in_library(&at.path));
        }
        self.text_to_edit(&path, &at.text)?;
        let document = Document::new(&snapshot, &path, at.text.clone(), true);
        let analysis = document.analysis();
        let (span, _) = symbol_at(&analysis, byte_offset(&at.text, at.offset)).ok_or_else(no_name)?;

        // From here on everything is about the files as they are on the disk.
        let text = self.text_to_edit(&path, &at.text)?;
        let offset = offset_of(&text, span);
        let document = Document::new(&snapshot, &path, text, false);
        let analysis = document.analysis();
        let (_, symbol) = symbol_at(&analysis, offset).ok_or_else(no_name)?;
        let finder = Finder { snapshot: &snapshot };
        let (kind, title, name, ty, mut prepared) = finder.prepare(&symbol, &path)?;
        let mut suggestions = names::for_type(&ty);
        suggestions.retain(|s| *s != name);
        let extras = prepared.extras();
        let mut renames = self.renames.lock();
        prepared.id = renames.as_ref().map_or(1, |r| r.id + 1);
        let start = RenameStart {
            id: prepared.id,
            name,
            kind,
            span,
            title,
            suggestions,
            extras,
        };
        *renames = Some(prepared);
        Ok(start)
    }

    pub fn plan_rename(&self, id: u32, name: &str, extras: &[ExtraKind]) -> Result<RenamePlan> {
        let renames = self.renames.lock();
        let prepared = find_prepared(&renames, id)?;
        let valid = syntax::is_name(name);
        let outcome = prepared.outcome(name, extras, valid && name != prepared.name);
        let mut matches = Vec::new();
        for group in prepared.chosen(extras) {
            matches.extend(group.spots.iter().map(|s| prepared.show(s)));
        }
        matches.sort_by(|a, b| (&a.path, a.span.offset).cmp(&(&b.path, b.span.offset)));
        matches.dedup_by(|a, b| a.path == b.path && a.span.offset == b.span.offset);
        let files: BTreeSet<_> = matches.iter().map(|m| &m.path).collect();
        let moves = outcome.changes.moves.iter();
        Ok(RenamePlan {
            valid,
            files: files.len(),
            conflicts: outcome.conflicts,
            unsure: prepared.unsure.clone(),
            moves: moves
                .map(|(a, b)| (a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()))
                .collect(),
            matches,
        })
    }

    /// Also does it if there are conflicts, which the user has seen.
    pub fn rename(self: &Arc<Self>, id: u32, name: &str, extras: &[ExtraKind]) -> Result<Done> {
        let changes = {
            let renames = self.renames.lock();
            let prepared = find_prepared(&renames, id)?;
            if !syntax::is_name(name) || name == prepared.name {
                return Err(HostError::invalid(format!("{name} cannot be the new name")));
            }
            prepared.outcome(name, extras, true).changes
        };
        let done = self.perform(changes)?;
        *self.renames.lock() = None;
        Ok(done)
    }
}

fn find_prepared(renames: &Option<Prepared>, id: u32) -> Result<&Prepared> {
    let gone = || HostError::new(ErrorCode::Gone, "something else is being renamed");
    renames.as_ref().filter(|r| r.id == id).ok_or_else(gone)
}

fn no_name() -> HostError {
    HostError::new(ErrorCode::NoName, "there is no name here")
}

fn in_library(name: &str) -> HostError {
    HostError::new(ErrorCode::InLibrary, name)
}

/// The byte offset of a span, whatever the line ends are.
pub(super) fn offset_of(text: &str, span: Span) -> usize {
    let start: usize = text
        .split_inclusive('\n')
        .take(span.line as usize)
        .map(str::len)
        .sum();
    let start = if text.contains('\n') || !text.contains('\r') {
        start
    } else {
        text.split_inclusive('\r')
            .take(span.line as usize)
            .map(str::len)
            .sum()
    };
    start + byte_offset(&text[start..], span.column as usize)
}

/// Code we can search for usages but cannot type-check or rewrite as Java.
pub(super) fn foreign_code(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        [
            "kt", "kts", "groovy", "gradle", "scala", "sc", "jsp", "jspx", "clj",
        ]
        .iter()
        .any(|kind| ext.eq_ignore_ascii_case(kind))
    })
}

/// Whether a non-Java file may reference a type.
pub(super) fn is_readable(path: &Path) -> bool {
    const KINDS: &[&str] = &[
        "xml",
        "properties",
        "yml",
        "yaml",
        "json",
        "factories",
        "imports",
        "conf",
        "cfg",
        "toml",
        "md",
        "txt",
        "adoc",
        "html",
        "htm",
        "ftl",
        "ftlh",
        "vm",
    ];
    let is_service = path.parent().is_some_and(|p| p.ends_with("META-INF/services"));
    let is_known = path
        .extension()
        .is_some_and(|x| KINDS.iter().any(|k| x.eq_ignore_ascii_case(k)));
    is_service || is_known || foreign_code(path) || path.file_name().is_some_and(|n| n == "lombok.config")
}

/// Where a qualified name is in a text. `after` is what may follow it.
pub(super) fn qualified(text: &str, name: &str) -> Vec<Range<usize>> {
    let is_part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let found = text.match_indices(name).map(|(at, _)| at..at + name.len());
    found
        .filter(|r| {
            let before = text[..r.start].chars().next_back();
            let after = text[r.end..].chars().next();
            before.is_none_or(|c| !is_part(c) && c != '.') && after.is_none_or(|c| !is_part(c) || c == '$')
        })
        .collect()
}

/// The name of a nested class, as it appears in configuration files.
fn with_dollars(decl: &TypeDecl, package: &str) -> String {
    crate::index::binary_name(package, &decl.name)
}

/// A file, its text, and the places in it.
type FoundIn = (Arc<Path>, Arc<str>, Vec<Range<usize>>);

struct Finder<'a> {
    snapshot: &'a Snapshot,
}

type Start = (NameKind, String, String, TypeRef, Prepared);

impl Finder<'_> {
    fn prepare(&self, symbol: &Symbol, path: &Arc<Path>) -> Result<Start> {
        match symbol {
            Symbol::Package(_) => Err(no_name()),
            Symbol::Type(entry) => self.prepare_type(entry),
            Symbol::Member(found) if found.member().kind == MemberKind::Constructor => {
                self.prepare_type(&found.owner)
            }
            Symbol::Member(found) => self.prepare_member(found),
            Symbol::Local { name, span, ty } => {
                let title = format!("{} {name}", ty.display());
                Ok(self.prepare_local(NameKind::Variable, title, name, *span, ty.clone(), path))
            }
            Symbol::TypeParam { name, span, .. } => {
                let nothing = TypeRef::unknown();
                Ok(self.prepare_local(NameKind::TypeParameter, name.clone(), name, *span, nothing, path))
            }
        }
    }

    fn prepared(&self, name: &str, subject: Subject) -> Prepared {
        Prepared {
            id: 0,
            name: name.to_owned(),
            subject,
            snapshot: self.snapshot.clone(),
            groups: Vec::new(),
            texts: BTreeMap::new(),
            unsure: Vec::new(),
        }
    }

    fn prepare_local(
        &self,
        kind: NameKind,
        title: String,
        name: &str,
        span: Span,
        ty: TypeRef,
        path: &Arc<Path>,
    ) -> Start {
        let mut out = self.prepared(name, Subject::Local(path.clone(), span.offset));
        let thing = Thing::Own(path.clone(), span.offset);
        let wanted = Wanted::new([thing].into(), [name.to_owned()]);
        let mut group = Group::new(Naming::Plain, wanted.names.clone());
        out.take(&mut group, wanted.find_in(self.snapshot, path.clone()), false);
        out.groups.push(group);
        (kind, title, name.to_owned(), ty, out)
    }

    fn prepare_type(&self, entry: &TypeEntry) -> Result<Start> {
        let Origin::Source { path, unit } = &entry.origin else {
            return Err(in_library(&entry.decl.name));
        };
        if entry.decl.flags.contains(Flags::GENERATED) {
            // The builder of Lombok belongs to the class around it.
            let outer = entry.decl.name.rsplit_once('.').map_or("", |(o, _)| o);
            let outer = unit.types.iter().find(|t| t.name == outer);
            let outer = outer.ok_or_else(no_name)?;
            return self.prepare_type(&TypeEntry {
                decl: Arc::new(outer.clone()),
                origin: entry.origin.clone(),
            });
        }
        let name = entry.decl.simple_name();
        let mut out = self.prepared(name, Subject::Type(entry.clone()));
        let mut olds = BTreeSet::from([name.to_owned()]);
        olds.extend(lombok::builder_name(&entry.decl).filter(|b| b.starts_with(name)));
        let naming = Naming::Type {
            name: name.to_owned(),
        };
        let mut group = Group::new(naming, olds.clone());
        let wanted = Wanted::new([Thing::of_type(entry)].into(), olds);
        out.take(&mut group, wanted.find(self.snapshot), false);
        self.find_type_in_texts(entry, unit, &mut group, &mut out);
        if is_outermost(entry, unit) && path.file_stem().is_some_and(|s| s == name) {
            group.files.push(path.clone());
        }
        out.groups.push(group);
        self.find_tests(entry, unit, &mut out);
        self.find_variables(entry, &mut out);
        self.find_words(name, &mut out);
        let kind = NameKind::Type;
        Ok((
            kind,
            entry.decl.name.clone(),
            name.to_owned(),
            TypeRef::unknown(),
            out,
        ))
    }

    /// Configuration files and strings use the full name of a class.
    fn find_type_in_texts(
        &self,
        entry: &TypeEntry,
        unit: &SourceUnit,
        group: &mut Group,
        out: &mut Prepared,
    ) {
        let name = entry.decl.simple_name();
        let fulls: BTreeSet<String> =
            [entry.decl.name.clone(), with_dollars(&entry.decl, &unit.package)].into();
        // Without a package this would be any word.
        let fulls: Vec<_> = fulls.into_iter().filter(|f| f.contains('.')).collect();
        let namesakes = self
            .snapshot
            .index
            .types()
            .filter(|t| t.decl.simple_name() == name)
            .count();
        let found = self.each_text(&|path, text| {
            let mut ranges: Vec<_> = fulls
                .iter()
                .flat_map(|full| qualified(text, full))
                .map(|r| r.end - name.len()..r.end)
                .collect();
            if path.extension().is_some_and(|x| x == "xml") && namesakes == 1 && text.contains("<mapper") {
                ranges.extend(aliases(text, name));
            }
            ranges
        });
        out.take_texts(group, found);
        let services = self.snapshot.index.files().filter(|p| {
            p.parent().is_some_and(|d| d.ends_with("META-INF/services"))
                && p.file_name()
                    .is_some_and(|n| fulls.iter().any(|f| n == f.as_str()))
        });
        group.files.extend(services.cloned());
    }

    /// Looks through all texts that can mention classes: the strings and
    /// comments of Java files, and everything else that is no code.
    fn each_text(&self, find: &(dyn Fn(&Path, &str) -> Vec<Range<usize>> + Sync)) -> Vec<FoundIn> {
        let mut files: Vec<_> = self.snapshot.index.files().cloned().collect();
        files.sort();
        files
            .into_par_iter()
            .filter_map(|path| {
                let is_java = path.extension().is_some_and(|x| x == "java");
                if !is_java && !is_readable(&path) {
                    return None;
                }
                let text = decode(std::fs::read(&path).ok()?)?.0;
                let mut ranges = find(&path, &text);
                if ranges.is_empty() {
                    return None;
                }
                if is_java {
                    let tree = syntax::parse(&text);
                    ranges.retain(|r| is_prose(tree.root_node(), r));
                }
                (!ranges.is_empty()).then(|| (path, text.into(), ranges))
            })
            .collect()
    }

    /// `OrderTest` belongs to `Order`.
    fn find_tests(&self, entry: &TypeEntry, unit: &SourceUnit, out: &mut Prepared) {
        if !is_outermost(entry, unit) {
            return;
        }
        let name = entry.decl.simple_name();
        for (before, after) in [("", "Test"), ("", "Tests"), ("", "IT"), ("Test", "")] {
            let test = format!("{before}{name}{after}");
            let full = if unit.package.is_empty() {
                test.clone()
            } else {
                format!("{}.{test}", unit.package)
            };
            for found in self.snapshot.index.named(&full) {
                let Some(path) = source_path(found) else { continue };
                let naming = Naming::Around {
                    before: before.to_owned(),
                    after: after.to_owned(),
                };
                let mut group = Group::new(naming, [test.clone()].into()).extra(ExtraKind::Tests);
                let wanted = Wanted::new([Thing::of_type(found)].into(), [test.clone()]);
                out.take(&mut group, wanted.find(self.snapshot), false);
                if path.file_stem().is_some_and(|s| s == test.as_str()) {
                    group.files.push(Arc::from(path));
                }
                out.groups.push(group);
            }
        }
    }

    /// Local variables, parameters and private fields that are called `order`
    /// because they are an `Order`.
    fn find_variables(&self, entry: &TypeEntry, out: &mut Prepared) {
        let small = names::small(entry.decl.simple_name());
        let files: Vec<_> = self.snapshot.index.java_files().map(|(p, _)| p.clone()).collect();
        let found: Vec<_> = files
            .into_par_iter()
            .filter_map(|path| {
                let text = decode(std::fs::read(&path).ok()?)?.0;
                if !text.contains(&small) {
                    return None;
                }
                let document = Document::new(self.snapshot, &path, text, false);
                let analysis = document.analysis();
                let mut things = HashSet::new();
                each_identifier(document.tree.root_node(), &document.text, &small, &mut |node| {
                    let Some(symbol) = analysis.symbol(node) else {
                        return;
                    };
                    let is_one = match &symbol {
                        Symbol::Local { ty, .. } => ty.name == entry.decl.name && ty.dims == 0,
                        Symbol::Member(f) => {
                            let m = f.member();
                            let is_private = m.kind == MemberKind::Field && m.flags.contains(Flags::PRIVATE);
                            let ty = analysis.graph.member_type(f, &m.ty);
                            let is_one = ty.name == entry.decl.name && ty.dims == 0;
                            is_private && is_one && names_of_field(f).len() == 1
                        }
                        _ => false,
                    };
                    if is_one {
                        things.insert(Thing::of(&symbol, &path));
                    }
                });
                let wanted = Wanted::new(things, [small.clone()]);
                wanted.find_in(self.snapshot, path)
            })
            .collect();
        let mut group = Group::new(Naming::Small, [small.clone()].into()).extra(ExtraKind::Variables);
        out.take(&mut group, found, false);
        out.groups.push(group);
    }

    /// The name as a word in comments and strings.
    fn find_words(&self, name: &str, out: &mut Prepared) {
        let found = self.each_text(&|path, text| match path.extension() {
            Some(x) if x == "java" => qualified(text, name),
            _ => Vec::new(),
        });
        let mut group = Group::new(Naming::Plain, [name.to_owned()].into()).extra(ExtraKind::Text);
        out.take_texts(&mut group, found);
        out.groups.push(group);
    }

    fn prepare_member(&self, found: &Found) -> Result<Start> {
        let m = found.member();
        let Origin::Source { unit, .. } = &found.owner.origin else {
            return Err(in_library(&format!("{}.{}", found.owner.decl.name, m.name)));
        };
        if m.flags.contains(Flags::GENERATED) || m.span == found.owner.decl.span {
            // `getName()` is made from the field `name`.
            let source = unit.types.iter().find_map(|t| {
                let index = t.members.iter().position(|o| {
                    o.span == m.span && !o.flags.contains(Flags::GENERATED) && o.span != t.span
                })?;
                Some((t, index))
            });
            let (decl, index) = source.ok_or_else(|| in_library(&format!("Lombok.{}", m.name)))?;
            return self.prepare_member(&Found {
                owner: TypeEntry {
                    decl: Arc::new(decl.clone()),
                    origin: found.owner.origin.clone(),
                },
                index,
                generics: Default::default(),
            });
        }
        let owner = &found.owner;
        let title = format!("{}.{}", owner.decl.simple_name(), m.signature());
        let is_component = owner.decl.kind == TypeKind::Record
            && owner.decl.members.iter().filter(|o| o.span == m.span).count() > 1;
        if m.kind == MemberKind::Method && !is_component {
            let is_accessor = owner.decl.kind == TypeKind::Record && m.params.is_empty();
            let component = owner.decl.members.iter().position(|o| {
                is_accessor && o.name == m.name && o.kind == MemberKind::Field && !o.is_static()
            });
            if let Some(index) = component {
                return self.prepare_member(&Found {
                    index,
                    ..found.clone()
                });
            }
            return self.prepare_method(found, title);
        }

        let mut out = self.prepared(&m.name, Subject::Field(found.clone()));
        let names = names_of_field(found);
        let mut things = HashSet::from([Thing::of_member(found)]);
        if is_component {
            let explicit = owner.decl.members.iter().enumerate().filter(|(_, o)| {
                o.kind == MemberKind::Method && o.name == m.name && o.params.is_empty() && o.span != m.span
            });
            things.extend(explicit.map(|(index, _)| {
                Thing::of_member(&Found {
                    index,
                    ..found.clone()
                })
            }));
        }
        let naming = Naming::Field {
            owner: owner.decl.clone(),
            offset: m.span.offset,
        };
        let mut group = Group::new(naming, names.clone());
        out.take(&mut group, Wanted::new(things, names).find(self.snapshot), true);
        self.find_member_in_texts(found, &mut group, &mut out);
        out.groups.push(group);
        if m.kind == MemberKind::Field && !is_component {
            self.find_accessors(found, &mut out);
        }
        self.find_properties(found, &mut out);
        self.find_words(&m.name, &mut out);
        let ty = m.ty.clone();
        Ok((NameKind::Field, title, m.name.clone(), ty, out))
    }

    fn prepare_method(&self, found: &Found, title: String) -> Result<Start> {
        let m = found.member();
        let family = family(self.snapshot, found);
        if let Some(library) = family.library.first() {
            return Err(in_library(library));
        }
        let mut out = self.prepared(&m.name, Subject::Method(found.clone(), family.members.clone()));
        let wanted = Wanted::new(family.members, [m.name.clone()]);
        let mut group = Group::new(Naming::Plain, wanted.names.clone());
        out.take(&mut group, wanted.find(self.snapshot), true);
        self.find_member_in_texts(found, &mut group, &mut out);
        out.groups.push(group);
        self.find_words(&m.name, &mut out);
        Ok((NameKind::Method, title, m.name.clone(), TypeRef::unknown(), out))
    }

    /// `com.acme.OrderMapper.find` in the XML of another mapper, and the id of
    /// the statement itself.
    fn find_member_in_texts(&self, found: &Found, group: &mut Group, out: &mut Prepared) {
        let (owner, name) = (&found.owner.decl, &found.member().name);
        let is_mapper = owner.is_interface() && found.member().kind == MemberKind::Method;
        // The statement belongs to all methods with its name.
        let is_only = owner.members.iter().filter(|m| m.name == *name).count() == 1;
        let names = [format!("{}.{name}", owner.name), format!("{}#{name}", owner.name)];
        let texts = self.each_text(&|path, text| {
            let mut ranges: Vec<_> = names
                .iter()
                .flat_map(|n| qualified(text, n))
                .map(|r| r.end - name.len()..r.end)
                .collect();
            if is_mapper && is_only && path.extension().is_some_and(|x| x == "xml") {
                ranges.extend(crate::nav::statement_ids(text, &owner.name, name));
            }
            ranges
        });
        out.take_texts(group, texts);
    }

    /// The getter and the setter of a field, and the parameters that set it.
    fn find_accessors(&self, found: &Found, out: &mut Prepared) {
        let (owner, field) = (&found.owner, found.member());
        let path = source_path(owner).expect("it is in a file");
        let property = match field.name.strip_prefix("is") {
            Some(rest) if rest.starts_with(char::is_uppercase) && field.ty.name == "boolean" => {
                rest.to_owned()
            }
            _ => names::capital(&field.name),
        };
        let same_type = |ty: &TypeRef| ty == &field.ty;
        let mut setters = Vec::new();
        for (index, m) in owner.decl.members.iter().enumerate() {
            if m.flags.contains(Flags::GENERATED) {
                continue;
            }
            let takes_it = m.params.len() == 1 && same_type(&m.params[0].ty);
            let prefix = match m.name.strip_suffix(property.as_str()) {
                Some(p @ ("get" | "is")) if m.params.is_empty() && same_type(&m.ty) => p,
                Some(p @ ("set" | "with")) if takes_it => p,
                _ => {
                    if m.kind == MemberKind::Constructor {
                        setters.push(m.span);
                    }
                    continue;
                }
            };
            if takes_it {
                setters.push(m.span);
            }
            let method = Found {
                index,
                ..found.clone()
            };
            let family = family(self.snapshot, &method);
            if !family.library.is_empty() {
                continue;
            }
            let naming = Naming::Around {
                before: prefix.to_owned(),
                after: String::new(),
            };
            let wanted = Wanted::new(family.members, [m.name.clone()]);
            let mut group = Group::new(naming, wanted.names.clone()).extra(ExtraKind::Accessors);
            out.take(&mut group, wanted.find(self.snapshot), true);
            self.find_member_in_texts(&method, &mut group, out);
            out.groups.push(group);
        }

        // `Order(String name) { this.name = name; }`
        let Some(text) = decode(std::fs::read(path).unwrap_or_default()).map(|(t, _)| t) else {
            return;
        };
        let path: Arc<Path> = Arc::from(path);
        let tree = syntax::parse(&text);
        let params = setters.iter().filter_map(|span| {
            let name = tree
                .root_node()
                .descendant_for_byte_range(span.offset as usize, span.offset as usize)?;
            let params = name.parent()?.child_by_field_name("parameters")?;
            let mut params = syntax::children(params).filter(|p| same_type(&syntax::param_type(*p, &text)));
            params.find_map(|p| syntax::param_name(p).filter(|n| syntax::text_of(*n, &text) == field.name))
        });
        let things: HashSet<_> = params
            .map(|n| Thing::Own(path.clone(), n.start_byte() as u32))
            .collect();
        if things.is_empty() {
            return;
        }
        let wanted = Wanted::new(things, [field.name.clone()]);
        let mut group = Group::new(Naming::Plain, wanted.names.clone()).extra(ExtraKind::Accessors);
        out.take(&mut group, wanted.find_in(self.snapshot, path), false);
        out.groups.push(group);
    }

    /// Properties are also named in strings, where nobody can tell for sure
    /// which class they belong to.
    fn find_properties(&self, found: &Found, out: &mut Prepared) {
        let (owner, name) = (&found.owner.decl, &found.member().name);
        let simple = owner.simple_name();
        let texts = self.each_text(&|path, text| {
            let is_java = path.extension().is_some_and(|x| x == "java");
            let is_mapper = path.extension().is_some_and(|x| x == "xml") && text.contains("<mapper");
            if !is_java && !(is_mapper && (text.contains(&owner.name) || !aliases(text, simple).is_empty())) {
                return Vec::new();
            }
            let mut ranges = qualified(text, name);
            ranges.retain(|r| is_property(text, r, is_java));
            ranges
        });
        for (path, text, ranges) in texts {
            let is_java = path.extension().is_some_and(|x| x == "java");
            let tree = is_java.then(|| syntax::parse(&text));
            for r in ranges {
                if tree.as_ref().is_none_or(|t| is_mapping(t.root_node(), &r, &text)) {
                    out.unsure.push(usage(&path.to_string_lossy(), &text, r));
                }
            }
        }
    }
}

/// Types MyBatis knows by their simple name: `resultType="Order"`.
fn aliases(text: &str, name: &str) -> Vec<Range<usize>> {
    const ATTRIBUTES: [&str; 5] = ["type", "resultType", "parameterType", "ofType", "javaType"];
    let mut out = Vec::new();
    for (at, _) in text.match_indices("=\"") {
        let attribute = text[..at]
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("");
        let value = &text[at + 2..];
        let value = value.split('"').next().unwrap_or("");
        if ATTRIBUTES.contains(&attribute) && (value == name || value == names::small(name)) {
            out.push(at + 2..at + 2 + value.len());
        }
    }
    out
}

/// `#{name}`, `property="name"` or `test="name != null"`; in Java a string
/// that begins or ends with the name.
fn is_property(text: &str, range: &Range<usize>, is_java: bool) -> bool {
    let (before, after) = (&text[..range.start], &text[range.end..]);
    if is_java {
        return (before.ends_with('"') || before.ends_with('.')) && after.starts_with(['"', '.']);
    }
    let attribute = before.rfind("=\"").map(|i| {
        let inside = !before[i + 2..].contains('"');
        let name = before[..i]
            .rsplit(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("");
        (inside, name)
    });
    let in_attribute = matches!(
        attribute,
        Some((true, "property" | "test" | "keyProperty" | "collection" | "item"))
    );
    let in_braces = before
        .rfind(['{', '}'])
        .is_some_and(|i| before[..=i].ends_with("#{") || before[..=i].ends_with("${"));
    in_attribute || in_braces
}

/// Whether a string belongs to an annotation such as `@Mapping(target = "name")`.
fn is_mapping(root: Node, range: &Range<usize>, text: &str) -> bool {
    let mut node = root.descendant_for_byte_range(range.start, range.end);
    while let Some(n) = node {
        if n.kind() == "annotation" {
            let name = n.child_by_field_name("name").map(|n| syntax::text_of(n, text));
            return name.is_some_and(|n| matches!(n, "Mapping" | "BeanMapping" | "SortDefault" | "Mappings"));
        }
        node = n.parent();
    }
    false
}

/// Whether a range is in a string or in a comment.
fn is_prose(root: Node, range: &Range<usize>) -> bool {
    root.descendant_for_byte_range(range.start, range.end)
        .is_some_and(|n| {
            matches!(
                n.kind(),
                "line_comment"
                    | "block_comment"
                    | "string_literal"
                    | "string_fragment"
                    | "multiline_string_fragment"
            )
        })
}

fn is_outermost(entry: &TypeEntry, unit: &SourceUnit) -> bool {
    let outer = entry.decl.name.rsplit_once('.').map_or("", |(o, _)| o);
    outer == unit.package
}

// ---- trying a name ---------------------------------------------------------

/// A name in the code whose meaning has to stay the same.
struct Check {
    path: Arc<Path>,
    /// Where it is in the old text.
    at: usize,
    old: String,
    /// What is there afterwards, without what is put in front of it.
    text: String,
    meant: Thing,
}

impl Prepared {
    /// Takes over what was found in files.
    fn take(
        &mut self,
        group: &mut Group,
        found: impl IntoIterator<Item = super::thing::InFile>,
        unsure: bool,
    ) {
        for file in found {
            let spot = |h: &Hit| Spot {
                path: file.path.clone(),
                range: h.range.clone(),
                thing: (!h.in_comment).then(|| h.thing.clone()),
            };
            group.spots.extend(file.hits.iter().map(spot));
            if unsure {
                let shown = file
                    .unsure
                    .iter()
                    .map(|r| usage(&file.path.to_string_lossy(), &file.text, r.clone()));
                self.unsure.extend(shown);
            }
            if !file.hits.is_empty() {
                self.texts.insert(file.path, file.text);
            }
        }
    }

    fn take_texts(&mut self, group: &mut Group, found: Vec<FoundIn>) {
        for (path, text, ranges) in found {
            let is_known = |r: &Range<usize>| {
                let all = self.groups.iter().chain([&*group]).flat_map(|g| &g.spots);
                all.into_iter()
                    .any(|s| s.path == path && s.range.start == r.start)
            };
            let new: Vec<_> = ranges.into_iter().filter(|r| !is_known(r)).collect();
            if new.is_empty() {
                continue;
            }
            group.spots.extend(new.into_iter().map(|range| Spot {
                path: path.clone(),
                range,
                thing: None,
            }));
            self.texts.entry(path).or_insert(text);
        }
    }

    fn extras(&self) -> Vec<Extra> {
        let count = |kind: ExtraKind| {
            let groups = self.groups.iter().filter(|g| g.extra == Some(kind));
            groups.map(|g| g.spots.len()).sum::<usize>()
        };
        use ExtraKind::*;
        [Accessors, Tests, Variables, Text]
            .into_iter()
            .map(|kind| Extra {
                kind,
                count: count(kind),
                on: matches!(kind, Accessors | Tests),
            })
            .filter(|e| e.count > 0)
            .collect()
    }

    fn chosen<'s>(&'s self, extras: &'s [ExtraKind]) -> impl Iterator<Item = &'s Group> {
        self.groups
            .iter()
            .filter(|g| g.extra.is_none_or(|kind| extras.contains(&kind)))
    }

    fn show(&self, spot: &Spot) -> TextMatch {
        usage(
            &spot.path.to_string_lossy(),
            &self.texts[&spot.path],
            spot.range.clone(),
        )
    }

    fn outcome(&self, new: &str, extras: &[ExtraKind], check: bool) -> Outcome {
        let mut edits: BTreeMap<Arc<Path>, Vec<Edit>> = BTreeMap::new();
        let mut moves = BTreeMap::new();
        let mut checks = Vec::new();
        let mut new_names = BTreeSet::new();
        for group in self.chosen(extras) {
            let names = group.naming.names(&group.olds, new);
            for spot in &group.spots {
                let old = &self.texts[&spot.path][spot.range.clone()];
                let text = match names.get(old) {
                    Some(text) => text.clone(),
                    None => match &group.naming {
                        Naming::Type { .. } if spot.thing.is_none() => names::small(new),
                        _ => continue,
                    },
                };
                if let Some(thing) = &spot.thing {
                    checks.push(Check {
                        path: spot.path.clone(),
                        at: spot.range.start,
                        old: old.to_owned(),
                        text: text.clone(),
                        meant: thing.clone(),
                    });
                    new_names.insert(text.clone());
                }
                let all = edits.entry(spot.path.clone()).or_default();
                all.push(Edit::new(spot.range.clone(), text));
            }
            for file in &group.files {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let renamed = group.olds.iter().find_map(|old| {
                    let start = name.strip_suffix(".java").map_or_else(
                        || name.strip_suffix(old.as_str()),
                        |s| s.strip_suffix(old.as_str()),
                    )?;
                    let end = if name.ends_with(".java") { ".java" } else { "" };
                    Some(format!("{start}{}{end}", names.get(old)?))
                });
                if let Some(renamed) = renamed {
                    moves.insert(file.to_path_buf(), file.with_file_name(renamed));
                }
            }
        }
        for list in edits.values_mut() {
            *list = in_order(std::mem::take(list));
        }
        let mut conflicts = Vec::new();
        if check {
            conflicts = self.existing(new, &moves);
            let trial = Trial {
                prepared: self,
                moves: &moves,
                new_names: &new_names,
            };
            let found = trial.run(&mut edits, checks);
            // What follows from a name that is taken need not be said as well.
            if conflicts.is_empty() {
                conflicts = found;
            }
            conflicts.truncate(50);
        }
        let files = edits.into_iter().map(|(path, list)| {
            let text = self
                .texts
                .get(&path)
                .cloned()
                .or_else(|| read(&path))
                .unwrap_or_default();
            (path.to_path_buf(), (text, list))
        });
        Outcome {
            changes: Changes {
                files: files.collect(),
                moves,
            },
            conflicts,
        }
    }

    /// Things in the way that have the new name already.
    fn existing(&self, new: &str, moves: &BTreeMap<PathBuf, PathBuf>) -> Vec<Conflict> {
        let exists = |what: String, place: Option<TextMatch>| Conflict {
            kind: ConflictKind::Exists,
            what,
            place,
        };
        let at = |entry: &TypeEntry, span: Span| {
            let path = source_path(entry)?;
            let text = read(path)?;
            let start = span.offset as usize;
            let end = start + word_length(&text, start);
            Some(usage(&path.to_string_lossy(), &text, start..end))
        };
        let mut out = Vec::new();
        match &self.subject {
            Subject::Type(entry) => {
                let outer = entry.decl.name.rsplit_once('.').map_or("", |(o, _)| o);
                let full = if outer.is_empty() {
                    new.to_owned()
                } else {
                    format!("{outer}.{new}")
                };
                let others = self.snapshot.index.named(&full).iter();
                out.extend(others.map(|t| exists(full.clone(), at(t, t.decl.span))));
            }
            Subject::Field(found) => {
                let others = found.owner.decl.members.iter().filter(|m| {
                    !m.kind.is_callable() && m.name == new && !m.flags.contains(Flags::GENERATED)
                });
                let name = found.owner.decl.simple_name();
                out.extend(others.map(|m| exists(format!("{name}.{new}"), at(&found.owner, m.span))));
            }
            Subject::Method(found, family) => out.extend(self.clashing_methods(found, family, new)),
            Subject::Local(path, offset) => {
                let text = self.texts.get(path).cloned().unwrap_or_default();
                let document = Document::new(&self.snapshot, path, text.to_string(), false);
                let places = clashing_variables(&document, *offset, &self.name, new);
                let shown = |r: Range<usize>| usage(&path.to_string_lossy(), &text, r);
                out.extend(places.into_iter().map(|r| exists(new.to_owned(), Some(shown(r)))));
            }
        }
        // Generated code uses full names, which begin with a package.
        let is_seen_by_lombok = match &self.subject {
            Subject::Type(_) => true,
            Subject::Field(found) => {
                let made = |m: &Member| m.flags.contains(Flags::GENERATED);
                found.owner.decl.members.iter().any(made)
            }
            _ => false,
        };
        if is_seen_by_lombok && self.is_package(new) {
            out.push(exists(format!("package {new}"), None));
        }
        for (from, to) in moves {
            let same = from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase();
            if to.exists() && !same && out.is_empty() {
                out.push(exists(
                    to.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                    None,
                ));
            }
        }
        out
    }

    /// Whether full names begin with it, such as `java` or `org`.
    fn is_package(&self, name: &str) -> bool {
        let start = format!("{name}.");
        let archives = &self.snapshot.classes.library.archives;
        self.snapshot.index.has_package(name)
            || archives
                .iter()
                .any(|a| a.type_names().any(|t| t.starts_with(&start)))
    }

    /// Methods with the new name and the same parameters, in any class that
    /// has or inherits the one that is renamed.
    fn clashing_methods(&self, found: &Found, family: &HashSet<Thing>, new: &str) -> Vec<Conflict> {
        let m = found.member();
        let all: Vec<_> = self.snapshot.index.types().collect();
        let clashes: BTreeMap<Thing, Conflict> = all
            .into_par_iter()
            .flat_map_iter(|t| {
                let view = View::new(&self.snapshot, source_path(t).unwrap_or(Path::new("")));
                let graph = Graph { types: &view };
                let (mut ours, mut theirs) = (Vec::new(), Vec::new());
                graph.walk(&own_type(t), |ty, entry| {
                    for (index, o) in entry.decl.members.iter().enumerate() {
                        let is_one = o.kind == MemberKind::Method && o.params.len() == m.params.len();
                        let is_inherited = entry.decl.name != t.decl.name;
                        if !is_one || is_inherited && o.flags.contains(Flags::PRIVATE) {
                            continue;
                        }
                        let here = Found {
                            owner: entry.clone(),
                            index,
                            generics: graph.generics(entry, ty),
                        };
                        let params = || {
                            o.params
                                .iter()
                                .map(|p| graph.member_type(&here, &p.ty))
                                .collect::<Vec<_>>()
                        };
                        if o.name == new {
                            theirs.push((here.clone(), params()));
                        } else if o.name == m.name && family.contains(&Thing::of_member(&here)) {
                            ours.push(params());
                        }
                    }
                    None::<()>
                });
                let same = |a: &[TypeRef], b: &[TypeRef]| a.iter().zip(b).all(|(a, b)| same_erasure(a, b));
                theirs.retain(|(_, params)| ours.iter().any(|p| same(p, params)));
                // The others are what this one overrides.
                theirs.truncate(1);
                theirs.into_iter().map(|(there, _)| {
                    let path = source_path(&there.owner);
                    let place = path.and_then(|p| Some((p, read(p)?))).map(|(p, text)| {
                        let start = there.member().span.offset as usize;
                        usage(&p.to_string_lossy(), &text, start..start + new.len())
                    });
                    let what = format!(
                        "{}.{}",
                        there.owner.decl.simple_name(),
                        there.member().signature()
                    );
                    let kind = ConflictKind::Exists;
                    (Thing::of_member(&there), Conflict { kind, what, place })
                })
            })
            .collect();
        clashes.into_values().collect()
    }
}

fn read(path: &Path) -> Option<Arc<str>> {
    Some(decode(std::fs::read(path).ok()?)?.0.into())
}

/// The length of the word at an offset.
fn word_length(text: &str, at: usize) -> usize {
    let rest = &text[at..];
    rest.find(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .unwrap_or(rest.len())
}

/// Variables with the new name that are visible where the renamed one is
/// declared, or the other way round. Java allows neither.
fn clashing_variables(document: &Document, declared: u32, old: &str, new: &str) -> Vec<Range<usize>> {
    let analysis = document.analysis();
    let root = document.tree.root_node();
    let at = |offset: usize, len: usize| {
        root.descendant_for_byte_range(offset, offset + len)
            .filter(|n| matches!(n.kind(), "identifier" | "type_identifier"))
    };
    let Some(own) = at(declared as usize, old.len()) else {
        return Vec::new();
    };
    // A class in between may use the name again.
    let class_around = |node: Node| {
        let mut n = node;
        while let Some(p) = n.parent().filter(|p| p.kind() != "class_body") {
            n = p;
        }
        n.parent().map(|p| p.id())
    };
    let sees = |from: Node, name: &str| {
        let mut all = analysis.locals(from).into_iter().map(|l| l.name);
        all.find(|n| syntax::text_of(*n, &document.text) == name && n.id() != from.id())
            .filter(|n| class_around(*n) == class_around(from))
            .map(|n| n.byte_range())
    };
    let mut out: Vec<_> = sees(own, new).into_iter().collect();
    each_identifier(root, &document.text, new, &mut |node| {
        let is_declaration = matches!(analysis.symbol(node), Some(Symbol::Local { span, .. }) if span.offset as usize == node.start_byte());
        if is_declaration && sees(node, old).is_some_and(|r| r.start == declared as usize) {
            out.push(node.byte_range());
        }
    });
    out.sort_by_key(|r| r.start);
    out.dedup();
    out
}

/// Makes the changes in memory and looks whether all names still mean what
/// they have meant.
struct Trial<'a> {
    prepared: &'a Prepared,
    moves: &'a BTreeMap<PathBuf, PathBuf>,
    new_names: &'a BTreeSet<String>,
}

impl Trial<'_> {
    fn run(&self, edits: &mut BTreeMap<Arc<Path>, Vec<Edit>>, mut checks: Vec<Check>) -> Vec<Conflict> {
        checks.extend(self.names_that_are_there(edits));
        let mut by_file: BTreeMap<Arc<Path>, Vec<Check>> = BTreeMap::new();
        for check in checks {
            by_file.entry(check.path.clone()).or_default().push(check);
        }
        // Putting `this.` in front of a field can be all that is needed.
        for round in 0..3 {
            let snapshot = self.changed(edits);
            let results: Vec<_> = by_file
                .par_iter()
                .map(|(path, checks)| (path.clone(), self.look(&snapshot, edits, path, checks)))
                .collect();
            let mut conflicts = Vec::new();
            let mut fixed = false;
            for (path, found) in results {
                for wrong in found {
                    match wrong.prefix.filter(|_| round < 2) {
                        Some(prefix) => {
                            fixed = true;
                            let list = edits.entry(path.clone()).or_default();
                            match list
                                .iter_mut()
                                .find(|e| e.range.start == wrong.at && !e.range.is_empty())
                            {
                                Some(edit) => edit.text.insert_str(0, &prefix),
                                None => list.push(Edit::new(wrong.at..wrong.at, prefix)),
                            }
                            *list = in_order(std::mem::take(list));
                        }
                        None => conflicts.push(wrong.conflict),
                    }
                }
            }
            if !fixed {
                return conflicts;
            }
        }
        Vec::new()
    }

    /// What already has one of the new names, anywhere in the project.
    fn names_that_are_there(&self, edits: &BTreeMap<Arc<Path>, Vec<Edit>>) -> Vec<Check> {
        let snapshot = &self.prepared.snapshot;
        let files: Vec<_> = snapshot.index.java_files().map(|(p, _)| p.clone()).collect();
        let is_local = matches!(self.prepared.subject, Subject::Local(..));
        files
            .into_par_iter()
            .filter(|path| !is_local || edits.contains_key(path))
            .filter_map(|path| {
                let text = read(&path)?;
                if !self.new_names.iter().any(|n| text.contains(n.as_str())) {
                    return None;
                }
                let document = Document::new(snapshot, &path, text.to_string(), false);
                let analysis = document.analysis();
                let mut found = Vec::new();
                for name in self.new_names {
                    each_identifier(document.tree.root_node(), &document.text, name, &mut |node| {
                        // Also packages, which a class or a variable can hide.
                        let Some(symbol) = analysis.symbol(node) else {
                            return;
                        };
                        found.push(Check {
                            path: path.clone(),
                            at: node.start_byte(),
                            old: name.clone(),
                            text: name.clone(),
                            meant: Thing::of(&symbol, &path),
                        });
                    });
                }
                Some(found)
            })
            .flatten_iter()
            .collect()
    }

    fn changed(&self, edits: &BTreeMap<Arc<Path>, Vec<Edit>>) -> Snapshot {
        let before = &self.prepared.snapshot;
        let mut files: Vec<(Arc<Path>, Arc<Path>, String)> = Vec::new();
        for (path, list) in edits {
            if before.index.unit(path).is_some()
                && let Some(text) = self.prepared.texts.get(path).cloned().or_else(|| read(path))
            {
                files.push((path.clone(), self.moved(path), edited(&text, list)));
            }
        }
        Snapshot {
            index: Arc::new(before.index.with(files)),
            ..before.clone()
        }
    }

    fn moved(&self, path: &Arc<Path>) -> Arc<Path> {
        self.moves
            .get(&**path)
            .map_or_else(|| path.clone(), |to| Arc::from(to.as_path()))
    }

    fn look(
        &self,
        snapshot: &Snapshot,
        edits: &BTreeMap<Arc<Path>, Vec<Edit>>,
        path: &Arc<Path>,
        checks: &[Check],
    ) -> Vec<Wrong> {
        let Some(old) = self.prepared.texts.get(path).cloned().or_else(|| read(path)) else {
            return Vec::new();
        };
        let none = Vec::new();
        let here = edits.get(path).unwrap_or(&none);
        let moved = self.moved(path);
        let document = Document::new(snapshot, &moved, edited(&old, here), false);
        let analysis = document.analysis();
        let after = |thing: &Thing| match thing {
            Thing::Own(path, offset) => {
                let list = edits.get(path).map_or(&[][..], Vec::as_slice);
                Thing::Own(self.moved(path), shifted(*offset as usize, list) as u32)
            }
            other => other.clone(),
        };
        let mut out = Vec::new();
        for check in checks {
            let mut at = shifted(check.at, here);
            // Something may have been put in front of it.
            let front = here.iter().filter(|e| e.range.start == check.at);
            at += front
                .map(|e| e.text.len() - if e.range.is_empty() { 0 } else { check.text.len() })
                .sum::<usize>();
            let node = document
                .tree
                .root_node()
                .descendant_for_byte_range(at, at + check.text.len());
            let Some(node) = node.filter(|n| n.byte_range() == (at..at + check.text.len())) else {
                continue;
            };
            let symbol = analysis.symbol(node);
            let meant = after(&check.meant);
            if symbol.as_ref().is_some_and(|s| Thing::of(s, &moved) == meant) {
                continue;
            }
            let hides = matches!(symbol, Some(Symbol::Local { .. }));
            let what = match &symbol {
                Some(Symbol::Local { name, ty, .. }) => format!("{} {name}", ty.display()),
                Some(Symbol::Member(f)) => {
                    format!("{}.{}", f.owner.decl.simple_name(), f.member().signature())
                }
                Some(Symbol::Type(t)) => t.decl.name.clone(),
                _ => check.text.clone(),
            };
            out.push(Wrong {
                at: check.at,
                prefix: hides
                    .then(|| qualifier(&analysis, node, &check.text, &meant))
                    .flatten(),
                conflict: Conflict {
                    kind: ConflictKind::Changes,
                    what,
                    place: Some(usage(
                        &path.to_string_lossy(),
                        &old,
                        check.at..check.at + check.old.len(),
                    )),
                },
            });
        }
        out
    }
}

struct Wrong {
    at: usize,
    /// What has to be in front of the name to mean the same as before.
    prefix: Option<String>,
    conflict: Conflict,
}

/// `this.` or the name of a class, for a field that a variable hides.
fn qualifier<'t>(analysis: &Analysis<'t>, node: Node<'t>, name: &str, meant: &Thing) -> Option<String> {
    let parent = node.parent()?;
    let is_qualified = parent.kind() == "field_access" && parent.child_by_field_name("field") == Some(node);
    if is_qualified {
        return None;
    }
    let here = analysis.this_types(node);
    let (position, ty, found) = here.iter().enumerate().find_map(|(i, ty)| {
        let found = analysis.graph.field(ty, name)?;
        (Thing::of_member(&found) == *meant).then_some((i, ty, found))
    })?;
    Some(if found.member().is_static() {
        format!("{}.", found.owner.decl.simple_name())
    } else if position == 0 {
        "this.".to_owned()
    } else {
        format!("{}.this.", ty.name.rsplit('.').next()?)
    })
}
