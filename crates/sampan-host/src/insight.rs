//! What the editor shows about the code at and around the cursor without
//! leaving the file: where else a name is used, what a call takes, what a name
//! stands for, and hints between the code.

use crate::files::{Units, byte_offset, decode};
use crate::nav::{Cursor, Document, Location};
use crate::project::Project;
use crate::refactor::thing::{Thing, each_identifier, names_of_field, own_type, symbol_at};
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::syntax::{self, children, text_of, type_kind};
use sampan_java::types::{Found, Types, same_erasure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use tree_sitter::{Node, Tree};
use ts_rs::TS;

/// A place in the file that means the same as the one at the cursor. Offsets
/// count UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Occurrence {
    pub from: usize,
    pub to: usize,
    /// A variable gets its value here.
    pub is_write: bool,
}

/// What a call can take, for each of the methods it can mean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Signatures {
    /// Right after the opening parenthesis, in UTF-16 units.
    pub from: usize,
    /// The argument the cursor is in, counted from 0.
    pub current: usize,
    pub all: Vec<Signature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Signature {
    /// `Long id`
    pub params: Vec<String>,
    /// The parameter the argument at the cursor is for.
    pub current: Option<usize>,
    /// The call means this one, as far as it is written.
    pub is_chosen: bool,
    /// What stands before the cursor goes with it.
    pub is_possible: bool,
}

/// A declaration, to be read without going there.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Excerpt {
    pub location: Location,
    /// With its comment, and without the indentation that all lines share.
    pub text: String,
    /// The line of the file it begins with, counted from 0.
    pub first_line: u32,
}

/// Words between the code that are not in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Hint {
    /// In UTF-16 units.
    pub offset: usize,
    pub text: String,
    pub kind: HintKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HintKind {
    /// The name of a parameter, before an argument.
    Parameter,
    /// The type of a variable that is declared with `var`.
    Type,
    /// What a call in a chain returns, at the end of its line.
    Chain,
}

const PLACEHOLDER: &str = "sampanLooksHere";
const MAX_HINTS: usize = 4000;
const MAX_EXCERPT_LINES: usize = 400;

fn is_java(at: &Cursor) -> bool {
    at.library_type.is_some() || at.path.ends_with(".java")
}

impl Project {
    /// Other uses of the name at the cursor, or the other ways out of the
    /// method or the loop that the keyword at the cursor leaves.
    pub fn occurrences(&self, at: &Cursor) -> Vec<Occurrence> {
        if !is_java(at) {
            return Vec::new();
        }
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let offset = byte_offset(&at.text, at.offset);
        let mut found = match symbol_at(&analysis, offset) {
            Some((_, symbol)) => same_symbol(&analysis, Path::new(&at.path), &symbol),
            None => ways_out(&document.tree, &document.text, offset)
                .into_iter()
                .map(|range| (range, false))
                .collect(),
        };
        found.sort_by_key(|(range, _)| range.start);
        found.dedup();
        let mut units = Units::new(&document.text);
        found
            .into_iter()
            .map(|(range, is_write)| Occurrence {
                from: units.at(range.start),
                to: units.at(range.end),
                is_write,
            })
            .collect()
    }

