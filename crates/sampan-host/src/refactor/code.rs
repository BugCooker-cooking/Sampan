//! What all features that write code have in common.

use super::changes::Edit;
use super::imports::Importer;
use crate::files::byte_offset;
use crate::nav::Document;
use crate::project::Snapshot;
use sampan_java::decl::*;
use sampan_java::format::Style;
use sampan_java::infer::Analysis;
use sampan_java::library;
use sampan_java::syntax::{children, text_of, type_kind};
use sampan_java::types::{Found, Origin, Types};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use tree_sitter::Node;
use ts_rs::TS;

/// Replaces a part of the text in an editor. Offsets count UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TextEdit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// What some action does to the code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeChange {
    /// Another file than the one in the editor.
    pub path: Option<String>,
    /// Whether that is a new file.
    pub creates: bool,
    /// In order.
    pub edits: Vec<TextEdit>,
    /// Parts of the new text that get selected, so that one can go on typing:
    /// the name of something new, wherever it is used.
    pub select: Vec<(usize, usize)>,
}

/// A part of the text in an editor. Without a selection, both ends are the same.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Selection {
    pub path: String,
    pub text: String,
    /// In UTF-16 units.
    pub from: usize,
    pub to: usize,
}

impl Selection {
    pub fn bytes(&self) -> Range<usize> {
        let from = byte_offset(&self.text, self.from);
        from..byte_offset(&self.text, self.to).max(from)
    }

    pub fn document<'s>(&self, snapshot: &'s Snapshot) -> Document<'s> {
        Document::new(snapshot, Path::new(&self.path), self.text.clone(), true)
    }
}

/// Around a name that shall be selected, in new code.
const MARK: char = '\u{E000}';

pub fn marked(name: &str) -> String {
    format!("{MARK}{name}{MARK}")
}

/// Code that is being written into a file.
pub struct Draft<'d> {
    pub document: &'d Document<'d>,
    pub analysis: &'d Analysis<'d>,
    pub style: Style,
    /// Type parameters of a method that is being written.
    pub variables: Vec<String>,
    /// Sources of libraries that have been read, by the name of the type.
    sources: HashMap<String, Option<SourceUnit>>,
    importer: Importer,
    edits: Vec<Edit>,
}

impl<'d> Draft<'d> {
    pub fn new(document: &'d Document<'d>, analysis: &'d Analysis<'d>, style: Style) -> Self {
        Draft {
            document,
            analysis,
            style,
            variables: Vec::new(),
            sources: HashMap::new(),
            importer: Importer::new(document),
            edits: Vec::new(),
        }
    }

    pub fn replace(&mut self, range: Range<usize>, text: impl Into<String>) {
        self.edits.push(Edit::new(range, text));
    }

    pub fn insert(&mut self, at: usize, text: impl Into<String>) {
        self.replace(at..at, text);
    }

    /// How a class is called at a place. If needed, it gets an import.
    pub fn class_name(&mut self, canonical: &str, at: Node) -> String {
        let simple = canonical.rsplit('.').next().unwrap_or(canonical);
        let enclosing = self.analysis.enclosing_type(at);
        let graph = &self.analysis.graph;
        let is_param = self.analysis.type_param(simple, at).is_some();
        let meant = graph
            .resolve_name(simple, &self.document.unit, &enclosing)
            .map(|t| t.decl.name.clone());
        match meant {
            _ if is_param => return canonical.to_owned(),
            Some(name) if name == canonical => return simple.to_owned(),
            // The name is in use for something else.
            Some(_) => return canonical.to_owned(),
            None => {}
        }
        // `Map.Entry` says more than `Entry`.
        if let Some((outer, _)) = canonical.rsplit_once('.')
            && self.document.view.find(outer).is_some()
        {
            return format!("{}.{simple}", self.class_name(outer, at));
        }
        self.importer.take(canonical)
    }

    /// How a type is written at a place.
    pub fn type_name(&mut self, ty: &TypeRef, at: Node) -> String {
        let mut out = if ty.is_unknown() {
            self.class_name("java.lang.Object", at)
        } else if let Some(variable) = ty.variable() {
            let name = variable.split('@').next().unwrap_or(variable);
            if self.has_variable(name, at) {
                name.to_owned()
            } else {
                self.class_name("java.lang.Object", at)
            }
        } else if is_primitive(&ty.name) {
            ty.name.clone()
        } else if let Some(name) = self.inner_name(ty, at) {
            return name + &"[]".repeat(ty.dims.into());
        } else {
            self.class_name(&ty.name, at)
        };
        if !ty.args.is_empty() {
            let args: Vec<_> = ty.args.iter().map(|a| self.argument_name(a, at)).collect();
            out = format!("{out}<{}>", args.join(", "));
        }
        out + &"[]".repeat(ty.dims.into())
    }

