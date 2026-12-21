//! Navigation: where something is declared, implemented and used.

use crate::error::{HostError, Result};
use crate::files::{Nature, byte_offset, decode};
use crate::index::{Index, nature_of, source_path};
use crate::project::{Project, Snapshot, View};
use crate::refactor::thing::{Thing, Wanted, each_identifier, family, names_of_field, symbol_at};
use crate::search::TextMatch;
use rayon::prelude::*;
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::types::{Found, Graph, Origin, TypeEntry};
use sampan_java::{library, lombok, syntax};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use tree_sitter::Tree;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Location {
    /// The file, or the archive for library code.
    pub path: String,
    pub library_type: Option<String>,
    pub span: Span,
    pub title: String,
    /// The package or class it belongs to.
    pub container: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Hover {
    pub signature: String,
    pub container: String,
    /// The Javadoc as plain text.
    pub doc: String,
    pub span: Span,
    /// For a configuration property: its value when it is not set.
    pub default_value: Option<String>,
    /// For a configuration property that is deprecated: what to use instead,
    /// which may be nothing.
    pub deprecated: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Usages {
    pub title: String,
    pub matches: Vec<TextMatch>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OutlineItem {
    pub name: String,
    pub detail: String,
    pub kind: crate::search::HitKind,
    pub depth: u32,
    pub span: Span,
    /// Where all of it ends, with its body.
    pub last_line: u32,
    pub access: Access,
    /// What is special about a class.
    pub nature: Option<Nature>,
    pub is_static: bool,
    pub is_abstract: bool,
    pub is_deprecated: bool,
}

/// Who may use a declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Access {
    Public,
    Protected,
    Package,
    Private,
}

impl From<Flags> for Access {
    fn from(flags: Flags) -> Self {
        match flags {
            f if f.contains(Flags::PUBLIC) => Access::Public,
            f if f.contains(Flags::PROTECTED) => Access::Protected,
            f if f.contains(Flags::PRIVATE) => Access::Private,
            _ => Access::Package,
        }
    }
}

/// What there is to see of a library type.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryText {
    /// The type the file is named after.
    pub name: String,
    #[ts(type = "string")]
    pub text: Arc<str>,
    /// Otherwise only the declarations are known.
    pub is_source: bool,
}

/// A place in an editor. `text` is the current content, saved or not.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Cursor {
    pub path: String,
    /// Set when the editor shows library code.
    pub library_type: Option<String>,
    pub text: String,
    /// In UTF-16 units from the start of the text.
    pub offset: usize,
}

/// A parsed file with everything needed to resolve names in it.
pub struct Document<'a> {
    pub view: View<'a>,
    pub text: String,
    pub tree: Tree,
    pub unit: Arc<SourceUnit>,
}

impl<'a> Document<'a> {
    pub fn new(snapshot: &'a Snapshot, path: &Path, text: String, unsaved: bool) -> Self {
        let tree = syntax::parse(&text);
        let mut unit = syntax::read_tree(&text, &tree);
        lombok::expand(&mut unit);
        let unit = Arc::new(unit);
        let mut view = View::new(snapshot, path);
        if unsaved {
            let origin = Origin::Source {
                path: Arc::from(path),
                unit: unit.clone(),
            };
            view.unsaved = unit
                .types
                .iter()
                .map(|t| {
                    (
                        t.name.clone(),
                        TypeEntry {
                            decl: Arc::new(t.clone()),
                            origin: origin.clone(),
                        },
                    )
                })
                .collect();
        }
        Document {
            view,
            text,
            tree,
            unit,
        }
    }

    pub fn analysis(&self) -> Analysis<'_> {
        Analysis::new(&self.view, &self.text, &self.tree, &self.unit)
    }
}