    /// The parameters of the call around the cursor.
    pub fn signatures(&self, at: &Cursor) -> Option<Signatures> {
        if !is_java(at) {
            return None;
        }
        let offset = byte_offset(&at.text, at.offset);
        let mut text = at.text.clone();
        if is_argument_missing(&text, offset) {
            text.insert_str(offset, PLACEHOLDER);
        }
        let snapshot = self.snapshot();
        let is_unsaved = at.library_type.is_none();
        let document = Document::new(&snapshot, Path::new(&at.path), text, is_unsaved);
        let analysis = document.analysis();
        let list = arguments_at(&document.tree, offset)?;
        let call = list.parent()?;
        let current = children_with_tokens(list)
            .filter(|c| c.kind() == "," && c.start_byte() < offset)
            .count();
        let chosen = analysis.call(call).map(|(found, _)| found);
        let same = |a: &Found, b: &Found| a.index == b.index && a.owner.decl.name == b.owner.decl.name;
        let all: Vec<Signature> = analysis
            .overloads(call, current)
            .into_iter()
            .map(|(found, is_possible)| {
                let params = found.member().params.len();
                let is_spread = found.member().flags.contains(Flags::VARARGS);
                Signature {
                    params: params_of(&analysis, &found),
                    current: match current {
                        c if c < params => Some(c),
                        _ if is_spread => Some(params - 1),
                        _ => None,
                    },
                    is_chosen: is_possible && chosen.as_ref().is_some_and(|c| same(c, &found)),
                    is_possible,
                }
            })
            .collect();
        (!all.is_empty()).then(|| Signatures {
            from: Units::new(&document.text).at(list.start_byte() + 1),
            current,
            all,
        })
    }

    /// What the name at the cursor stands for, or what implements it, as text.
    pub fn excerpts(&self, at: &Cursor, implementations: bool) -> Vec<Excerpt> {
        let locations = match implementations {
            true => self.implementations(at),
            false => self.definition(at),
        };
        let excerpt = |location: Location| -> Option<Excerpt> {
            let text = match &location.library_type {
                Some(name) => self
                    .library_text(Path::new(&location.path), name)
                    .text
                    .to_string(),
                None if location.path == at.path => at.text.clone(),
                None => decode(std::fs::read(&location.path).ok()?)?.0,
            };
            let is_java = location.library_type.is_some() || location.path.ends_with(".java");
            let offset = line_start(&text, location.span.line as usize)? + {
                let line = &text[line_start(&text, location.span.line as usize)?..];
                byte_offset(line.lines().next().unwrap_or(""), location.span.column as usize)
            };
            let range = match () {
                _ if is_java => declaration_around(&text, offset),
                _ if location.path.ends_with(".xml") => element_around(&text, offset),
                _ => None,
            };
            let (first_line, text) = whole_lines(&text, range.unwrap_or(offset..offset));
            Some(Excerpt {
                location,
                text,
                first_line,
            })
        };
        locations.into_iter().take(50).filter_map(excerpt).collect()
    }

    /// What the method around the cursor overrides, or what the class is made
    /// from.
    pub fn overridden(&self, at: &Cursor) -> Vec<Location> {
        if !is_java(at) {
            return Vec::new();
        }
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let offset = byte_offset(&at.text, at.offset);
        let mut node = document
            .tree
            .root_node()
            .descendant_for_byte_range(offset, offset);
        while let Some(here) = node {
            if here.kind() == "method_declaration" {
                let Some(name) = here.child_by_field_name("name") else {
                    break;
                };
                let found = above(&analysis, name);
                return found.iter().map(|f| self.locate_member(f)).collect();
            }
            if type_kind(here).is_some() {
                let Some(entry) = document.view.find(&analysis.enclosing_type(here)) else {
                    break;
                };
                return analysis
                    .graph
                    .supertypes(&own_type(&entry))
                    .iter()
                    .filter(|t| t.name != "java.lang.Object")
                    .filter_map(|t| document.view.find(&t.name))
                    .map(|t| self.locate_type(&t))
                    .collect();
            }
            node = here.parent();
        }
        Vec::new()
    }