    /// `Outer<String>.Inner`: the arguments of the outer class follow those of
    /// the inner one.
    fn inner_name(&mut self, ty: &TypeRef, at: Node) -> Option<String> {
        let own = self.document.view.find(&ty.name)?.decl.type_params.len();
        if ty.args.len() <= own {
            return None;
        }
        let (outer, simple) = ty.name.rsplit_once('.')?;
        let outer = TypeRef {
            args: ty.args[own..].to_vec(),
            ..TypeRef::new(outer)
        };
        let inner = TypeRef {
            args: ty.args[..own].to_vec(),
            ..TypeRef::new(simple)
        };
        let args: Vec<_> = inner.args.iter().map(|a| self.argument_name(a, at)).collect();
        let args = match args.is_empty() {
            true => String::new(),
            false => format!("<{}>", args.join(", ")),
        };
        Some(format!("{}.{simple}{args}", self.type_name(&outer, at)))
    }

    fn has_variable(&self, name: &str, at: Node) -> bool {
        self.variables.iter().any(|v| v == name) || self.analysis.type_param(name, at).is_some()
    }

    fn argument_name(&mut self, ty: &TypeRef, at: Node) -> String {
        let is_lost = |v: &str| !self.has_variable(v, at);
        if ty.is_unknown() || ty.dims == 0 && ty.variable().is_some_and(is_lost) {
            return "?".to_owned();
        }
        let name = self.type_name(ty, at);
        match ty.wild {
            Wild::No => name,
            Wild::Extends => format!("? extends {name}"),
            Wild::Super => format!("? super {name}"),
        }
    }

    /// What the parameters of a method are called. Class files do not say it
    /// for methods without code, but the sources may be there.
    pub fn param_names(&mut self, found: &Found) -> Vec<String> {
        let m = found.member();
        if let Origin::Library { archive } = &found.owner.origin {
            let owner = &found.owner.decl.name;
            let unit = self.sources.entry(owner.clone()).or_insert_with(|| {
                let (_, text) = library::read_source(archive, owner)?;
                Some(crate::index::read_unit(&text))
            });
            let types = unit.iter().flat_map(|u| &u.types).filter(|t| t.name == *owner);
            let simple = |ty: &TypeRef| {
                let name = ty.name.trim_start_matches('#');
                (name.rsplit('.').next().map(str::to_owned), ty.dims)
            };
            let wanted: Vec<_> = m.params.iter().map(|p| simple(&p.ty)).collect();
            let mut same = types.flat_map(|t| &t.members).filter(|o| {
                o.name == m.name && o.params.iter().map(|p| simple(&p.ty)).eq(wanted.iter().cloned())
            });
            if let Some(source) = same.next() {
                return source.params.iter().map(|p| p.name.clone()).collect();
            }
        }
        m.params.iter().map(|p| p.name.clone()).collect()
    }

    /// The white space at the start of the line of an offset, in columns.
    pub fn indent_at(&self, offset: usize) -> usize {
        let text = &self.document.text;
        let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let line = &text[start..];
        let blank = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        self.style.width(blank)
    }

    /// Code that was written with four spaces for each level, at `indent`. The
    /// first line has to be where it belongs already.
    pub fn at_level(&self, code: &str, indent: usize) -> String {
        let mut out = String::new();
        for (i, line) in code.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let rest = line.trim_start_matches(' ');
            if i > 0 && !rest.is_empty() {
                let levels = (line.len() - rest.len()) / 4;
                let more = (line.len() - rest.len()) % 4;
                out += &self.style.blank(indent + levels * self.style.indent + more);
            }
            out += rest;
        }
        out
    }

    /// Moves lines of existing code, of which the first starts at `from`.
    pub fn moved(&self, code: &str, from: usize, to: usize) -> String {
        let mut out = String::new();
        for (i, line) in code.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let rest = line.trim_start_matches([' ', '\t']);
            if i > 0 && !rest.trim().is_empty() {
                let width = self.style.width(&line[..line.len() - rest.len()]);
                out += &self.style.blank((width + to).saturating_sub(from));
            }
            out += if i == 0 { line } else { rest };
        }
        out
    }

    pub fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    pub fn finish(mut self) -> CodeChange {
        let text = &self.document.text;
        self.edits.extend(self.importer.edits(text));
        // Keeps the order of what goes to the same place.
        self.edits.sort_by_key(|e| e.range.start);
        let mut out = CodeChange::default();
        let units = |text: &str| text.encode_utf16().count();
        // How far the old and the new text have been read, in units.
        let (mut at, mut old, mut new) = (0, 0, 0);
        let mut marks = Vec::new();
        for edit in self.edits {
            let between = units(&text[at..edit.range.start]);
            old += between;
            new += between;
            let removed = units(&text[edit.range.clone()]);
            let mut added = String::new();
            for part in edit.text.split_inclusive(MARK) {
                added += part.trim_end_matches(MARK);
                if part.ends_with(MARK) {
                    marks.push(new + units(&added));
                }
            }
            let length = units(&added);
            out.edits.push(TextEdit {
                from: old,
                to: old + removed,
                text: added,
            });
            old += removed;
            new += length;
            at = edit.range.end;
        }
        out.select = marks.chunks_exact(2).map(|pair| (pair[0], pair[1])).collect();
        out
    }
}

