//! Gives a name to a part of the code, as a variable, constant, field or
//! method, and the other way round. Also puts statements around statements.

use super::code::*;
use super::generate::nothing_of;
use crate::error::{ErrorCode, HostError, Result};
use crate::nav::Document;
use crate::project::Project;
use sampan_java::decl::*;
use sampan_java::format::Style;
use sampan_java::infer::{Analysis, Symbol, Value};
use sampan_java::names;
use sampan_java::syntax::{child_of_kind, children, is_name, text_of, type_kind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::Path;
use tree_sitter::Node;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Extracted {
    Variable,
    Constant,
    Field,
    Method,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Surrounding {
    If,
    IfElse,
    While,
    TryCatch,
    TryFinally,
    Synchronized,
}

/// Either the change, or what has to be decided before.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Extraction {
    pub change: Option<CodeChange>,
    /// The expressions at the cursor, the smallest first.
    pub expressions: Vec<ExpressionChoice>,
    /// Where the same expression is, if it is there more than once.
    pub occurrences: Vec<ExpressionChoice>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExpressionChoice {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

fn is_expression(node: Node) -> bool {
    matches!(
        node.kind(),
        "identifier"
            | "this"
            | "decimal_integer_literal"
            | "hex_integer_literal"
            | "octal_integer_literal"
            | "binary_integer_literal"
            | "decimal_floating_point_literal"
            | "hex_floating_point_literal"
            | "true"
            | "false"
            | "character_literal"
            | "string_literal"
            | "class_literal"
            | "method_invocation"
            | "object_creation_expression"
            | "field_access"
            | "array_access"
            | "array_creation_expression"
            | "binary_expression"
            | "unary_expression"
            | "cast_expression"
            | "ternary_expression"
            | "instanceof_expression"
            | "parenthesized_expression"
            | "lambda_expression"
            | "method_reference"
    )
}

const BOXES: [&str; 8] = [
    "Integer",
    "Long",
    "Double",
    "Boolean",
    "Float",
    "Short",
    "Byte",
    "Character",
];

/// The type a variable for an expression has. Nothing if that is not clear.
fn type_of<'a>(analysis: &Analysis<'a>, node: Node<'a>) -> Option<TypeRef> {
    let ty = match node.kind() {
        "lambda_expression" | "method_reference" => analysis.functional_type(node)?,
        _ => match analysis.value(node)? {
            Value::Object(ty) => ty,
            _ => return None,
        },
    };
    let is_open = |t: &TypeRef| t.variable().is_some_and(|v| v.contains('@'));
    if ty.is_unknown() || is_open(&ty) || ty.args.iter().any(is_open) || ty.name == "void" {
        return None;
    }
    // What `Result.error()` gives depends on what somebody expects of it.
    if ty.args.iter().any(TypeRef::is_unknown)
        && let Some(wanted) = analysis.expected_type(node)
        && wanted.name == ty.name
        && !wanted.args.iter().any(|a| a.is_unknown() || is_open(a))
    {
        return Some(wanted);
    }
    // `new ArrayList<>()` can be what a method needs, which is not known here.
    fn has_unknown(ty: &TypeRef) -> bool {
        ty.is_unknown() || ty.args.iter().any(has_unknown)
    }
    if ty.args.iter().any(has_unknown) {
        return None;
    }
    // A `? super` in the middle comes from a type that was not worked out
    // well: `collect(Collectors.toList())` is what the code around expects.
    fn has_lower_bound(ty: &TypeRef) -> bool {
        ty.args
            .iter()
            .any(|a| matches!(a.wild, Wild::Super) || has_lower_bound(a))
    }
    if has_lower_bound(&ty) {
        let wanted = analysis.expected_type(node)?;
        let is_clear = |t: &TypeRef| !has_unknown(t) && !is_open(t) && !t.args.iter().any(is_open);
        return (wanted.name == ty.name && wanted.dims == ty.dims && is_clear(&wanted)).then_some(wanted);
    }
    // Nothing is known about what comes out of a `List<? super T>`.
    if matches!(ty.wild, Wild::Super) {
        return Some(TypeRef::new("java.lang.Object"));
    }
    Some(ty)
}

/// A name that stands for a value, not the name of something else.
fn is_value(node: Node) -> bool {
    let Some(parent) = node.parent() else { return false };
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    let is_written =
        parent.kind() == "assignment_expression" && is("left") || parent.kind() == "update_expression";
    let is_label = node.kind() == "identifier"
        && (is("name")
            || is("field")
            || is("key")
            || parent.kind() == "inferred_parameters"
            || parent.kind() == "lambda_expression" && is("parameters"));
    !is_written && !is_label && parent.kind() != "annotation" && parent.kind() != "marker_annotation"
}

fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let part = &text[range.clone()];
    let start = range.start + part.len() - part.trim_start().len();
    let end = (range.end - (part.len() - part.trim_end().len())).max(start);
    start..end
}

/// The expression that is selected, also with a semicolon behind it.
fn selected_expression<'t>(document: &'t Document, range: Range<usize>) -> Option<Node<'t>> {
    let mut range = trimmed(&document.text, range);
    while document.text[range.clone()].ends_with(';') {
        range = trimmed(&document.text, range.start..range.end - 1);
    }
    let root = document.tree.root_node();
    let node = root.named_descendant_for_byte_range(range.start, range.end)?;
    let fits = |n: &Node| n.byte_range() == range && is_expression(*n) && is_value(*n);
    // The parents can cover the same part.
    std::iter::successors(Some(node), |n| n.parent())
        .take_while(|n| n.byte_range() == range)
        .find(|n| fits(n))
}

/// Everything around the cursor that could get a name.
fn expressions_at<'d>(document: &'d Document, analysis: &Analysis<'d>, offset: usize) -> Vec<Node<'d>> {
    let root = document.tree.root_node();
    let at = |o: usize| root.descendant_for_byte_range(o, o);
    let collect = |start: Option<Node<'d>>| {
        let mut out: Vec<Node<'d>> = Vec::new();
        let mut current = start;
        while let Some(n) = current {
            let is_end = matches!(n.kind(), "block" | "class_body" | "lambda_expression")
                || n.kind().ends_with("_statement")
                || n.kind().ends_with("_declaration");
            let is_simple = matches!(n.kind(), "identifier" | "this" | "parenthesized_expression");
            let is_one = is_expression(n) && is_value(n) && !is_simple && type_of(analysis, n).is_some();
            if is_one {
                out.push(n);
            }
            if is_end {
                break;
            }
            current = n.parent();
        }
        out
    };
    let here = collect(at(offset));
    if here.is_empty() {
        collect(offset.checked_sub(1).and_then(at))
    } else {
        here
    }
}

/// The smallest parts of some code, for comparing.
fn tokens<'s>(node: Node, text: &'s str) -> Vec<&'s str> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if n.kind().ends_with("_comment") {
            continue;
        }
        let mut cursor = n.walk();
        let parts: Vec<_> = n.children(&mut cursor).collect();
        if parts.is_empty() || n.kind() == "string_literal" {
            out.push(text_of(n, text));
        } else {
            stack.extend(parts.into_iter().rev());
        }
    }
    out
}