    /// Everything there is to add between the code of a file.
    pub fn hints(&self, at: &Cursor) -> Vec<Hint> {
        if !is_java(at) {
            return Vec::new();
        }
        let snapshot = self.snapshot();
        let document = self.document(&snapshot, at);
        let analysis = document.analysis();
        let mut found = Hints::new();
        let mut stack = vec![document.tree.root_node()];
        while let Some(node) = stack.pop() {
            match node.kind() {
                "method_invocation"
                | "object_creation_expression"
                | "explicit_constructor_invocation"
                | "enum_constant" => {
                    name_arguments(&analysis, node, &mut found);
                    if node.kind() == "method_invocation" {
                        type_chain(&analysis, node, &mut found);
                    }
                }
                "local_variable_declaration" | "enhanced_for_statement" | "resource" => {
                    type_variables(&analysis, node, &mut found);
                }
                _ => {}
            }
            stack.extend(children(node));
        }
        found.sort_by_key(|(offset, ..)| *offset);
        found.truncate(MAX_HINTS);
        let mut units = Units::new(&document.text);
        found
            .into_iter()
            .map(|(offset, text, kind)| Hint {
                offset: units.at(offset),
                text,
                kind,
            })
            .collect()
    }
}

// ---- occurrences ---------------------------------------------------------

/// Where the file uses a symbol, and whether it gives it a value there.
fn same_symbol(analysis: &Analysis, path: &Path, symbol: &Symbol) -> Vec<(Range<usize>, bool)> {
    let path: Arc<Path> = Arc::from(path);
    let names = match symbol {
        Symbol::Package(_) => return Vec::new(),
        Symbol::Local { name, .. } | Symbol::TypeParam { name, .. } => [name.clone()].into(),
        Symbol::Type(t) => [t.decl.simple_name().to_owned()].into(),
        Symbol::Member(f) if f.member().kind == MemberKind::Constructor => [f.member().name.clone()].into(),
        Symbol::Member(f) => names_of_field(f),
    };
    let wanted = Thing::of(symbol, &path);
    let mut found = Vec::new();
    for name in &names {
        each_identifier(analysis.tree.root_node(), analysis.text, name, &mut |node| {
            // `return this;` of a labelled loop has no symbol.
            if analysis
                .symbol(node)
                .is_some_and(|s| Thing::of(&s, &path) == wanted)
            {
                found.push((node.byte_range(), is_written(node)));
            }
        });
    }
    if analysis.text.contains("/**") {
        for reference in analysis.doc_references() {
            if names.contains(&analysis.text[reference.range.clone()])
                && Thing::of(&reference.symbol, &path) == wanted
            {
                found.push((reference.range, false));
            }
        }
    }
    found
}

/// Whether a variable gets a value where it is named.
fn is_written(name: Node) -> bool {
    let Some(mut parent) = name.parent() else {
        return false;
    };
    let mut target = name;
    // `this.total = 1` writes `total`.
    if parent.kind() == "field_access" && parent.child_by_field_name("field") == Some(name) {
        let Some(above) = parent.parent() else {
            return false;
        };
        (target, parent) = (parent, above);
    }
    let is = |field: &str| parent.child_by_field_name(field) == Some(target);
    match parent.kind() {
        "assignment_expression" => is("left"),
        "update_expression" | "inferred_parameters" => true,
        "lambda_expression" => is("parameters"),
        "variable_declarator"
        | "formal_parameter"
        | "catch_formal_parameter"
        | "enhanced_for_statement"
        | "instanceof_expression"
        | "resource" => is("name"),
        "type_pattern" | "record_pattern_component" => true,
        _ => false,
    }
}

const LOOPS: [&str; 4] = [
    "for_statement",
    "enhanced_for_statement",
    "while_statement",
    "do_statement",
];