/// The innermost class around a place, as the node with its members.
pub fn class_around(node: Node) -> Option<Node> {
    let is_class = |n: &Node| {
        matches!(
            n.kind(),
            "class_body" | "interface_body" | "enum_body" | "annotation_type_body"
        )
    };
    around(node, &is_class)
}

/// The innermost node that fits, which can be the node itself.
pub fn around<'t>(node: Node<'t>, wanted: &dyn Fn(&Node<'t>) -> bool) -> Option<Node<'t>> {
    std::iter::successors(Some(node), |n| n.parent()).find(|n| wanted(n))
}

/// The type whose members are in a body, with its own type parameters.
pub fn type_of_body(analysis: &Analysis, body: Node) -> Option<TypeRef> {
    let inside = children(body).next().unwrap_or(body);
    let of = if inside == body { body } else { inside };
    let first = analysis.this_types(of).into_iter().next();
    first.or_else(|| {
        // An empty body has nothing inside that could be asked.
        let declaration = body.parent()?;
        let name = declaration.child_by_field_name("name")?;
        analysis.this_types(name).into_iter().next()
    })
}

/// The members in a body. Those of an enum are one level deeper.
pub fn members_in(body: Node) -> Vec<Node> {
    children(body)
        .flat_map(|c| match c.kind() {
            "enum_body_declarations" => children(c).collect(),
            _ => vec![c],
        })
        .filter(|c| !matches!(c.kind(), "line_comment" | "block_comment" | "enum_constant"))
        .collect()
}

pub fn is_callable(node: Node) -> bool {
    matches!(
        node.kind(),
        "method_declaration" | "constructor_declaration" | "compact_constructor_declaration"
    )
}

pub fn has_modifier(declaration: Node, modifier: &str) -> bool {
    let Some(list) = sampan_java::syntax::child_of_kind(declaration, "modifiers") else {
        return false;
    };
    let mut cursor = list.walk();
    list.children(&mut cursor).any(|m| m.kind() == modifier)
}

/// Whether code at a place has no `this`.
pub fn is_static_context(node: Node) -> bool {
    let holder = around(node, &|n| {
        is_callable(*n)
            || matches!(
                n.kind(),
                "field_declaration" | "static_initializer" | "class_body"
            )
    });
    holder.is_some_and(|h| h.kind() == "static_initializer" || has_modifier(h, "static"))
}

/// The names in a part of the code that could be those of variables.
pub fn words_in(node: Node, text: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        let is_other = || {
            let is_called = n.parent().is_some_and(|p| {
                matches!(p.kind(), "method_invocation" | "method_declaration")
                    && p.child_by_field_name("name") == Some(n)
            });
            is_called || n.prev_sibling().is_some_and(|p| p.kind() == ".")
        };
        if n.kind() == "identifier" && !is_other() {
            out.insert(text_of(n, text).to_owned());
        }
        stack.extend(children(n));
    }
    out
}

/// Where a new member goes: the offset, its indentation, and whether something
/// is before and after it.
pub struct Place {
    pub at: usize,
    pub indent: usize,
    pub has_before: bool,
    pub has_after: bool,
}