fn identifiers<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if n.kind() == "identifier" {
            out.push(n);
        }
        stack.extend(children(n).collect::<Vec<_>>().into_iter().rev());
    }
    out
}

/// Where the variables in some code are declared. `None` for what is declared
/// in the code itself.
fn locals_of<'a>(analysis: &Analysis<'a>, node: Node<'a>) -> Vec<(Node<'a>, usize, TypeRef)> {
    identifiers(node)
        .into_iter()
        .filter_map(|n| match analysis.symbol(n)? {
            Symbol::Local { span, ty, .. } => Some((n, span.offset as usize, ty)),
            _ => None,
        })
        .collect()
}

fn is_written(node: Node) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == "update_expression"
            || p.kind() == "assignment_expression" && p.child_by_field_name("left") == Some(node)
    })
}

/// `x = 1` and not `x += 1`.
fn is_only_written(node: Node) -> bool {
    node.parent().is_some_and(|p| {
        p.kind() == "assignment_expression"
            && p.child_by_field_name("left") == Some(node)
            && p.child_by_field_name("operator").is_some_and(|o| o.kind() == "=")
    })
}

fn in_annotation(node: Node) -> bool {
    around(node, &|n| {
        matches!(n.kind(), "annotation" | "block" | "class_body" | "interface_body")
    })
    .is_some_and(|n| n.kind() == "annotation")
}

/// The member of a class that some code is in.
fn member_around(node: Node) -> Option<Node> {
    around(node, &|n| {
        n.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                "class_body" | "interface_body" | "enum_body_declarations" | "annotation_type_body"
            )
        })
    })
}

/// All places in `scope` with the same expression, in order.
fn occurrences<'d>(
    document: &Document,
    analysis: &Analysis<'d>,
    node: Node<'d>,
    scope: Node<'d>,
) -> Vec<Node<'d>> {
    let text = &document.text;
    let wanted = tokens(node, text);
    let own = locals_of(analysis, node);
    let outer = |list: &[(Node, usize, TypeRef)], of: Node| -> Vec<usize> {
        let inside = of.byte_range();
        list.iter().map(|l| l.1).filter(|o| !inside.contains(o)).collect()
    };
    let used = outer(&own, node);
    // The value may be another one by then.
    let is_changed = identifiers(scope).into_iter().filter(|n| is_written(*n)).any(|n| {
        matches!(analysis.symbol(n), Some(Symbol::Local { span, .. }) if used.contains(&(span.offset as usize)))
    });
    if is_changed {
        return vec![node];
    }
    // The same lambda can stand for different interfaces.
    let is_function = matches!(node.kind(), "lambda_expression" | "method_reference");
    let function = is_function.then(|| analysis.functional_type(node));
    let mut out = Vec::new();
    let mut stack = vec![scope];
    while let Some(n) = stack.pop() {
        if n == node
            || n.kind() == node.kind()
                && is_value(n)
                && tokens(n, text) == wanted
                && outer(&locals_of(analysis, n), n) == used
                && function
                    .as_ref()
                    .is_none_or(|f| *f == analysis.functional_type(n))
        {
            out.push(n);
        } else {
            stack.extend(children(n));
        }
    }
    out.sort_by_key(|n| n.start_byte());
    out
}

/// Where a new statement goes that some code needs.
enum Anchor<'t> {
    Before(Node<'t>),
    /// The only statement of an `if` or a loop without braces.
    Braces(Node<'t>),
    /// `x -> value`
    Lambda(Node<'t>),
}

fn anchor<'t>(places: &[Node<'t>]) -> Option<Anchor<'t>> {
    let (first, last) = (places.first()?, places.last()?);
    let mut inner = *first;
    while let Some(parent) = inner.parent() {
        let holds_all = inner.end_byte() >= last.end_byte();
        let is = |field: &str| parent.child_by_field_name(field) == Some(inner);
        match parent.kind() {
            "block" | "constructor_body" | "switch_block_statement_group" => {
                if parent.end_byte() >= last.end_byte() {
                    let is_fixed = matches!(inner.kind(), "explicit_constructor_invocation" | "switch_label");
                    return (!is_fixed).then_some(Anchor::Before(inner));
                }
            }
            "if_statement" if (is("consequence") || is("alternative")) && holds_all => {
                return Some(Anchor::Braces(inner));
            }
            "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement" => {
                if is("body") && holds_all {
                    return Some(Anchor::Braces(inner));
                }
                // These are evaluated again and again.
                if is("condition") || is("update") {
                    return None;
                }
            }
            "lambda_expression" if is("body") && holds_all => return Some(Anchor::Lambda(inner)),
            // Only one of the cases is evaluated, and it may have to yield.
            "switch_rule" | "class_body" | "interface_body" | "enum_body" | "resource_specification" => {
                return None;
            }
            _ => {}
        }
        inner = parent;
    }
    None
}

impl<'d> Draft<'d> {
    /// Writes a statement where it is executed before all of `places`, which
    /// get replaced. With `None` the statement takes the place of the only one.
    fn add_statement(&mut self, statement: &str, places: &[Node<'d>], instead: &str) -> Option<()> {
        let anchor = anchor(places)?;
        if let Anchor::Before(s) = anchor
            && let [only] = places
            && s.kind() == "expression_statement"
            && only.parent() == Some(s)
        {
            self.replace(s.byte_range(), statement);
            return Some(());
        }
        let replaced: Vec<_> = places.iter().map(|p| (p.byte_range(), instead)).collect();
        match anchor {
            Anchor::Before(s) => {
                let blank = self.style.blank(self.indent_at(s.start_byte()));
                self.insert(s.start_byte(), format!("{statement}\n{blank}"));
                for (range, text) in replaced {
                    self.replace(range, text);
                }
            }
            Anchor::Braces(s) | Anchor::Lambda(s) => {
                let holder = s.parent()?;
                let indent = self.indent_at(holder.start_byte());
                let (blank, inner) = (
                    self.style.blank(indent),
                    self.style.blank(indent + self.style.indent),
                );
                let (mut before, mut after) = ("", "");
                if let Anchor::Lambda(_) = anchor {
                    let method = self.analysis.functional_type(holder);
                    let method = method.and_then(|t| self.analysis.graph.functional_method(&t))?;
                    before = if method.member().ty.name == "void" {
                        ""
                    } else {
                        "return "
                    };
                    after = ";";
                }
                // `() -> order.save()` has no use for the result.
                if before.is_empty() && matches!(anchor, Anchor::Lambda(_)) && places.contains(&s) {
                    self.replace(s.byte_range(), format!("{{\n{inner}{statement}\n{blank}}}"));
                    return Some(());
                }
                // What is between the header and the statement goes.
                let head = self.document.text[..s.start_byte()].trim_end().len();
                self.replace(
                    head..s.start_byte(),
                    format!(" {{\n{inner}{statement}\n{inner}{before}"),
                );
                for (range, text) in replaced {
                    self.replace(range, text);
                }
                self.insert(s.end_byte(), format!("{after}\n{blank}}}"));
            }
        }
        Some(())
    }

    /// Names for what an expression gives, best first.
    fn names_for(&self, node: Node<'d>, ty: &TypeRef) -> Vec<String> {
        let mut out = names::for_expression(node, &self.document.text);
        // `setLimit(10)` says that it is a limit.
        if let Some(list) = node.parent().filter(|p| p.kind() == "argument_list")
            && let Some(position) = children(list).filter(|a| !a.is_extra()).position(|a| a == node)
            && let Some((found, _)) = list.parent().and_then(|c| self.analysis.call(c))
            && let Some(param) = found.member().params.get(position)
        {
            let is_made_up = param.name.len() < 3 || param.name.ends_with(|c: char| c.is_ascii_digit());
            if !is_made_up {
                out.push(param.name.clone());
            }
        }
        out.extend(names::for_type(ty));
        out.push("value".to_owned());
        out.retain(|n| is_name(n));
        out
    }

    fn value_text(&self, node: Node) -> &'d str {
        text_of(node, &self.document.text)
    }
}