impl Project {
    pub(crate) fn document<'a>(&self, snapshot: &'a Snapshot, at: &Cursor) -> Document<'a> {
        Document::new(
            snapshot,
            Path::new(&at.path),
            at.text.clone(),
            at.library_type.is_none(),
        )
    }

    pub fn definition(&self, at: &Cursor) -> Vec<Location> {
        if crate::config::format_of(&at.path).is_some() {
            return self.config_definition(at);
        }
        if at.library_type.is_none()
            && let Some(found) = self.placeholder_definition(at)
        {
            return found;
        }
        let snapshot = self.snapshot();
        let offset = byte_offset(&at.text, at.offset);
        if at.path.ends_with(".xml") {
            return self.mapper_definition(at);
        }
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let Some((_, symbol)) = symbol_at(&analysis, offset) else {
            return self.statement_definition(at).into_iter().collect();
        };
        match symbol {
            Symbol::Local {
                name,
                span,
                ty: container,
            }
            | Symbol::TypeParam {
                name,
                span,
                bound: container,
            } => vec![Location {
                path: at.path.clone(),
                library_type: at.library_type.clone(),
                span,
                title: name,
                container: container.display(),
            }],
            Symbol::Type(entry) => vec![self.locate_type(&entry)],
            Symbol::Member(found) => vec![self.locate_member(&found)],
            Symbol::Package(_) => Vec::new(),
        }
    }

    pub(crate) fn locate_type(&self, entry: &TypeEntry) -> Location {
        let container = entry.decl.name.rsplit_once('.').map_or("", |(p, _)| p).to_owned();
        let title = entry.decl.simple_name().to_owned();
        match &entry.origin {
            Origin::Source { path, .. } => Location {
                path: path.to_string_lossy().into_owned(),
                library_type: None,
                span: entry.decl.span,
                title,
                container,
            },
            Origin::Library { archive } => {
                let source = self.library_text(archive, &entry.decl.name);
                let unit = syntax::read(&source.text);
                let span = unit
                    .types
                    .iter()
                    .find(|t| t.name == entry.decl.name)
                    .map(|t| t.span)
                    .unwrap_or_default();
                Location {
                    path: archive.to_string_lossy().into_owned(),
                    library_type: Some(source.name),
                    span,
                    title,
                    container,
                }
            }
        }
    }

    pub(crate) fn locate_member(&self, found: &Found) -> Location {
        let (owner, m) = (&found.owner, found.member());
        let mut location = self.locate_type(owner);
        location.title = m.signature();
        location.container = owner.decl.name.clone();
        match &owner.origin {
            Origin::Source { .. } => location.span = m.span,
            Origin::Library { archive } => {
                let unit = syntax::read(&self.library_text(archive, &owner.decl.name).text);
                let source = unit.types.iter().find(|t| t.name == owner.decl.name);
                let same_name = source
                    .into_iter()
                    .flat_map(|t| &t.members)
                    .filter(|s| s.name == m.name);
                let erased = |m: &Member| m.params.iter().map(|p| p.ty.display()).collect::<Vec<_>>();
                let best = same_name.max_by_key(|s| {
                    let same_kind = s.kind.is_callable() == m.kind.is_callable();
                    (
                        same_kind,
                        s.params.len() == m.params.len(),
                        erased(s) == erased(m),
                    )
                });
                location.span = best.map_or(location.span, |s| s.span);
            }
        }
        location
    }

    /// The source of a library type if there is one, its declarations otherwise.
    pub fn library_text(&self, archive: &Path, canonical: &str) -> LibraryText {
        let key = (archive.to_path_buf(), canonical.to_owned());
        let mut cache = self.shared.library_texts.lock();
        if let Some(at) = cache.iter().position(|(k, _)| *k == key) {
            let known = cache.remove(at);
            cache.insert(0, known.clone());
            return known.1;
        }
        let text = match library::read_source(archive, canonical) {
            Some((name, text)) => LibraryText {
                name,
                text: text.into(),
                is_source: true,
            },
            None => {
                let classes = self.snapshot().classes;
                let found = classes
                    .library
                    .archives
                    .iter()
                    .find(|a| a.path == archive)
                    .and_then(|a| a.load(canonical));
                LibraryText {
                    name: canonical.to_owned(),
                    text: found.map(|d| library::stub(&d)).unwrap_or_default().into(),
                    is_source: false,
                }
            }
        };
        cache.insert(0, (key, text.clone()));
        cache.truncate(16);
        text
    }

    /// Subclasses and overriding methods, and the SQL of a MyBatis mapper.
    pub fn implementations(&self, at: &Cursor) -> Vec<Location> {
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let symbol = symbol_at(&analysis, byte_offset(&at.text, at.offset));
        let (owner, method) = match symbol {
            Some((_, Symbol::Type(entry))) => (entry, None),
            Some((_, Symbol::Member(f))) if f.member().kind == MemberKind::Method => {
                (f.owner.clone(), Some(f.member().clone()))
            }
            _ => return Vec::new(),
        };
        let mut found: Vec<Location> = subtypes(&snapshot, &owner.decl.name)
            .into_iter()
            .filter_map(|t| match &method {
                None => Some(self.locate_type(&t)),
                Some(m) => {
                    let same =
                        |o: &Member| o.name == m.name && o.kind == m.kind && o.params.len() == m.params.len();
                    let index = t.decl.members.iter().position(same)?;
                    Some(self.locate_member(&Found {
                        owner: t,
                        index,
                        generics: Default::default(),
                    }))
                }
            })
            .collect();
        found.sort_by(|a, b| (&a.path, a.span.line).cmp(&(&b.path, b.span.line)));
        found.extend(mapper_statement(
            &snapshot.index,
            &owner.decl.name,
            method.as_ref().map(|m| m.name.as_str()),
        ));
        found
    }

    pub fn references(&self, at: &Cursor) -> Result<Usages> {
        let is_config = crate::config::format_of(&at.path).is_some();
        if (is_config || at.library_type.is_none())
            && let Some(found) = self.config_references(at)
        {
            return Ok(found);
        }
        if is_config {
            return Err(HostError::invalid("there is no key here"));
        }
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let (_, symbol) = symbol_at(&analysis, byte_offset(&at.text, at.offset))
            .filter(|(_, s)| !matches!(s, Symbol::Package(_)))
            .ok_or_else(|| HostError::invalid("there is no name here"))?;

        if let Symbol::Local { name, span, .. } | Symbol::TypeParam { name, span, .. } = &symbol {
            let mut matches = Vec::new();
            each_identifier(document.tree.root_node(), &document.text, name, &mut |n| {
                let declared = match analysis.symbol(n) {
                    Some(Symbol::Local { span, .. } | Symbol::TypeParam { span, .. }) => Some(span.offset),
                    _ => None,
                };
                if declared == Some(span.offset) {
                    matches.push(usage(&at.path, &document.text, n.byte_range()));
                }
            });
            return Ok(Usages {
                title: name.clone(),
                matches,
            });
        }
        // What is in the editor may not have been saved, but what the files
        // refer to has.
        let (title, wanted) = wanted(&snapshot, &symbol);
        let matches = wanted
            .find(&snapshot)
            .into_par_iter()
            .flat_map_iter(|f| {
                let path = f.path.to_string_lossy().into_owned();
                let hits: Vec<_> = f
                    .hits
                    .iter()
                    .map(|h| usage(&path, &f.text, h.range.clone()))
                    .collect();
                hits
            })
            .collect();
        Ok(Usages { title, matches })
    }

    pub fn hover(&self, at: &Cursor) -> Option<Hover> {
        if crate::config::format_of(&at.path).is_some() {
            return self.config_hover(at);
        }
        if at.library_type.is_none()
            && let Some(found) = self.placeholder_hover(at)
        {
            return Some(found);
        }
        if at.path.ends_with(".xml") {
            return self.mapper_hover(at);
        }
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let Some((span, symbol)) = symbol_at(&analysis, byte_offset(&at.text, at.offset)) else {
            return self.statement_hover(at);
        };
        let (signature, container, entry, member) = match symbol {
            Symbol::Local { .. } | Symbol::TypeParam { .. } => {
                let signature = match symbol {
                    Symbol::Local { name, ty, .. } => format!("{} {name}", ty.display()),
                    Symbol::TypeParam { name, bound, .. } => format!("{name} extends {}", bound.display()),
                    _ => String::new(),
                };
                return Some(Hover {
                    signature,
                    container: String::new(),
                    doc: String::new(),
                    span,
                    default_value: None,
                    deprecated: None,
                });
            }
            Symbol::Package(_) => return None,
            Symbol::Type(t) => {
                let word = match t.decl.kind {
                    TypeKind::Class => "class",
                    TypeKind::Interface => "interface",
                    TypeKind::Enum => "enum",
                    TypeKind::Record => "record",
                    TypeKind::Annotation => "@interface",
                };
                let package = t.decl.name.rsplit_once('.').map_or("", |(p, _)| p).to_owned();
                (format!("{word} {}", t.decl.simple_name()), package, t, None)
            }
            Symbol::Member(f) => {
                let m = f.member();
                let signature = match m.kind {
                    MemberKind::Constructor | MemberKind::EnumConstant => m.signature(),
                    _ => format!(
                        "{} {}",
                        analysis.graph.member_type(&f, &m.ty).display(),
                        m.signature()
                    ),
                };
                (
                    signature,
                    f.owner.decl.name.clone(),
                    f.owner.clone(),
                    Some(m.clone()),
                )
            }
        };
        let doc = self.javadoc(&entry, member.as_ref()).unwrap_or_default();
        Some(Hover {
            signature,
            container,
            doc,
            span,
            default_value: None,
            deprecated: None,
        })
    }

    pub(crate) fn javadoc(&self, entry: &TypeEntry, member: Option<&Member>) -> Option<String> {
        let (text, span) = match &entry.origin {
            Origin::Source { path, .. } => (
                decode(std::fs::read(path).ok()?)?.0,
                member.map_or(entry.decl.span, |m| m.span),
            ),
            Origin::Library { archive } => {
                let text = self.library_text(archive, &entry.decl.name).text.to_string();
                let location = match member {
                    None => self.locate_type(entry),
                    Some(m) => {
                        let index = entry.decl.members.iter().position(|o| o == m)?;
                        self.locate_member(&Found {
                            owner: entry.clone(),
                            index,
                            generics: Default::default(),
                        })
                    }
                };
                (text, location.span)
            }
        };
        javadoc_at(&text, &syntax::parse(&text), span.offset as usize)
    }
}