/// The keywords that lead out of the same method or loop as the one at a
/// place. A `throw` that is caught in the same method does not.
fn ways_out(tree: &Tree, text: &str, offset: usize) -> Vec<Range<usize>> {
    let root = tree.root_node();
    let keyword = [Some(offset), offset.checked_sub(1)]
        .into_iter()
        .flatten()
        .filter_map(|o| root.descendant_for_byte_range(o, o))
        .find(|n| {
            let words = [
                "return", "throw", "break", "continue", "for", "while", "do", "switch",
            ];
            words.contains(&n.kind())
        });
    let Some((keyword, statement)) = keyword.and_then(|k| Some((k, k.parent()?))) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match keyword.kind() {
        "return" | "throw" => {
            let Some(body) = body_around(statement) else {
                return out;
            };
            if keyword.kind() == "throw" && is_caught(statement, body) {
                return out;
            }
            each_statement(body, &mut |node| {
                let leaves = match node.kind() {
                    "return_statement" => true,
                    "throw_statement" => !is_caught(node, body),
                    _ => false,
                };
                if leaves {
                    out.extend(first_token(node));
                }
            });
        }
        word => {
            let target = match word {
                "break" | "continue" => target_of(statement, text),
                _ => Some(statement),
            };
            let Some(target) = target else { return out };
            out.extend(first_token(target));
            each_statement(target, &mut |node| {
                let is_jump = matches!(node.kind(), "break_statement" | "continue_statement");
                if is_jump && target_of(node, text) == Some(target) {
                    out.extend(first_token(node));
                }
            });
        }
    }
    out
}

fn first_token(node: Node) -> Option<Range<usize>> {
    children_with_tokens(node).next().map(|c| c.byte_range())
}

fn children_with_tokens<'t>(node: Node<'t>) -> impl Iterator<Item = Node<'t>> {
    (0..node.child_count()).filter_map(move |i| node.child(i))
}

/// The body of the method or lambda that a statement belongs to.
fn body_around(node: Node) -> Option<Node> {
    let mut at = node.parent();
    while let Some(here) = at {
        match here.kind() {
            "method_declaration"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "lambda_expression" => return here.child_by_field_name("body"),
            "static_initializer" | "class_body" => return None,
            _ => at = here.parent(),
        }
    }
    None
}

/// Whether a `try` with `catch` lies between a statement and the body.
fn is_caught(node: Node, body: Node) -> bool {
    let mut at = node;
    while let Some(parent) = at.parent().filter(|_| at != body) {
        let is_try = matches!(parent.kind(), "try_statement" | "try_with_resources_statement");
        if is_try
            && parent.child_by_field_name("body") == Some(at)
            && children(parent).any(|c| c.kind() == "catch_clause")
        {
            return true;
        }
        at = parent;
    }
    false
}

/// Visits what is below a node, but not what runs at another time.
fn each_statement<'t>(node: Node<'t>, visit: &mut dyn FnMut(Node<'t>)) {
    for child in children(node) {
        if !matches!(child.kind(), "lambda_expression" | "class_body") {
            visit(child);
            each_statement(child, visit);
        }
    }
}

/// The loop or `switch` that a `break` or `continue` is about.
fn target_of<'t>(jump: Node<'t>, text: &str) -> Option<Node<'t>> {
    let label = children(jump)
        .find(|c| c.kind() == "identifier")
        .map(|c| text_of(c, text));
    let is_break = jump.kind() == "break_statement";
    let mut at = jump.parent();
    while let Some(here) = at {
        let is_target = match label {
            Some(label) => {
                here.kind() == "labeled_statement" && {
                    let named = children(here).next();
                    named.is_some_and(|n| text_of(n, text) == label)
                }
            }
            None => LOOPS.contains(&here.kind()) || is_break && here.kind().starts_with("switch_"),
        };
        if is_target && label.is_some() {
            return children(here).last();
        }
        if is_target && matches!(here.kind(), "switch_block_statement_group" | "switch_block") {
            at = here.parent();
            continue;
        }
        if is_target {
            return Some(here);
        }
        if matches!(here.kind(), "lambda_expression" | "class_body") {
            return None;
        }
        at = here.parent();
    }
    None
}

// ---- calls ---------------------------------------------------------------