/// Declares a variable for an expression and uses it in all places.
pub fn variable<'d>(
    document: &'d Document<'d>,
    analysis: &'d Analysis<'d>,
    style: Style,
    places: &[Node<'d>],
) -> Option<CodeChange> {
    let node = *places.first()?;
    let ty = type_of(analysis, node)?;
    let mut draft = Draft::new(document, analysis, style);
    let member = member_around(node)?;
    let taken = words_in(member, &document.text);
    let names = draft.names_for(node, &ty);
    let name = names::free(names.first()?, |n| taken.contains(n));
    let shown = draft.type_name(&ty, node);
    // `byte[] b = {1}` takes an int only if it is a constant.
    let is_int = ty.name == "int" && ty.dims == 0;
    let modifier = match is_int && places.iter().any(|p| narrows(analysis, *p)) {
        true => "final ",
        false => "",
    };
    let statement = format!(
        "{modifier}{shown} {} = {};",
        marked(&name),
        draft.value_text(node)
    );
    draft.add_statement(&statement, places, &marked(&name))?;
    Some(draft.finish())
}

/// Whether a place wants a `byte`, `short` or `char`, which an `int` can only
/// be if it is a constant.
fn narrows(analysis: &Analysis, place: Node) -> bool {
    let is_small = |name: &str| matches!(name, "byte" | "short" | "char");
    let mut outer = place;
    while let Some(p) = outer.parent().filter(|p| p.kind() == "array_initializer") {
        outer = p;
    }
    if outer == place {
        return analysis
            .expected_type(place)
            .is_some_and(|t| t.dims == 0 && is_small(&t.name));
    }
    // In `{1, 2}` the type of the array counts.
    let ty = outer.parent().and_then(|h| match h.kind() {
        "array_creation_expression" => h.child_by_field_name("type"),
        "variable_declarator" => h.parent().and_then(|d| d.child_by_field_name("type")),
        _ => None,
    });
    let element = ty.map(|t| match t.kind() {
        "array_type" => t.child_by_field_name("element").unwrap_or(t),
        _ => t,
    });
    element.is_some_and(|e| is_small(text_of(e, analysis.text)))
}

/// Whether an expression is the same for all objects of a class and at all
/// times, so that it can stand outside of its method.
fn is_free(analysis: &Analysis, node: Node) -> bool {
    let inside = node.byte_range();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if matches!(n.kind(), "this" | "super") {
            return false;
        }
        // Type parameters belong to an object as well.
        let is_param = |n: Node| analysis.type_param(text_of(n, analysis.text), n).is_some();
        if n.kind() == "type_identifier" && is_param(n) {
            return false;
        }
        if n.kind() == "identifier" {
            let is_qualified = n.prev_sibling().is_some_and(|p| matches!(p.kind(), "." | "::"));
            let is_fine = match analysis
                .tree
                .root_node()
                .descendant_for_byte_range(n.start_byte(), n.end_byte())
            {
                _ if is_qualified => true,
                Some(own) => match analysis.symbol(own) {
                    Some(Symbol::Local { span, .. }) => inside.contains(&(span.offset as usize)),
                    Some(Symbol::Member(f)) => {
                        f.member().is_static() || f.member().kind == MemberKind::EnumConstant
                    }
                    Some(_) => true,
                    None => false,
                },
                None => false,
            };
            if !is_fine {
                return false;
            }
        }
        stack.extend(children(n));
    }
    true
}

fn has_variable(ty: &TypeRef) -> bool {
    ty.variable().is_some() || ty.args.iter().any(has_variable)
}

fn variables_are_known(analysis: &Analysis, ty: &TypeRef, at: Node) -> bool {
    ty.variable().is_none_or(|v| analysis.type_param(v, at).is_some())
        && ty.args.iter().all(|a| variables_are_known(analysis, a, at))
}

/// `maxCount` to `MAX_COUNT`.
fn constant_name(name: &str) -> String {
    let words: Vec<_> = names::words(name).iter().map(|w| w.to_uppercase()).collect();
    words.join("_")
}

/// The class that a constant goes to: inner classes cannot have any.
fn class_for_constants(node: Node) -> Option<Node> {
    let mut body = class_around(node)?;
    loop {
        let holder = body.parent()?;
        let outer = class_around(holder);
        let is_inner = outer.is_some_and(|o| o.kind() != "interface_body");
        let is_static = matches!(
            holder.kind(),
            "interface_declaration" | "enum_declaration" | "record_declaration"
        ) || has_modifier(holder, "static");
        if type_kind(holder).is_some() && (!is_inner || is_static) {
            return Some(body);
        }
        body = outer?;
    }
}

fn members_named(analysis: &Analysis, body: Node, text: &str) -> HashSet<String> {
    let mut taken = words_in(body, text);
    if let Some(ty) = type_of_body(analysis, body) {
        taken.extend(
            analysis
                .graph
                .members(&ty)
                .iter()
                .map(|m| m.member().name.clone()),
        );
    }
    taken
}

/// Everything around a problem with what was selected.
fn refuse(code: ErrorCode, why: impl Into<String>) -> HostError {
    HostError::new(code, why)
}

struct Extractor<'d> {
    document: &'d Document<'d>,
    analysis: &'d Analysis<'d>,
    style: Style,
    /// Whether all equal expressions are meant, if that has been decided.
    all: Option<bool>,
}

/// What happens to a variable, seen from the code that gets its own method.
#[derive(Default)]
struct Variable<'d> {
    name: String,
    ty: TypeRef,
    /// The first place where it is mentioned inside, in order.
    uses: Vec<Node<'d>>,
}

fn nothing() -> HostError {
    refuse(
        ErrorCode::NoExpression,
        "there is no expression that could get a name",
    )
}

impl From<CodeChange> for Extraction {
    fn from(change: CodeChange) -> Self {
        Extraction {
            change: Some(change),
            ..Default::default()
        }
    }
}