/// The comment of the class or member whose name is at a place.
pub(crate) fn javadoc_at(text: &str, tree: &Tree, offset: usize) -> Option<String> {
    let mut node = tree.root_node().descendant_for_byte_range(offset, offset)?;
    while !node.kind().ends_with("_declaration") && node.kind() != "enum_constant" {
        node = node.parent()?;
    }
    let comment = node.prev_sibling().filter(|c| c.kind() == "block_comment")?;
    let comment = text
        .get(comment.byte_range())?
        .strip_prefix("/**")?
        .strip_suffix("*/")?;
    Some(plain_javadoc(comment))
}

/// Removes the decoration and the markup of a Javadoc comment.
pub(crate) fn plain_javadoc(comment: &str) -> String {
    let lines = comment.lines().map(|l| {
        l.trim()
            .trim_start_matches('*')
            .strip_prefix(' ')
            .unwrap_or(l.trim().trim_start_matches('*'))
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['{', '<', '&']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let inline = rest.strip_prefix("{@").and_then(|r| r.split_once('}'));
        let tag = rest
            .strip_prefix('<')
            .filter(|r| r.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/'))
            .and_then(|r| r.split_once('>'));
        if let Some((body, after)) = inline {
            let (_, shown) = body.split_once(char::is_whitespace).unwrap_or(("", ""));
            out.push_str(shown.trim().trim_start_matches('#'));
            rest = after;
        } else if let Some((tag, after)) = tag {
            let breaks = match tag {
                "p" => "\n\n",
                "li" | "br" | "br/" | "pre" | "/pre" | "ul" | "/ul" | "tr" => "\n",
                _ => "",
            };
            while !out.ends_with(breaks) {
                out.push('\n');
            }
            rest = after;
        } else {
            let entity = [
                ("&lt;", "<"),
                ("&gt;", ">"),
                ("&amp;", "&"),
                ("&nbsp;", " "),
                ("&quot;", "\""),
            ];
            let (shown, length) = entity
                .iter()
                .find(|(e, _)| rest.starts_with(e))
                .map_or((&rest[..1], 1), |(e, s)| (*s, e.len()));
            out.push_str(shown);
            rest = &rest[length..];
        }
    }
    out.push_str(rest);
    let mut compact = String::new();
    for line in out.lines().map(str::trim_end) {
        if !(line.trim().is_empty() && (compact.is_empty() || compact.ends_with("\n\n"))) {
            compact.push_str(line);
            compact.push('\n');
        }
    }
    compact.trim().to_owned()
}

/// What the uses of a type or a member are compared with.
pub(crate) fn wanted(snapshot: &Snapshot, symbol: &Symbol) -> (String, Wanted) {
    match symbol {
        Symbol::Member(f) => {
            let m = f.member();
            let title = format!("{}.{}", f.owner.decl.simple_name(), m.signature());
            let wanted = match m.kind {
                MemberKind::Constructor if !m.flags.contains(Flags::GENERATED) => Wanted {
                    constructor: Some(m.span),
                    ..Wanted::new([Thing::of_type(&f.owner)].into(), [m.name.clone()])
                },
                MemberKind::Constructor => Wanted::new([Thing::of_type(&f.owner)].into(), [m.name.clone()]),
                MemberKind::Method => Wanted::new(family(snapshot, f).members, names_of_field(f)),
                _ => Wanted::new([Thing::of_member(f)].into(), names_of_field(f)),
            };
            (title, wanted)
        }
        Symbol::Type(t) => {
            let name = t.decl.simple_name().to_owned();
            (name.clone(), Wanted::new([Thing::of_type(t)].into(), [name]))
        }
        _ => (String::new(), Wanted::new(Default::default(), [])),
    }
}

/// A part of a text, with the line it is in.
pub(crate) fn usage(path: &str, text: &str, range: Range<usize>) -> TextMatch {
    let length = text[range.clone()].lines().next().unwrap_or("").len();
    let span = span_at(text, range.start, length);
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let line = text[start..].lines().next().unwrap_or("");
    let trimmed = line.trim_start();
    let indent = line[..line.len() - trimmed.len()].encode_utf16().count() as u32;
    TextMatch {
        path: path.to_owned(),
        line_text: trimmed.trim_end().chars().take(300).collect(),
        start: span.column.saturating_sub(indent),
        end: span.end_column.saturating_sub(indent),
        span,
    }
}

/// The types in the project that extend or implement `name`.
pub(crate) fn subtypes(snapshot: &Snapshot, name: &str) -> Vec<TypeEntry> {
    let all: Vec<_> = snapshot.index.types().collect();
    all.into_par_iter()
        .filter(|t| t.decl.name != name && (t.decl.superclass.is_some() || !t.decl.interfaces.is_empty()))
        .filter(|t| {
            let view = View::new(snapshot, source_path(t).unwrap_or(Path::new("")));
            Graph { types: &view }.is_subtype(&TypeRef::new(t.decl.name.clone()), name)
        })
        .cloned()
        .collect()
}

/// The last line of the declaration with this name.
fn last_line(tree: &Tree, name: Span) -> u32 {
    let at = name.offset as usize;
    let mut node = tree.root_node().descendant_for_byte_range(at, at + 1);
    while let Some(here) = node {
        if here.kind().ends_with("_declaration") || here.kind() == "enum_constant" {
            return here.end_position().row as u32;
        }
        node = here.parent();
    }
    name.line
}

/// `signature` and `type` of a member, with what its picture depends on.
pub(crate) fn item_of(m: &Member, owner: &TypeDecl, depth: u32, last_line: u32) -> OutlineItem {
    OutlineItem {
        name: m.signature(),
        detail: if m.kind == MemberKind::Constructor {
            String::new()
        } else {
            m.ty.display()
        },
        kind: if m.kind.is_callable() {
            crate::search::HitKind::Method
        } else {
            crate::search::HitKind::Field
        },
        depth,
        span: m.span,
        last_line,
        access: m.flags.into(),
        nature: None,
        is_static: m.is_static(),
        // Everything in an interface is, so it says nothing there.
        is_abstract: !owner.is_interface() && m.flags.contains(Flags::ABSTRACT),
        is_deprecated: m.annotation("Deprecated").is_some(),
    }
}

pub(crate) fn item_of_type(t: &TypeDecl, depth: u32, last_line: u32) -> OutlineItem {
    OutlineItem {
        name: t.simple_name().to_owned(),
        detail: String::new(),
        kind: t.kind.into(),
        depth,
        span: t.span,
        last_line,
        access: t.flags.into(),
        nature: nature_of(t),
        is_static: false,
        is_abstract: t.kind == TypeKind::Class && t.flags.contains(Flags::ABSTRACT),
        is_deprecated: t.annotation("Deprecated").is_some(),
    }
}

pub fn outline(text: &str) -> Vec<OutlineItem> {
    let tree = syntax::parse(text);
    let unit = syntax::read_tree(text, &tree);
    let mut items = Vec::new();
    for t in &unit.types {
        let depth = t
            .name
            .strip_prefix(&unit.package)
            .unwrap_or(&t.name)
            .trim_start_matches('.')
            .matches('.')
            .count() as u32;
        items.push(item_of_type(t, depth, last_line(&tree, t.span)));
        items.extend(
            t.members
                .iter()
                .filter(|m| m.span != t.span)
                .map(|m| item_of(m, t, depth + 1, last_line(&tree, m.span))),
        );
    }
    items.sort_by_key(|i| i.span.offset);
    items
}

// ---- MyBatis ---------------------------------------------------------------

/// Finds `<select id="method">` in the XML file that belongs to a mapper.
fn mapper_statement(index: &Index, mapper: &str, method: Option<&str>) -> Option<Location> {
    let namespace = format!("namespace=\"{mapper}\"");
    let mut files: Vec<_> = index
        .files()
        .filter(|p| p.extension().is_some_and(|x| x == "xml"))
        .collect();
    files.sort();
    files.into_par_iter().find_map_first(|path| {
        let (text, _) = decode(std::fs::read(path).ok()?)?;
        let mapper_at = text.find(&namespace)?;
        let (at, title) = match method {
            Some(method) => (
                statement_ids(&text, mapper, method).first()?.start,
                method.to_owned(),
            ),
            None => (
                mapper_at + 11,
                mapper.rsplit('.').next().unwrap_or(mapper).to_owned(),
            ),
        };
        let span = span_at(&text, at, title.len().min(text.len() - at));
        let container = path.file_name()?.to_string_lossy().into_owned();
        Some(Location {
            path: path.to_string_lossy().into_owned(),
            library_type: None,
            span,
            title,
            container,
        })
    })
}

/// Where the XML of a mapper has the SQL for one of its methods.
pub(crate) fn statement_ids(text: &str, mapper: &str, method: &str) -> Vec<Range<usize>> {
    if !text.contains(&format!("namespace=\"{mapper}\"")) {
        return Vec::new();
    }
    let id = format!("id=\"{method}\"");
    let ids = text.match_indices(&id).filter(|(i, _)| {
        let tag = text[..*i].rsplit('<').next().unwrap_or("");
        let kinds = ["select", "insert", "update", "delete"];
        kinds.iter().any(|k| tag.starts_with(k))
    });
    ids.map(|(i, _)| i + 4..i + 4 + method.len()).collect()
}

pub(crate) fn span_at(text: &str, offset: usize, length: usize) -> Span {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let column = text[line_start..offset].encode_utf16().count() as u32;
    Span {
        line: text[..offset].matches('\n').count() as u32,
        column,
        end_column: column + text[offset..offset + length].encode_utf16().count() as u32,
        offset: offset as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javadoc_becomes_plain_text() {
        let comment = "\n     * Returns {@code null} if <b>empty</b>.\n     * <p>See {@link #other other()} &amp; co.\n     *\n     *\n     * @param id the {@linkplain Long id}\n     ";
        assert_eq!(
            plain_javadoc(comment),
            "Returns null if empty.\n\nSee other other() & co.\n\n@param id the Long id"
        );
    }

    #[test]
    fn outline_follows_the_text_and_leaves_out_generated_members() {
        let items = outline("package p; @Data class A { int x; enum E { ONE } void f(String s) {} }");
        let shown: Vec<_> = items.iter().map(|i| (i.depth, i.name.as_str())).collect();
        assert_eq!(
            shown,
            [(0, "A"), (1, "x"), (1, "E"), (2, "ONE"), (1, "f(String s)")]
        );
    }

    #[test]
    fn outline_says_where_a_declaration_ends_and_who_may_use_it() {
        let items = outline(
            "abstract class A {\n  private static int x,\n    y;\n  @Deprecated\n  protected abstract void f(\n      int a);\n  interface I {\n    void g();\n  }\n}\n",
        );
        let shown: Vec<_> = items
            .iter()
            .map(|i| (i.name.as_str(), i.span.line, i.last_line, i.access))
            .collect();
        assert_eq!(
            shown,
            [
                ("A", 0, 9, Access::Package),
                ("x", 1, 2, Access::Private),
                ("y", 2, 2, Access::Private),
                ("f(int a)", 4, 5, Access::Protected),
                ("I", 6, 8, Access::Package),
                ("g()", 7, 7, Access::Public),
            ]
        );
        let marked = |with: fn(&OutlineItem) -> bool| -> Vec<&str> {
            items
                .iter()
                .filter(|i| with(i))
                .map(|i| i.name.as_str())
                .collect()
        };
        assert_eq!(items[0].nature, Some(Nature::Abstract));
        assert_eq!(marked(|i| i.is_static), ["x", "y"]);
        assert_eq!(marked(|i| i.is_abstract), ["A", "f(int a)"]);
        assert_eq!(marked(|i| i.is_deprecated), ["f(int a)"]);
    }
}