/// Whether an argument belongs at a place where there is none yet.
fn is_argument_missing(text: &str, offset: usize) -> bool {
    let before = text[..offset].trim_end().chars().next_back();
    let after = text[offset..].trim_start().chars().next();
    let begins = before.is_some_and(|c| "(,+-*/%=<>&|?:!".contains(c));
    begins && after.is_none_or(|c| "),;}".contains(c))
}

/// The arguments around a place, unless a block of code lies in between.
fn arguments_at(tree: &Tree, offset: usize) -> Option<Node<'_>> {
    let root = tree.root_node();
    let mut node = root.descendant_for_byte_range(offset, offset)?;
    loop {
        if node.kind() == "argument_list" {
            let is_open = node.child_count() < 2 || node.end_byte() > offset;
            if node.start_byte() < offset && is_open {
                return Some(node);
            }
        }
        if matches!(node.kind(), "block" | "class_body" | "switch_block") && node.start_byte() < offset {
            return None;
        }
        node = node.parent()?;
    }
}

/// `Long id`, or only `Long` where the name is not known.
fn params_of(analysis: &Analysis, found: &Found) -> Vec<String> {
    let m = found.member();
    let last = m.params.len().wrapping_sub(1);
    let params = m.params.iter().enumerate();
    params
        .map(|(i, p)| {
            let ty = analysis.graph.member_type(found, &p.ty);
            let ty = if is_certain(&ty) {
                ty.display()
            } else {
                p.ty.display()
            };
            let ty = match i == last && m.flags.contains(Flags::VARARGS) {
                true => format!("{}...", ty.strip_suffix("[]").unwrap_or(&ty)),
                false => ty,
            };
            match m.flags.contains(Flags::UNNAMED) {
                true => ty,
                false => format!("{ty} {}", p.name),
            }
        })
        .collect()
}

/// The methods of supertypes that the one with this name overrides, only the
/// nearest of each line.
pub(crate) fn above<'a>(analysis: &Analysis<'a>, name: Node<'a>) -> Vec<Found> {
    let Some(Symbol::Member(own)) = analysis.symbol(name) else {
        return Vec::new();
    };
    // The methods of an anonymous class stand for what they override.
    if own.member().span.offset as usize != name.start_byte() {
        return vec![own];
    }
    overridden_by(analysis, &own)
}

pub(crate) fn overridden_by(analysis: &Analysis, own: &Found) -> Vec<Found> {
    let m = own.member();
    if m.kind != MemberKind::Method || m.flags.intersects(Flags::STATIC | Flags::PRIVATE) {
        return Vec::new();
    }
    let erased = |f: &Found| -> Vec<TypeRef> {
        let params = f.member().params.iter();
        params.map(|p| analysis.graph.member_type(f, &p.ty)).collect()
    };
    let params = erased(own);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for above in analysis.graph.supertypes(&own_type(&own.owner)) {
        let same = analysis.graph.methods(&above, &m.name).into_iter().find(|f| {
            let theirs = f.member();
            theirs.params.len() == params.len()
                && !theirs.flags.intersects(Flags::STATIC | Flags::PRIVATE)
                && erased(f).iter().zip(&params).all(|(a, b)| same_erasure(a, b))
        });
        if let Some(found) = same
            && seen.insert((found.owner.decl.name.clone(), found.index))
        {
            out.push(found);
        }
    }
    out
}

// ---- hints ---------------------------------------------------------------

/// Whether all of a type is known.
fn is_certain(ty: &TypeRef) -> bool {
    !ty.is_unknown() && !ty.name.contains('@') && ty.args.iter().all(is_certain)
}

/// An argument that does not say what it is for.
fn is_unclear(node: Node, text: &str) -> bool {
    match node.kind() {
        "string_literal"
        | "character_literal"
        | "true"
        | "false"
        | "null_literal"
        | "decimal_integer_literal"
        | "hex_integer_literal"
        | "octal_integer_literal"
        | "binary_integer_literal"
        | "decimal_floating_point_literal"
        | "hex_floating_point_literal" => true,
        "unary_expression" => node
            .child_by_field_name("operand")
            .is_some_and(|o| o.kind().ends_with("_literal") && !text_of(node, text).starts_with('!')),
        _ => false,
    }
}