impl<'d> Extractor<'d> {
    fn draft(&self) -> Draft<'d> {
        Draft::new(self.document, self.analysis, self.style)
    }

    fn text(&self, node: Node) -> &'d str {
        text_of(node, &self.document.text)
    }

    /// An expression as the editor counts: in UTF-16 units.
    fn choice(&self, node: Node) -> ExpressionChoice {
        let units = |end: usize| self.document.text[..end].encode_utf16().count();
        ExpressionChoice {
            from: units(node.start_byte()),
            to: units(node.end_byte()),
            text: self.text(node).split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }

    /// The places that are replaced, or else the question how many it shall be.
    fn places(&self, node: Node<'d>, scope: Node<'d>) -> std::result::Result<Vec<Node<'d>>, Box<Extraction>> {
        if self.all == Some(false) {
            return Ok(vec![node]);
        }
        let mut found = occurrences(self.document, self.analysis, node, scope);
        // `Result.error("x")` is something else where another type is expected.
        let ty = type_of(self.analysis, node);
        found.retain(|n| *n == node || type_of(self.analysis, *n) == ty);
        if self.all.is_none() && found.len() > 1 {
            return Err(Box::new(Extraction {
                occurrences: found.iter().map(|n| self.choice(*n)).collect(),
                ..Default::default()
            }));
        }
        Ok(found)
    }

    fn type_of(&self, node: Node<'d>) -> Result<TypeRef> {
        type_of(self.analysis, node).ok_or_else(|| refuse(ErrorCode::UnclearType, "the type is not known"))
    }

    fn variable(&self, node: Node<'d>) -> Result<Extraction> {
        self.type_of(node)?;
        let no_place = || refuse(ErrorCode::NoPlace, "no statement can stand before this");
        anchor(&[node]).ok_or_else(no_place)?;
        let places = match self.places(node, member_around(node).ok_or_else(no_place)?) {
            Ok(places) => places,
            Err(question) => return Ok(*question),
        };
        let change = variable(self.document, self.analysis, self.style, &places);
        Ok(change.ok_or_else(no_place)?.into())
    }

    fn constant(&self, node: Node<'d>) -> Result<Extraction> {
        let ty = self.type_of(node)?;
        if in_annotation(node) && !ty.is_primitive() && ty.name != "java.lang.String" {
            return Err(nothing());
        }
        let can_fail = !self.analysis.thrown_in(node).is_empty();
        if !is_free(self.analysis, node) || has_variable(&ty) || can_fail {
            return Err(refuse(ErrorCode::NotConstant, "the value is not always the same"));
        }
        let body = class_for_constants(node).ok_or_else(nothing)?;
        let places = match self.places(node, body) {
            Ok(places) => places,
            Err(question) => return Ok(*question),
        };
        let mut draft = self.draft();
        let taken = members_named(self.analysis, body, &self.document.text);
        let name = constant_name(&draft.names_for(node, &ty)[0]);
        let name = names::free(&name, |n| taken.contains(n));
        let shown = draft.type_name(&ty, body);
        let modifiers = match body.kind() {
            "interface_body" => "",
            _ => "private static final ",
        };
        let code = format!("{modifiers}{shown} {} = {};", marked(&name), self.text(node));
        self.declare(&mut draft, body, &code, &places, true);
        for p in &places {
            draft.replace(p.byte_range(), marked(&name));
        }
        Ok(draft.finish().into())
    }

    fn field(&self, node: Node<'d>) -> Result<Extraction> {
        if in_annotation(node) {
            return Err(nothing());
        }
        let ty = self.type_of(node)?;
        let is_class = |b: &Node| matches!(b.kind(), "class_body" | "enum_body");
        let body = class_around(node).filter(is_class).ok_or_else(nothing)?;
        // A value that depends on nothing is there from the start. Others are
        // set where they were.
        let can_fail = !self.analysis.thrown_in(node).is_empty();
        let is_free = is_free(self.analysis, node) && !has_variable(&ty) && !can_fail;
        let scope = if is_free { Some(body) } else { member_around(node) };
        let places = match self.places(node, scope.ok_or_else(nothing)?) {
            Ok(places) => places,
            Err(question) => return Ok(*question),
        };
        let mut draft = self.draft();
        let taken = members_named(self.analysis, body, &self.document.text);
        let name = names::free(&draft.names_for(node, &ty)[0], |n| taken.contains(n));
        let shown = draft.type_name(&ty, body);
        let is_static = places.iter().any(|p| is_static_context(*p));
        // Type parameters of a method or of an object mean nothing there.
        if has_variable(&ty) && (is_static || !variables_are_known(self.analysis, &ty, body)) {
            return Err(refuse(ErrorCode::UnclearType, "the type has parameters"));
        }
        let modifier = if is_static { "static " } else { "" };
        if is_free {
            let code = format!(
                "private {modifier}final {shown} {} = {};",
                marked(&name),
                self.text(node)
            );
            self.declare(&mut draft, body, &code, &places, false);
            for p in &places {
                draft.replace(p.byte_range(), marked(&name));
            }
        } else {
            let code = format!("private {modifier}{shown} {};", marked(&name));
            draft.add_field(body, &code, false);
            let set = format!("{} = {};", marked(&name), self.text(node));
            draft
                .add_statement(&set, &places, &marked(&name))
                .ok_or_else(|| refuse(ErrorCode::NoPlace, "no statement can stand before this"))?;
        }
        Ok(draft.finish().into())
    }

    /// A field has to stand before the first one that uses it.
    fn declare(
        &self,
        draft: &mut Draft<'d>,
        body: Node<'d>,
        code: &str,
        places: &[Node<'d>],
        constant: bool,
    ) {
        let user = members_in(body).into_iter().find(|m| {
            matches!(m.kind(), "field_declaration" | "constant_declaration")
                && places.iter().any(|p| m.byte_range().contains(&p.start_byte()))
        });
        match user {
            Some(field) => {
                let blank = self.style.blank(draft.indent_at(field.start_byte()));
                draft.insert(field.start_byte(), format!("{code}\n{blank}"));
            }
            None => draft.add_field(body, code, constant),
        }
    }

    // ---- methods -----------------------------------------------------------

    /// The statements that are selected, also if only a part of them is. With
    /// an empty selection it is the one at the cursor.
    fn statements(&self, range: Range<usize>) -> Option<Vec<Node<'d>>> {
        let range = trimmed(&self.document.text, range);
        let root = self.document.tree.root_node();
        let node = root.descendant_for_byte_range(range.start, range.end)?;
        let is_block = |n: &Node| {
            matches!(
                n.kind(),
                "block" | "constructor_body" | "switch_block_statement_group"
            )
        };
        // Braces that are selected belong to a statement themselves.
        let is_inside = |n: &Node| n.start_byte() < range.start || range.is_empty();
        let block = around(node, &|n| is_block(n) && is_inside(n) || type_kind(*n).is_some())?;
        if !is_block(&block) {
            return None;
        }
        let covers = |n: &Node| match range.is_empty() {
            true => n.start_byte() <= range.start && range.start <= n.end_byte(),
            false => n.start_byte() < range.end && range.start < n.end_byte(),
        };
        let mut found: Vec<_> = children(block)
            .filter(|n| n.kind() != "switch_label" && covers(n))
            .collect();
        if range.is_empty() {
            found.truncate(1);
        }
        let is_comment = |n: &Node| n.kind().ends_with("_comment");
        let is_fixed = |n: &Node| n.kind() == "explicit_constructor_invocation";
        (found.iter().any(|n| !is_comment(n)) && !found.iter().any(is_fixed)).then_some(found)
    }

    /// Variables by where they are declared.
    fn variables(&self, scope: Node<'d>) -> BTreeMap<usize, Variable<'d>> {
        let mut out: BTreeMap<usize, Variable> = BTreeMap::new();
        for n in identifiers(scope) {
            if let Some(Symbol::Local { name, span, ty }) = self.analysis.symbol(n) {
                let v = out.entry(span.offset as usize).or_insert_with(|| Variable {
                    name,
                    ty,
                    uses: Vec::new(),
                });
                if n.start_byte() != span.offset as usize {
                    v.uses.push(n);
                }
            }
        }
        out
    }

    /// The type of a variable the way it was written, or as it was inferred.
    fn declared(&self, draft: &mut Draft<'d>, offset: usize, v: &Variable<'d>, at: Node) -> Result<String> {
        let root = self.document.tree.root_node();
        let name = root.descendant_for_byte_range(offset, offset + v.name.len());
        let written = name.and_then(|n| n.parent()).and_then(|p| match p.kind() {
            "variable_declarator" if p.child_by_field_name("dimensions").is_none() => {
                p.parent()?.child_by_field_name("type")
            }
            "formal_parameter" | "enhanced_for_statement"
                if p.child_by_field_name("dimensions").is_none() =>
            {
                p.child_by_field_name("type")
            }
            _ => None,
        });
        if let Some(ty) = written.map(|t| self.text(t)).filter(|t| *t != "var") {
            return Ok(ty.to_owned());
        }
        if v.ty.is_unknown() || v.ty.variable().is_some_and(|n| n.contains('@')) {
            return Err(refuse(
                ErrorCode::UnclearType,
                "the type of a variable is not known",
            ));
        }
        Ok(draft.type_name(&v.ty, at))
    }

    fn method(&self, selected: &[Node<'d>], is_value: bool) -> Result<Extraction> {
        let (Some(first), Some(last)) = (selected.first().copied(), selected.last().copied()) else {
            return Err(nothing());
        };
        if in_annotation(first) {
            return Err(nothing());
        }
        let range = first.start_byte()..last.end_byte();
        let member = member_around(first).ok_or_else(nothing)?;
        let body = class_around(member.parent().unwrap_or(member)).ok_or_else(nothing)?;
        let is_inside = |n: &Node| range.contains(&n.start_byte());
        let mut draft = self.draft();

        let returns = self.jumps(selected, &range)?;
        let sets_final = selected.iter().flat_map(|s| identifiers(*s)).any(|n| {
            let target = match n.parent() {
                Some(p) if p.kind() == "field_access" && p.child_by_field_name("field") == Some(n) => p,
                _ => n,
            };
            is_written(target)
                && matches!(self.analysis.symbol(n), Some(Symbol::Member(f)) if f.member().flags.contains(Flags::FINAL))
        });
        if sets_final {
            return Err(refuse(ErrorCode::SetsFinal, "a final field gets its value here"));
        }
        // The code around a loop runs before it again.
        let in_loop = around(first.parent().unwrap_or(first), &|n| {
            matches!(
                n.kind(),
                "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement"
            ) || n == &member
        });
        let in_loop = in_loop.filter(|l| *l != member);

        let mut params = Vec::new();
        let mut args = Vec::new();
        let mut inner = Vec::new();
        // The variable the rest of the code goes on with.
        let mut result: Option<(usize, &Variable, bool)> = None;
        let variables = self.variables(member);
        for (offset, v) in &variables {
            let inside: Vec<_> = v.uses.iter().filter(|u| is_inside(u)).collect();
            let is_own = range.contains(offset);
            let is_changed = inside.iter().any(|u| is_written(**u));
            let goes_round = in_loop.is_some_and(|l| !l.byte_range().contains(offset));
            let is_needed = v.uses.iter().any(|u| u.start_byte() >= range.end)
                || goes_round
                    && v.uses
                        .iter()
                        .any(|u| in_loop.is_some_and(|l| l.byte_range().contains(&u.start_byte())));
            if is_own {
                // Those of inner blocks cannot be seen from outside.
                if v.uses.iter().any(|u| u.start_byte() >= range.end) {
                    if result.is_some() {
                        return Err(refuse(
                            ErrorCode::SeveralResults,
                            "several variables are needed later",
                        ));
                    }
                    result = Some((*offset, v, true));
                }
                continue;
            }
            if inside.is_empty() {
                continue;
            }
            let root = self.document.tree.root_node();
            let declarator = root
                .descendant_for_byte_range(*offset, offset + v.name.len())
                .and_then(|n| n.parent());
            let has_value = declarator.is_none_or(|d| {
                d.kind() != "variable_declarator" || d.child_by_field_name("value").is_some()
            }) || v
                .uses
                .iter()
                .any(|u| u.start_byte() < range.start && is_written(*u))
                || goes_round;
            let ty = self.declared(&mut draft, *offset, v, body)?;
            // The first thing that happens to it is that it gets a new value.
            let is_set = selected.iter().any(|s| {
                let of = |u: &&&Node| s.byte_range().contains(&u.start_byte());
                let set = inside[0].parent().and_then(|a| a.parent());
                is_only_written(*inside[0]) && set == Some(*s) && inside.iter().filter(of).count() == 1
            });
            if has_value && !is_set || !has_value && !is_only_written(*inside[0]) {
                params.push(format!("{ty} {}", v.name));
                args.push(v.name.clone());
            } else {
                inner.push(format!("{ty} {};", v.name));
            }
            if is_changed && is_needed {
                if result.is_some() || is_value {
                    return Err(refuse(
                        ErrorCode::SeveralResults,
                        "several variables are needed later",
                    ));
                }
                result = Some((*offset, v, false));
            }
        }
        if returns.is_some() && result.is_some() {
            return Err(refuse(
                ErrorCode::SeveralResults,
                "there is a result besides the returned one",
            ));
        }

        // What it gives, and how its name begins.
        let mut name = "extracted".to_owned();
        let ty = if is_value {
            let is_statement = first.parent().is_some_and(|p| p.kind() == "expression_statement");
            let ty = type_of(self.analysis, first);
            match ty {
                Some(ty) => {
                    let of = draft.names_for(first, &ty)[0].clone();
                    if of != "value" {
                        name = format!("get{}", names::capital(&of));
                    }
                    draft.type_name(&ty, body)
                }
                None if is_statement => "void".to_owned(),
                None => return Err(refuse(ErrorCode::UnclearType, "the type is not known")),
            }
        } else if let Some((offset, v, _)) = result {
            name = format!("get{}", names::capital(&v.name));
            self.declared(&mut draft, offset, v, body)?
        } else if let Some(ty) = &returns {
            match ty {
                Some(Returned::Written(ty)) => ty.clone(),
                // The import comes with this draft.
                Some(Returned::Type(ty)) => draft.type_name(ty, body),
                None => return Err(refuse(ErrorCode::UnclearType, "the type is not known")),
            }
        } else {
            "void".to_owned()
        };

        let mut thrown: Vec<TypeRef> = Vec::new();
        for t in selected.iter().flat_map(|s| self.analysis.thrown_in(*s)) {
            if !thrown.iter().any(|o| o.name == t.name) {
                thrown.push(t);
            }
        }
        let thrown = self.analysis.widest(&thrown);
        let thrown: Vec<_> = thrown.iter().map(|t| draft.type_name(t, body)).collect();
        let throws = match thrown.is_empty() {
            true => String::new(),
            false => format!(" throws {}", thrown.join(", ")),
        };

        // Type parameters of the method it comes from.
        let code = &self.document.text[range.clone()];
        let mentioned = format!("{ty} {} {code}", params.join(" "));
        let is_mentioned = |name: &str| {
            mentioned
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|w| w == name)
        };
        let list = child_of_kind(member, "type_parameters")
            .into_iter()
            .flat_map(children);
        let type_params: Vec<_> = list
            .filter(|p| children(*p).next().is_some_and(|n| is_mentioned(self.text(n))))
            .map(|p| self.text(p))
            .collect();
        let type_params = match type_params.is_empty() {
            true => String::new(),
            false => format!("<{}> ", type_params.join(", ")),
        };

        let is_static = is_static_context(first);
        let modifiers = match (body.kind(), is_static) {
            // Before Java 9 an interface had no private methods.
            ("interface_body", false) => "default ",
            ("interface_body", true) => "static ",
            (_, false) => "private ",
            (_, true) => "private static ",
        };
        let methods = type_of_body(self.analysis, body).map(|t| self.analysis.graph.members(&t));
        let methods = methods.unwrap_or_default();
        let name = names::free(&name, |n| methods.iter().any(|m| m.member().name == n));

        let place = draft.place_after(body, Some(member));
        let indent = place.indent + self.style.indent;
        let (blank, inner_blank) = (self.style.blank(place.indent), self.style.blank(indent));
        let from = draft.indent_at(first.start_byte());
        let mut lines: Vec<String> = inner.iter().map(|l| format!("{inner_blank}{l}")).collect();
        // `T x = value;` at the end needs no variable any more.
        let declarator = result.filter(|r| r.2).and_then(|(offset, ..)| {
            let only: Vec<_> = children(last)
                .filter(|c| c.kind() == "variable_declarator")
                .collect();
            match only.as_slice() {
                [d] if last.kind() == "local_variable_declaration" && d.byte_range().contains(&offset) => {
                    Some(*d)
                }
                _ => None,
            }
        });
        let value = declarator
            .and_then(|d| d.child_by_field_name("value"))
            .filter(|v| v.kind() != "array_initializer");
        let moved = |code: &str| draft.moved(code, from, indent);
        if is_value {
            let keyword = if ty == "void" { "" } else { "return " };
            lines.push(format!("{inner_blank}{keyword}{};", moved(self.text(first))));
        } else if let Some(value) = value {
            let before = self.document.text[range.start..last.start_byte()].trim_end();
            if !before.is_empty() {
                lines.push(format!("{inner_blank}{}", moved(before)));
            }
            lines.push(format!("{inner_blank}return {};", moved(self.text(value))));
        } else {
            lines.push(format!("{inner_blank}{}", moved(code)));
            if let Some((_, v, _)) = result {
                lines.push(format!("{inner_blank}return {};", v.name));
            }
        }
        let method = format!(
            "{blank}{modifiers}{type_params}{ty} {}({}){throws} {{\n{}\n{blank}}}",
            marked(&name),
            params.join(", "),
            lines.join("\n")
        );
        let call = format!("{}({})", marked(&name), args.join(", "));
        let call = match result {
            _ if is_value => call,
            Some((offset, v, true)) => {
                let shown = self.declared(&mut draft, offset, v, body)?;
                format!("{shown} {} = {call};", v.name)
            }
            Some((_, v, false)) => format!("{} = {call};", v.name),
            None if returns.is_some() && ty != "void" => format!("return {call};"),
            // At the end of the method it does not matter.
            None if returns.is_some() && !self.is_last(last, member) => {
                let blank = self.style.blank(from);
                format!("{call};\n{blank}return;")
            }
            None => format!("{call};"),
        };
        draft.replace(range, call);
        draft.add_lines(body, &place, &method);
        Ok(draft.finish().into())
    }

    /// Whether a statement is the last thing a method does.
    fn is_last(&self, statement: Node<'d>, member: Node<'d>) -> bool {
        let block = statement.parent();
        block.is_some_and(|b| b.parent() == Some(member))
            && statement
                .next_named_sibling()
                .is_none_or(|n| n.kind().ends_with("_comment"))
    }

    /// Looks for `return`, `break` and the like that lead out of the code. If
    /// it always returns, this gives the type that is returned, if known.
    fn jumps(&self, selected: &[Node<'d>], range: &Range<usize>) -> Result<Option<Option<Returned>>> {
        let out = || refuse(ErrorCode::JumpsOut, "the code can be left in the middle");
        let mut returns = false;
        let mut stack = selected.to_vec();
        while let Some(n) = stack.pop() {
            let is_outside = |target: Option<Node>| target.is_none_or(|t| t.start_byte() < range.start);
            match n.kind() {
                "lambda_expression" | "class_body" => continue,
                "return_statement" => returns = true,
                "yield_statement" => {
                    if is_outside(around(n, &|t| t.kind() == "switch_expression")) {
                        return Err(out());
                    }
                }
                "break_statement" | "continue_statement" => {
                    let label = children(n)
                        .find(|c| c.kind() == "identifier")
                        .map(|c| self.text(c));
                    let is_break = n.kind() == "break_statement";
                    let target = around(n, &|t| match (t.kind(), label) {
                        ("labeled_statement", Some(l)) => {
                            children(*t).next().is_some_and(|c| self.text(c) == l)
                        }
                        (_, Some(_)) => false,
                        ("switch_expression", None) => is_break,
                        (
                            "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement",
                            None,
                        ) => true,
                        _ => false,
                    });
                    if is_outside(target) {
                        return Err(out());
                    }
                }
                _ => {}
            }
            stack.extend(children(n));
        }
        // If it only throws, the compiler has to see that nothing follows.
        let ends = selected.last().is_some_and(|l| never_goes_on(*l));
        if !returns && !ends {
            return Ok(None);
        }
        if !ends {
            return Err(out());
        }
        let holder = around(selected[0], &|n| {
            is_callable(*n) || n.kind() == "lambda_expression"
        });
        Ok(Some(match holder {
            Some(h) if h.kind() == "lambda_expression" => {
                let method = self
                    .analysis
                    .functional_type(h)
                    .and_then(|t| self.analysis.graph.functional_method(&t));
                let ty = method.map(|m| self.analysis.graph.member_type(&m, &m.member().ty));
                let is_clear = |t: &TypeRef| !t.is_unknown() && t.variable().is_none_or(|v| !v.contains('@'));
                ty.filter(is_clear).map(Returned::Type)
            }
            Some(h) => match h.child_by_field_name("type") {
                Some(ty) => Some(Returned::Written(self.text(ty).to_owned())),
                None => Some(Returned::Written("void".to_owned())),
            },
            None => None,
        }))
    }

    // ---- the other way round -------------------------------------------------

    /// Puts the value of a variable wherever the variable is used.
    fn inline(&self, offset: usize) -> Result<CodeChange> {
        let no_name = || refuse(ErrorCode::NoName, "there is no variable here");
        let name = self.analysis.identifier_at(offset).ok_or_else(no_name)?;
        let Some(Symbol::Local {
            span, name: shown, ..
        }) = self.analysis.symbol(name)
        else {
            return Err(no_name());
        };
        let root = self.document.tree.root_node();
        let start = span.offset as usize;
        let declarator = root
            .descendant_for_byte_range(start, start + shown.len())
            .and_then(|n| n.parent())
            .filter(|p| p.kind() == "variable_declarator")
            .ok_or_else(no_name)?;
        let declaration = declarator.parent().ok_or_else(no_name)?;
        let value = declarator.child_by_field_name("value").ok_or_else(no_name)?;
        let is_single = children(declaration)
            .filter(|c| c.kind() == "variable_declarator")
            .count()
            == 1;
        let block = declaration
            .parent()
            .filter(|_| declaration.kind() == "local_variable_declaration");
        let block = block
            .filter(|b| b.kind() != "for_statement" && is_single)
            .ok_or_else(no_name)?;
        if value.kind() == "array_initializer" {
            return Err(refuse(ErrorCode::NoExpression, "the value cannot stand alone"));
        }

        let member = member_around(declaration).ok_or_else(no_name)?;
        let variables = self.variables(member);
        let uses = variables.get(&start).map(|v| v.uses.clone()).unwrap_or_default();
        if uses.iter().any(|u| is_written(*u)) {
            return Err(refuse(ErrorCode::Reassigned, shown));
        }
        // What the value is made of may be something else by then.
        for (_, o, _) in locals_of(self.analysis, value) {
            let parts = variables.get(&o).filter(|_| !value.byte_range().contains(&o));
            let changed = parts.filter(|v| {
                v.uses
                    .iter()
                    .any(|u| is_written(*u) && u.start_byte() > value.end_byte())
            });
            if let Some(v) = changed {
                return Err(refuse(ErrorCode::Reassigned, v.name.clone()));
            }
        }
        if uses.len() > 1 && value.kind().ends_with("_creation_expression") {
            return Err(refuse(ErrorCode::SeveralObjects, shown));
        }
        let is_function = matches!(value.kind(), "lambda_expression" | "method_reference");
        let is_receiver = |u: &Node| {
            u.parent().is_some_and(|p| {
                p.child_by_field_name("object") == Some(*u)
                    || p.child_by_field_name("array") == Some(*u)
                    || p.kind() == "method_reference"
            })
        };
        if is_function && uses.iter().any(is_receiver) {
            return Err(refuse(
                ErrorCode::NoExpression,
                "a lambda cannot be called by itself",
            ));
        }

        let mut draft = self.draft();
        let text = &self.document.text;
        let code = self.text(value);
        let is_compound = matches!(
            value.kind(),
            "binary_expression"
                | "ternary_expression"
                | "cast_expression"
                | "lambda_expression"
                | "assignment_expression"
                | "instanceof_expression"
                | "unary_expression"
                | "switch_expression"
                | "array_creation_expression"
        );
        for u in &uses {
            let parent = u.parent();
            let stands_alone = parent.is_some_and(|p| {
                matches!(
                    p.kind(),
                    "argument_list"
                        | "variable_declarator"
                        | "return_statement"
                        | "parenthesized_expression"
                        | "assignment_expression"
                        | "lambda_expression"
                        | "array_initializer"
                        | "enhanced_for_statement"
                        | "throw_statement"
                )
            });
            let needs = is_compound && !stands_alone;
            let mut code = if needs {
                format!("({code})")
            } else {
                code.to_owned()
            };
            // An `Integer` has methods, but `flag ? a : 0` has none.
            let written = declaration
                .child_by_field_name("type")
                .map_or("", |t| self.text(t));
            let is_boxed = BOXES.contains(&written);
            let is_made = matches!(
                value.kind(),
                "ternary_expression" | "binary_expression" | "unary_expression"
            ) || value.kind().ends_with("_literal");
            if is_boxed && is_made && is_receiver(u) {
                code = format!("(({written}) {code})");
            }
            // `new ArrayList<>()` only knows what it is for if it is given to
            // somebody.
            if is_receiver(u)
                && let Some(ty) = value
                    .child_by_field_name("type")
                    .filter(|t| self.text(*t).ends_with("<>"))
            {
                let written = declaration.child_by_field_name("type");
                let args = written.and_then(|t| child_of_kind(t, "type_arguments"));
                if let Some(args) = args.map(|a| self.text(a)).filter(|a| !a.contains('?')) {
                    let from = ty.start_byte() - value.start_byte();
                    let name = self.text(ty).trim_end_matches("<>");
                    code.replace_range(from..from + ty.byte_range().len(), &format!("{name}{args}"));
                }
            }
            draft.replace(u.byte_range(), code);
        }
        let is_call = matches!(value.kind(), "method_invocation" | "object_creation_expression");
        if uses.is_empty() && is_call {
            draft.replace(declaration.byte_range(), format!("{code};"));
            return Ok(draft.finish());
        }
        // The line goes if there is nothing else in it.
        let line = text[..declaration.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        let rest = &text[declaration.end_byte()..];
        let end = rest
            .find('\n')
            .map_or(text.len(), |i| declaration.end_byte() + i + 1);
        let is_alone = text[line..declaration.start_byte()].trim().is_empty()
            && rest[..end - declaration.end_byte()].trim().is_empty()
            && block.start_byte() < line;
        let range = if is_alone {
            line..end
        } else {
            declaration.byte_range()
        };
        draft.replace(range, "");
        Ok(draft.finish())
    }

    fn surround(&self, range: Range<usize>, with: Surrounding) -> Result<CodeChange> {
        let selected = self
            .statements(range)
            .ok_or_else(|| refuse(ErrorCode::NoStatement, "there is no statement"))?;
        let (first, last) = (selected[0], selected[selected.len() - 1]);
        let mut draft = self.draft();
        let indent = draft.indent_at(first.start_byte());
        let blank = self.style.blank(indent);
        let inner = self.style.blank(indent + self.style.indent);

        // Variables that are used after it have to be declared before it.
        let mut before = String::new();
        let rest = std::iter::successors(last.next_named_sibling(), |n| n.next_named_sibling());
        let used: HashSet<_> = rest.flat_map(|n| words_in(n, &self.document.text)).collect();
        let mut code = String::new();
        let mut at = first.start_byte();
        for (k, s) in selected.iter().enumerate() {
            code += &self.document.text[at..s.start_byte()];
            at = s.end_byte();
            let declarators: Vec<_> = match s.kind() {
                "local_variable_declaration" => children(*s)
                    .filter(|c| c.kind() == "variable_declarator")
                    .collect(),
                _ => Vec::new(),
            };
            let names: Vec<_> = declarators
                .iter()
                .filter_map(|d| d.child_by_field_name("name"))
                .collect();
            let (Some(ty), true) = (
                s.child_by_field_name("type"),
                names.iter().any(|n| used.contains(self.text(*n))),
            ) else {
                code += self.text(*s);
                continue;
            };
            for (i, (d, name)) in declarators.iter().zip(&names).enumerate() {
                let value = d.child_by_field_name("value");
                let of = match (self.text(ty), value) {
                    ("var", Some(v)) => self.type_of(v)?,
                    _ => sampan_java::syntax::with_dims(self.analysis.type_at(ty), *d, &self.document.text),
                };
                let shown = match self.text(ty) {
                    "var" => draft.type_name(&of, first),
                    written => {
                        written.to_owned() + d.child_by_field_name("dimensions").map_or("", |n| self.text(n))
                    }
                };
                // After a `catch` that throws, it always has a value.
                let initial = match with {
                    Surrounding::TryCatch | Surrounding::TryFinally | Surrounding::Synchronized
                        if value.is_some() =>
                    {
                        String::new()
                    }
                    _ => format!(" = {}", nothing_of(&of)),
                };
                // With two values it is not final any more.
                let shown_name = self.text(*name);
                let after = std::iter::successors(last.next_named_sibling(), |n| n.next_named_sibling());
                let rest = selected[k + 1..].iter().copied().chain(after);
                if value.is_some()
                    && !initial.is_empty()
                    && is_captured(rest, shown_name, &self.document.text)
                {
                    return Err(refuse(ErrorCode::Captured, shown_name));
                }
                before += &format!("{shown} {}{initial};\n{blank}", self.text(*name));
                if let Some(v) = value {
                    let gap = if i > 0 {
                        format!("\n{blank}")
                    } else {
                        String::new()
                    };
                    let new = if v.kind() == "array_initializer" {
                        format!("new {shown}")
                    } else {
                        String::new()
                    };
                    code += &format!("{gap}{} = {new}{};", self.text(*name), self.text(v));
                }
            }
        }
        let code = draft.moved(&code, indent, indent + self.style.indent);
        let block = format!("{{\n{inner}{code}\n{blank}}}");
        let text = match with {
            Surrounding::If => format!("if ({}) {block}", marked("true")),
            // The empty line has no spaces at its end.
            Surrounding::IfElse => format!("if ({}) {block} else {{\n\n{blank}}}", marked("true")),
            Surrounding::While => format!("while ({}) {block}", marked("true")),
            Surrounding::TryFinally => format!("try {block} finally {{\n{inner}{}\n{blank}}}", marked("")),
            Surrounding::Synchronized => {
                let lock = match is_static_context(first) {
                    true => {
                        let own = self.analysis.enclosing_type(first);
                        format!("{}.class", own.rsplit('.').next().unwrap_or(&own))
                    }
                    false => "this".to_owned(),
                };
                format!("synchronized ({}) {block}", marked(&lock))
            }
            Surrounding::TryCatch => {
                let mut thrown: Vec<TypeRef> = Vec::new();
                for t in selected.iter().flat_map(|s| self.analysis.thrown_in(*s)) {
                    if !thrown.iter().any(|o| o.name == t.name) {
                        thrown.push(t);
                    }
                }
                if thrown.is_empty() {
                    thrown.push(TypeRef::new("java.lang.Exception"));
                }
                format!("try {block}{}", draft.catch_clauses(&thrown, first, &blank))
            }
        };
        draft.replace(first.start_byte()..last.end_byte(), format!("{before}{text}"));
        Ok(draft.finish())
    }
}

/// What a method gives back: as the code says, or a type that has to be written.
enum Returned {
    Written(String),
    Type(TypeRef),
}

/// Whether a lambda or a class in these statements uses a name.
fn is_captured<'t>(mut statements: impl Iterator<Item = Node<'t>>, name: &str, text: &str) -> bool {
    statements.any(|statement| {
        let mut stack = vec![statement];
        while let Some(n) = stack.pop() {
            let is_inside = |n: Node<'t>| {
                std::iter::successors(n.parent(), |p| p.parent())
                    .take_while(|p| *p != statement)
                    .any(|p| matches!(p.kind(), "lambda_expression" | "class_body"))
            };
            if n.kind() == "identifier" && text_of(n, text) == name && is_inside(n) {
                return true;
            }
            stack.extend(children(n));
        }
        false
    })
}