impl Draft<'_> {
    /// The place after a member, or at the start of the class.
    pub fn place_after(&self, body: Node, member: Option<Node>) -> Place {
        let members = members_in(body);
        let level = match members.first() {
            Some(first) => self.indent_at(first.start_byte()),
            None => self.indent_at(body.parent().unwrap_or(body).start_byte()) + self.style.indent,
        };
        let start = match body.kind() {
            // After the constants, which need a semicolon then.
            "enum_body" => {
                let declarations = sampan_java::syntax::child_of_kind(body, "enum_body_declarations");
                declarations.map_or(body.end_byte() - 1, |d| d.start_byte() + 1)
            }
            _ => body.start_byte() + 1,
        };
        let at = member.map_or(start, |m| self.after_comment(m.end_byte()));
        Place {
            at,
            indent: level,
            has_before: member.is_some(),
            has_after: members.iter().any(|m| m.start_byte() >= at),
        }
    }

    /// A comment at the end of the line belongs to what is there.
    fn after_comment(&self, at: usize) -> usize {
        let line = self.document.text[at..].split('\n').next().unwrap_or("");
        if line.trim_start().starts_with("//") {
            at + line.trim_end().len()
        } else {
            at
        }
    }

    /// Writes members, with an empty line between them.
    pub fn add_members(&mut self, body: Node, place: &Place, members: &[String]) {
        if members.is_empty() {
            return;
        }
        let blank = self.style.blank(place.indent);
        let code: Vec<_> = members
            .iter()
            .map(|m| format!("{blank}{}", self.at_level(m, place.indent)))
            .collect();
        self.add_lines(body, place, &code.join("\n\n"));
    }

    /// The same for lines that are indented already.
    pub fn add_lines(&mut self, body: Node, place: &Place, code: &str) {
        let text = &self.document.text;
        let outer = self.style.blank(place.indent.saturating_sub(self.style.indent));
        let needs_semicolon = body.kind() == "enum_body"
            && sampan_java::syntax::child_of_kind(body, "enum_body_declarations").is_none();
        let at = match body.kind() {
            // The space in front of the brace goes.
            "enum_body" if needs_semicolon => text[..place.at].trim_end().len(),
            _ => place.at,
        };
        let rest = &text[at..body.end_byte() - 1];
        let mut before = if place.has_before { "\n\n" } else { "\n" }.to_owned();
        if needs_semicolon {
            // Behind the last constant, which can have a comment after it.
            let mut cursor = body.walk();
            let parts = body.children(&mut cursor);
            let last = parts
                .filter(|c| c.kind() != "}" && !c.kind().ends_with("_comment"))
                .last();
            let end = last.map_or(at, |l| l.end_byte());
            before = "\n\n".to_owned();
            match end == at {
                true => before.insert(0, ';'),
                false => self.insert(end, ";"),
            }
        }
        let after = match place.has_after {
            true if rest.starts_with("\n\n") => String::new(),
            true => "\n".to_owned(),
            // `{}` becomes two lines.
            false if rest.contains('\n') => String::new(),
            false => format!("\n{outer}"),
        };
        self.replace(at..at, format!("{before}{code}{after}"));
    }
}

impl Draft<'_> {
    /// Writes a field behind those that are there, or behind the constants.
    pub fn add_field(&mut self, body: Node, code: &str, is_constant: bool) {
        let members = members_in(body);
        let is_field = |m: &Node| matches!(m.kind(), "field_declaration" | "constant_declaration");
        let is_fixed = |m: &Node| {
            m.kind() == "constant_declaration" || has_modifier(*m, "static") && has_modifier(*m, "final")
        };
        // Only those at the top: others further down have their reasons.
        let top: Vec<_> = members.iter().take_while(|m| is_field(m)).collect();
        let after = match is_constant {
            true => top.iter().rfind(|m| is_fixed(m)),
            false => top.last(),
        };
        let place = self.place_after(body, after.map(|m| **m));
        let blank = self.style.blank(place.indent);
        let text = &self.document.text;
        let line = format!("{blank}{}", self.at_level(code, place.indent));
        if after.is_some() {
            self.insert(place.at, format!("\n{line}"));
        } else if body.kind() == "enum_body" || !place.has_after {
            self.add_members(body, &place, &[code.to_owned()]);
        } else {
            // Fields stay together, anything else keeps its distance.
            let gap = if top.is_empty() { "\n" } else { "" };
            let rest = &text[place.at..];
            let gap = if rest.trim_start_matches([' ', '\t']).starts_with("\n\n") {
                ""
            } else {
                gap
            };
            self.insert(place.at, format!("\n{line}{gap}"));
        }
    }
}

/// The kind of a declaration and its name, as in `class Order`.
pub fn declaration_name<'s>(node: Node, text: &'s str) -> Option<&'s str> {
    type_kind(node)?;
    Some(text_of(node.child_by_field_name("name")?, text))
}

/// For a new file or another file of the project.
pub fn source_document<'s>(snapshot: &'s Snapshot, path: &Arc<Path>) -> Option<Document<'s>> {
    let text = crate::files::decode(std::fs::read(path).ok()?)?.0;
    Some(Document::new(snapshot, path, text.replace("\r\n", "\n"), false))
}