/// Methods whose name says enough about what they are given.
const CLEAR_STARTS: [&str; 24] = [
    "set",
    "add",
    "append",
    "print",
    "get",
    "contains",
    "equals",
    "compare",
    "index",
    "lastIndex",
    "starts",
    "ends",
    "char",
    "put",
    "of",
    "value",
    "assert",
    "with",
    "is",
    "has",
    "to",
    "from",
    "parse",
    "max",
];

/// Classes whose methods everyone knows by heart.
const KNOWN_BY_HEART: [&str; 10] = [
    "java.lang.Math",
    "java.lang.StrictMath",
    "java.util.Arrays",
    "java.util.Objects",
    "java.util.Optional",
    "java.util.Collections",
    "org.slf4j.Logger",
    "java.util.List",
    "java.util.Set",
    "java.util.Map",
];

/// Where they go in the text, in bytes.
type Hints = Vec<(usize, String, HintKind)>;

fn name_arguments<'a>(analysis: &Analysis<'a>, call: Node<'a>, found: &mut Hints) {
    let text = analysis.text;
    let args = Analysis::args(call);
    if !args.iter().any(|a| is_unclear(*a, text)) {
        return;
    }
    let Some((target, returned)) = analysis.call(call) else {
        return;
    };
    let m = target.member();
    if m.flags.contains(Flags::UNNAMED)
        || !m.accepts(args.len())
        || KNOWN_BY_HEART.contains(&target.owner.decl.name.as_str())
        || m.params.iter().all(|p| says_nothing(&p.name))
    {
        return;
    }
    if m.params.len() == 1 {
        let is_fluent = m.kind == MemberKind::Method && returned.name == target.owner.decl.name;
        let is_clear = m.kind == MemberKind::Method && CLEAR_STARTS.iter().any(|s| m.name.starts_with(s));
        let has_name = m.name.to_lowercase().contains(&m.params[0].name.to_lowercase());
        let is_thrown = m.name.ends_with("Exception") || m.name.ends_with("Error");
        if is_fluent || is_clear || has_name || is_thrown {
            return;
        }
    }
    for (arg, param) in args.iter().zip(&m.params) {
        if is_unclear(*arg, text) && !says_nothing(&param.name) {
            found.push((arg.start_byte(), format!("{}:", param.name), HintKind::Parameter));
        }
    }
}

/// `a`, `o1` and `arg0` are no help.
fn says_nothing(name: &str) -> bool {
    let word = name.trim_end_matches(|c: char| c.is_ascii_digit());
    word.len() < 2 || matches!(word, "arg" | "param" | "value" | "obj" | "str" | "var")
}

fn type_variables<'a>(analysis: &Analysis<'a>, declaration: Node<'a>, found: &mut Hints) {
    let is_var = declaration
        .child_by_field_name("type")
        .is_some_and(|t| text_of(t, analysis.text) == "var");
    if !is_var {
        return;
    }
    let (name, value) = match declaration.kind() {
        "local_variable_declaration" => {
            let Some(declarator) = declaration.child_by_field_name("declarator") else {
                return;
            };
            (
                declarator.child_by_field_name("name"),
                declarator.child_by_field_name("value"),
            )
        }
        "resource" => (
            declaration.child_by_field_name("name"),
            declaration.child_by_field_name("value"),
        ),
        _ => (declaration.child_by_field_name("name"), None),
    };
    let says_it = value.is_some_and(|v| {
        matches!(
            v.kind(),
            "object_creation_expression" | "cast_expression" | "array_creation_expression" | "class_literal"
        ) || v.kind().ends_with("_literal")
    });
    let Some(name) = name.filter(|_| !says_it) else {
        return;
    };
    if let Some(Symbol::Local { ty, .. }) = analysis.symbol(name)
        && is_certain(&ty)
    {
        found.push((name.end_byte(), format!(": {}", ty.display()), HintKind::Type));
    }
}