/// Whether nothing behind a statement can be reached.
fn never_goes_on(statement: Node) -> bool {
    let field = |name: &str| statement.child_by_field_name(name);
    match statement.kind() {
        "return_statement" | "throw_statement" => true,
        "block" | "synchronized_statement" => {
            let inner = match statement.kind() {
                "block" => Some(statement),
                _ => field("body"),
            };
            let last = inner.and_then(|b| children(b).filter(|c| !c.kind().ends_with("_comment")).last());
            last.is_some_and(never_goes_on)
        }
        "if_statement" => {
            field("consequence").is_some_and(never_goes_on) && field("alternative").is_some_and(never_goes_on)
        }
        "try_statement" | "try_with_resources_statement" => {
            let finally = child_of_kind(statement, "finally_clause").and_then(|f| child_of_kind(f, "block"));
            let mut blocks = children(statement)
                .filter(|c| c.kind() == "catch_clause")
                .filter_map(|c| c.child_by_field_name("body"))
                .chain(field("body"));
            finally.is_some_and(never_goes_on) || blocks.all(never_goes_on)
        }
        _ => false,
    }
}

impl Project {
    fn with_extractor<R>(
        &self,
        at: &Selection,
        all: Option<bool>,
        run: impl FnOnce(&Extractor, Range<usize>) -> Result<R>,
    ) -> Result<R> {
        let snapshot = self.snapshot();
        let document = at.document(&snapshot);
        let analysis = document.analysis();
        let extractor = Extractor {
            document: &document,
            analysis: &analysis,
            style: self.style_of(Path::new(&at.path), &at.text),
            all,
        };
        run(&extractor, at.bytes())
    }