/// What each line of `orders.stream()⏎.map(…)⏎.toList()` gives to the next.
fn type_chain<'a>(analysis: &Analysis<'a>, top: Node<'a>, found: &mut Hints) {
    let is_inner = top
        .parent()
        .is_some_and(|p| p.kind() == "method_invocation" && p.child_by_field_name("object") == Some(top));
    if is_inner {
        return;
    }
    let text = analysis.text;
    let mut lines = Vec::new();
    let mut at = top.child_by_field_name("object");
    while let Some(link) = at.filter(|n| n.kind() == "method_invocation") {
        let rest = &text[link.end_byte()..];
        let is_last_in_line = rest.trim_start_matches([' ', '\t', '\r']).starts_with('\n');
        if is_last_in_line {
            lines.push(link);
        }
        at = link.child_by_field_name("object");
    }
    if lines.len() < 2 {
        return;
    }
    let types: Vec<(usize, TypeRef)> = lines
        .iter()
        .rev()
        .map(|link| (link.end_byte(), analysis.infer(*link)))
        .collect();
    let shown: Vec<String> = types.iter().map(|(_, t)| t.display()).collect();
    if shown.iter().collect::<HashSet<_>>().len() < 2 {
        return;
    }
    for (i, (end, ty)) in types.iter().enumerate() {
        let is_new = i == 0 || shown[i - 1] != shown[i];
        if is_new && is_certain(ty) {
            found.push((*end, shown[i].clone(), HintKind::Chain));
        }
    }
}

// ---- excerpts ------------------------------------------------------------

pub(crate) fn line_start(text: &str, line: usize) -> Option<usize> {
    match line {
        0 => Some(0),
        _ => text.match_indices('\n').nth(line - 1).map(|(i, _)| i + 1),
    }
}

/// The declaration whose name is at a place, with the comment before it.
fn declaration_around(text: &str, offset: usize) -> Option<Range<usize>> {
    let tree = syntax::parse(text);
    let mut node = tree.root_node().descendant_for_byte_range(offset, offset)?;
    loop {
        let kind = node.kind();
        if kind.ends_with("_declaration") || kind == "enum_constant" {
            break;
        }
        if matches!(
            kind,
            "formal_parameter"
                | "spread_parameter"
                | "lambda_expression"
                | "resource"
                | "enhanced_for_statement"
        ) {
            return Some(node.start_byte()..node.start_byte());
        }
        node = node.parent()?;
    }
    let comment = node.prev_sibling().filter(|c| c.kind().ends_with("comment"));
    let touches = |c: &Node| {
        let between = &text[c.end_byte()..node.start_byte()];
        between.matches('\n').count() <= 1 && {
            // `int a; // what a is` belongs to the line it is in.
            let line = text[..c.start_byte()].rfind('\n').map_or(0, |i| i + 1);
            text[line..c.start_byte()].trim().is_empty()
        }
    };
    let start = comment
        .filter(touches)
        .map_or(node.start_byte(), |c| c.start_byte());
    Some(start..node.end_byte())
}

/// The XML element around an attribute.
fn element_around(text: &str, offset: usize) -> Option<Range<usize>> {
    let start = text[..offset].rfind('<')?;
    let name: &str = text[start + 1..]
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()?;
    let head_end = offset + text[offset..].find('>')? + 1;
    if text[..head_end].ends_with("/>") {
        return Some(start..head_end);
    }
    let close = format!("</{name}>");
    let end = head_end + text[head_end..].find(&close)? + close.len();
    Some(start..end)
}