    /// Without a selection it may be necessary to choose an expression, and
    /// then whether `all` that are equal are meant.
    pub fn extract(&self, at: &Selection, what: Extracted, all: Option<bool>) -> Result<Extraction> {
        self.with_extractor(at, all, |x, range| {
            let node = if range.is_empty() {
                let found = expressions_at(x.document, x.analysis, range.start);
                match found.as_slice() {
                    [] if what == Extracted::Method => {
                        let statements = x.statements(range).ok_or_else(nothing)?;
                        return x.method(&statements, false);
                    }
                    [] => return Err(nothing()),
                    [only] => *only,
                    several => {
                        return Ok(Extraction {
                            expressions: several.iter().map(|n| x.choice(*n)).collect(),
                            ..Default::default()
                        });
                    }
                }
            } else {
                match selected_expression(x.document, range.clone()) {
                    Some(node) if what != Extracted::Method => node,
                    // A whole statement stays one.
                    Some(node) if node.parent().is_none_or(|p| p.kind() != "expression_statement") => node,
                    _ if what == Extracted::Method => {
                        let statements = x.statements(range);
                        let statements =
                            statements.ok_or_else(|| refuse(ErrorCode::NoStatement, "no statement"))?;
                        return x.method(&statements, false);
                    }
                    _ => return Err(nothing()),
                }
            };
            match what {
                Extracted::Variable => x.variable(node),
                Extracted::Constant => x.constant(node),
                Extracted::Field => x.field(node),
                Extracted::Method => x.method(&[node], true),
            }
        })
    }

    pub fn inline(&self, at: &Selection) -> Result<CodeChange> {
        self.with_extractor(at, None, |x, range| x.inline(range.start))
    }

    pub fn surround(&self, at: &Selection, with: Surrounding) -> Result<CodeChange> {
        self.with_extractor(at, None, |x, range| x.surround(range, with))
    }
}