/// Whole lines, moved to the left as far as all of them can be.
fn whole_lines(text: &str, range: Range<usize>) -> (u32, String) {
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[range.end..].find('\n').map_or(text.len(), |i| range.end + i);
    let lines: Vec<&str> = text[start..end].lines().take(MAX_EXCERPT_LINES).collect();
    let indent = |l: &&str| l.len() - l.trim_start_matches([' ', '\t']).len();
    let shared = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(indent)
        .min()
        .unwrap_or(0);
    let moved: Vec<&str> = lines
        .iter()
        .map(|l| l.get(shared..).unwrap_or("").trim_end())
        .collect();
    (text[..start].matches('\n').count() as u32, moved.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with brackets around what leads out from the mark.
    fn out_of(marked: &str) -> String {
        let offset = marked.find('|').unwrap();
        let mut text = marked.replace('|', "");
        let tree = syntax::parse(&text);
        let mut found = ways_out(&tree, &text, offset);
        found.sort_by_key(|r| r.start);
        for r in found.into_iter().rev() {
            text.insert(r.end, ']');
            text.insert(r.start, '[');
        }
        text
    }

    #[test]
    fn a_return_shows_the_other_ways_out_of_the_method() {
        assert_eq!(
            out_of(
                "class A { int f(int a) { if (a > 1) ret|urn 1; try { throw new B(); } catch (B b) { throw b; } g(() -> { return 2; }); return 3; } }"
            ),
            "class A { int f(int a) { if (a > 1) [return] 1; try { throw new B(); } catch (B b) { [throw] b; } g(() -> { return 2; }); [return] 3; } }"
        );
        assert_eq!(
            out_of("class A { void f() { g(() -> { if (a) re|turn 1; return 2; }); return; } }"),
            "class A { void f() { g(() -> { if (a) [return] 1; [return] 2; }); return; } }"
        );
    }

    #[test]
    fn a_break_shows_its_loop() {
        assert_eq!(
            out_of(
                "class A { void f() { for (;;) { while (a) { if (b) break; } switch (c) { case 1: break; } if (d) con|tinue; break; } } }"
            ),
            "class A { void f() { [for] (;;) { while (a) { if (b) break; } switch (c) { case 1: break; } if (d) [continue]; [break]; } } }"
        );
        assert_eq!(
            out_of("class A { void f() { x: for (;;) { while (a) { b|reak x; } break; } } }"),
            "class A { void f() { x: [for] (;;) { while (a) { [break] x; } [break]; } } }"
        );
        assert_eq!(
            out_of("class A { void f() { for (;;) { switch (c) { case 1: br|eak; default: break; } } } }"),
            "class A { void f() { for (;;) { [switch] (c) { case 1: [break]; default: [break]; } } } }"
        );
    }

    #[test]
    fn excerpts_come_with_their_comment_and_without_their_indentation() {
        let text = "class A {\n    int x; // the x\n    /** What\n     * it does. */\n    @Deprecated\n    void f() {\n        g();\n    }\n}\n";
        let range = declaration_around(text, text.find("f()").unwrap()).unwrap();
        assert_eq!(
            whole_lines(text, range),
            (
                2,
                "/** What\n * it does. */\n@Deprecated\nvoid f() {\n    g();\n}".to_owned()
            )
        );
        let range = declaration_around(text, text.find('x').unwrap()).unwrap();
        assert_eq!(whole_lines(text, range), (1, "int x; // the x".to_owned()));
        let xml =
            "<mapper>\n  <select id=\"one\">\n    select 1\n  </select>\n  <delete id=\"two\"/>\n</mapper>";
        let range = element_around(xml, xml.find("one").unwrap()).unwrap();
        assert_eq!(
            whole_lines(xml, range).1,
            "<select id=\"one\">\n  select 1\n</select>"
        );
        let range = element_around(xml, xml.find("two").unwrap()).unwrap();
        assert_eq!(whole_lines(xml, range).1, "<delete id=\"two\"/>");
    }
}
