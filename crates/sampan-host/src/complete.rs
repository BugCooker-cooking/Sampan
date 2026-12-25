//! Code completion.
//!
//! The word being typed is replaced by a placeholder before parsing. That
//! turns `order.` into a complete expression, which the parser understands.

mod context;
mod scope;
mod statics;
pub mod templates;

pub(crate) use statics::imported_symbols;

use crate::files::byte_offset;
use crate::index::source_path;
use crate::nav::{Cursor, Document};
use crate::project::{Project, Snapshot};
use crate::refactor::imports::Importer;
use crate::search::is_internal;
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Symbol, Value};
use sampan_java::places;
use sampan_java::syntax;
use sampan_java::types::{Found, Graph, Types};
use scope::Scope;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use tree_sitter::Node;
use ts_rs::TS;

const PLACEHOLDER: &str = "sampanCompletesHere";
const MAX_ITEMS: usize = 200;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Completions {
    /// Start of the word that is replaced, in UTF-16 units.
    pub from: usize,
    pub items: Vec<CompletionItem>,
    /// All candidates are listed, so typing on only has to filter them.
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CompletionItem {
    pub label: String,
    /// Parameters, shown right after the label.
    pub signature: String,
    /// Type or package, shown at the end of the row.
    pub detail: String,
    pub kind: CompletionKind,
    /// May contain the placeholders `${}` and `${name}`.
    pub insert: String,
    // UTF-16 units before the typed abbreviation, for postfix templates.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub replace_before: Option<usize>,
    pub import: Option<ImportEdit>,
    #[serde(skip)]
    score: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CompletionKind {
    Keyword,
    Snippet,
    Variable,
    Field,
    Method,
    Class,
    Interface,
    Enum,
    Constant,
    Package,
    /// A key of the configuration, in `${…}`.
    Property,
}

/// An import to add: `text` goes to the start of `line`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportEdit {
    pub line: u32,
    pub text: String,
}

/// Code that is not part of a file but meant for a place in it: a condition, or
/// something to evaluate.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Expression {
    pub path: String,
    pub library_type: Option<String>,
    /// Counted from 0.
    pub line: u32,
    /// Whether it belongs to a lambda in that line.
    pub lambda: bool,
    pub text: String,
    /// The cursor in `text`, in UTF-16 units.
    pub offset: usize,
}

/// What an expression can begin with or contain, of all the keywords.
const IN_EXPRESSIONS: &[&str] = &["new", "this", "super", "true", "false", "null", "instanceof"];

/// Scores `name` for what was typed. Capitals match the starts of words:
/// `gOI` finds `getOrderItems`.
pub(crate) fn fit(typed: &str, name: &str) -> Option<i32> {
    prefix_or_words(typed, name).or_else(|| {
        typed.chars().nth(2)?;
        let substring = if typed.is_ascii() && name.is_ascii() {
            name.as_bytes()
                .windows(typed.len())
                .any(|w| w.eq_ignore_ascii_case(typed.as_bytes()))
        } else {
            name.to_lowercase().contains(&typed.to_lowercase())
        };
        substring.then_some(20)
    })
}

/// Searching the class path only needs prefixes and initials. Don't allocate
/// a lowercase copy of every dependency name for a substring we won't use.
fn prefix_or_words(typed: &str, name: &str) -> Option<i32> {
    if typed.is_empty() {
        return Some(0);
    }
    if name.starts_with(typed) {
        return Some(100);
    }
    if typed.len() > name.len().saturating_mul(4) {
        return None;
    }
    let same = |a: char, b: char| {
        a.eq_ignore_ascii_case(&b)
            || (!a.is_ascii() || !b.is_ascii()) && a.to_lowercase().eq(b.to_lowercase())
    };
    let (first, start) = (typed.chars().next()?, name.chars().next()?);
    if first.to_lowercase().next() != start.to_lowercase().next() {
        return None;
    }
    let prefix = if typed.is_ascii() && name.is_ascii() {
        name.get(..typed.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(typed))
    } else {
        name.to_lowercase().starts_with(&typed.to_lowercase())
    };
    if prefix {
        return Some(80);
    }
    if !same(first, start) {
        return None;
    }

    // The latest end of each matched prefix suffices: the next letter must
    // be adjacent or start a new word. Backtracking through all possible
    // jumps in e.g. a long constant name can take exponential time.
    let typed: Vec<_> = typed.chars().collect();
    if typed.len() > name.chars().count() {
        return None;
    }
    let mut last = vec![0; typed.len()];
    last[0] = 1;
    let mut underscore = name.starts_with('_');
    for (i, c) in name.chars().enumerate().skip(1) {
        let boundary = underscore || c.is_uppercase() || c.is_ascii_digit();
        underscore = c == '_';
        for j in (1..=i.min(typed.len() - 1)).rev() {
            if last[j - 1] != 0 && (boundary || last[j - 1] == i) && same(c, typed[j]) {
                if j + 1 == typed.len() {
                    return Some(60);
                }
                last[j] = i + 1;
            }
        }
    }
    None
}

/// Match CodeMirror's identifier boundary, including combining marks and
/// currency symbols. Only compile the Unicode matcher if it is needed.
fn word_part(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || matches!(c, '_' | '$');
    }
    static PART: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[\p{ID_Continue}\p{Sc}]").expect("Java identifier character class")
    });
    PART.is_match(c.encode_utf8(&mut [0; 4]))
}

struct Collector<'a> {
    typed: &'a str,
    expected: Option<TypeRef>,
    /// There is a `(` after the cursor already.
    has_parens: bool,
    items: Vec<CompletionItem>,
    seen: HashSet<(String, String)>,
}

impl Collector<'_> {
    fn add(&mut self, rank: i32, item: CompletionItem) {
        let Some(fit) = fit(self.typed, &item.label) else {
            return;
        };
        if self.seen.insert((item.label.clone(), item.signature.clone())) {
            self.items.push(CompletionItem {
                score: rank + fit,
                ..item
            });
        }
    }

    fn simple(&mut self, rank: i32, label: &str, detail: &str, kind: CompletionKind) {
        self.add(rank, item(label, detail, kind, label.to_owned()));
    }

    fn bonus(&self, candidate: &TypeRef) -> i32 {
        if self.expected.as_ref() == Some(candidate) {
            42
        } else {
            0
        }
    }

    fn member(&mut self, rank: i32, found: &Found, graph: Graph) {
        let m = found.member();
        let Some(fit) = fit(self.typed, &m.name) else {
            return;
        };
        let ty = crate::insight::display_type(graph, found, &m.ty);
        let rank = rank + self.bonus(&ty);
        let detail = ty.display();
        if !m.kind.is_callable() {
            let constant =
                m.kind == MemberKind::EnumConstant || m.flags.contains(Flags::STATIC | Flags::FINAL);
            return self.simple(
                rank,
                &m.name,
                &detail,
                if constant {
                    CompletionKind::Constant
                } else {
                    CompletionKind::Field
                },
            );
        }
        let insert = match (self.has_parens, m.params.is_empty()) {
            (true, _) => m.name.clone(),
            (false, true) => format!("{}()", m.name),
            (false, false) => format!("{}(${{}})", m.name),
        };
        // A specialized override and its generic declaration are one choice
        // even when their parameter names differ. Keep real overloads.
        let mut key = String::from("(");
        let mut signature = String::from("(");
        for (index, (actual, text)) in crate::insight::parameters(graph, found).enumerate() {
            if index != 0 {
                signature.push_str(", ");
            }
            signature.push_str(&text);
            let ty = if actual.is_unknown() {
                &m.params[index].ty
            } else {
                &actual
            };
            key.push_str(&ty.name);
            key.push_str(&"[]".repeat(ty.dims.into()));
            key.push(',');
        }
        signature.push(')');
        if self.seen.insert((m.name.clone(), key)) {
            self.items.push(CompletionItem {
                score: rank + fit,
                signature,
                ..item(&m.name, &detail, CompletionKind::Method, insert)
            });
        }
    }
}

fn item(label: &str, detail: &str, kind: CompletionKind, insert: String) -> CompletionItem {
    CompletionItem {
        label: label.to_owned(),
        signature: String::new(),
        detail: detail.to_owned(),
        kind,
        insert,
        import: None,
        replace_before: None,
        score: 0,
    }
}

impl Project {
    pub fn complete_expression(&self, at: &Expression) -> Completions {
        let nothing = Completions {
            from: at.offset,
            items: Vec::new(),
            complete: true,
        };
        let path = Path::new(&at.path);
        let Some(text) = self.noted_text(path).filter(|_| at.library_type.is_none()) else {
            return nothing;
        };
        let Some(room) = places::room_at(&text, &syntax::parse(&text), at.line, at.lambda) else {
            return nothing;
        };
        let end = if room.is_empty() { ";\n" } else { "" };
        let before = text[..room.start].encode_utf16().count();
        let mut found = self.complete(&Cursor {
            path: at.path.clone(),
            library_type: None,
            text: format!("{}{}{end}{}", &text[..room.start], at.text, &text[room.end..]),
            offset: before + at.offset,
        });
        found.from = found.from.saturating_sub(before);
        found.items.retain(|item| match item.kind {
            CompletionKind::Snippet => false,
            CompletionKind::Keyword => IN_EXPRESSIONS.contains(&item.label.as_str()),
            _ => true,
        });
        // There is no place for an import, so the full name is used.
        for item in &mut found.items {
            let import = item.import.take().map(|import| import.text);
            let name = import.as_deref().and_then(|text| {
                let name = text.trim().strip_prefix("import ")?;
                name.strip_suffix(';')
            });
            if let Some(name) = name {
                item.insert = item.insert.replacen(&item.label, name, 1);
            }
        }
        found
    }

    pub fn complete(&self, at: &Cursor) -> Completions {
        // `@Value("${spring.datasource.url}")`
        if at.library_type.is_none()
            && let Some((from, keys)) = self.placeholder_keys(at)
        {
            let items = keys
                .into_iter()
                .map(|(name, ty)| CompletionItem {
                    insert: name.clone(),
                    label: name,
                    signature: String::new(),
                    detail: ty,
                    kind: CompletionKind::Property,
                    import: None,
                    replace_before: None,
                    score: 0,
                })
                .collect();
            return Completions {
                from,
                items,
                complete: true,
            };
        }
        let snapshot = self.snapshot();
        let offset = byte_offset(&at.text, at.offset);
        let (before, after) = at.text.split_at(offset);
        let start = before.len()
            - before
                .chars()
                .rev()
                .take_while(|c| word_part(*c))
                .map(char::len_utf8)
                .sum::<usize>();
        let end = offset
            + after
                .chars()
                .take_while(|c| word_part(*c))
                .map(char::len_utf8)
                .sum::<usize>();
        let typed = &before[start..];
        let from = at.offset - typed.encode_utf16().count();
        let nothing = Completions {
            from,
            items: Vec::new(),
            complete: true,
        };
        if typed.starts_with(|c: char| c.is_ascii_digit()) {
            return nothing;
        }

        let tail = &at.text[end..];
        // Without the semicolon, the next line would become part of this one.
        let closing = if tail.lines().next().unwrap_or("").trim().is_empty() {
            ";"
        } else {
            ""
        };
        let patched = format!("{}{PLACEHOLDER}{closing}{tail}", &at.text[..start]);
        let document = Document::new(&snapshot, Path::new(&at.path), patched, true);
        let analysis = document.analysis();
        let Some(node) = document
            .tree
            .root_node()
            .descendant_for_byte_range(start, start + PLACEHOLDER.len())
        else {
            return nothing;
        };
        if matches!(
            node.kind(),
            "line_comment"
                | "block_comment"
                | "string_literal"
                | "string_fragment"
                | "character_literal"
                | "multiline_string_fragment"
        ) {
            return nothing;
        }

        let mut out = Collector {
            typed,
            expected: context::expected(&analysis, node),
            has_parens: tail.trim_start_matches([' ', '\t']).starts_with('('),
            items: Vec::new(),
            seen: HashSet::new(),
        };
        let lead = at.text[..start].trim_end();
        let word_before = lead.rsplit(|c: char| !word_part(c)).next().unwrap_or("");
        let statement = enclosing(node, &["import_declaration", "package_declaration"]);
        let mut complete = true;
        let importer = Importer::new(&document);
        let scope = Scope::new(&snapshot, &analysis, node);

        if let Some(import) = statement {
            let prefix = &document.text[import.start_byte()..start];
            let path = prefix.rsplit(char::is_whitespace).next().unwrap_or("");
            let written = document
                .unit
                .imports
                .iter()
                .find(|i| i.path.rsplit('.').next() == Some(PLACEHOLDER));
            let package = written
                .and_then(|i| i.path.strip_suffix(PLACEHOLDER))
                .unwrap_or(path)
                .trim_end_matches('.');
            if written.is_some_and(|i| i.is_static)
                && let Some(owner) = document.view.find(package)
            {
                statics::declaration(&scope, &owner, &mut out);
            } else {
                packages(&document, &scope, package, true, &mut out);
            }
        } else if let Some(receiver) = lead.strip_suffix("::") {
            if let Some(value) = expression_before(&document, receiver.trim_end().len())
                .and_then(|n| receiver_value(&analysis, &scope, n))
            {
                out.has_parens = true;
                members(&scope, &value, true, false, &mut out);
                if let Value::Type(ty) = &value
                    && scope.constructor_reference(ty)
                {
                    out.simple(0, "new", "", CompletionKind::Keyword);
                }
            }
        } else if lead.ends_with('.') && !lead.ends_with("..") {
            let receiver = expression_before(&document, lead[..lead.len() - 1].trim_end().len());
            match receiver.and_then(|n| receiver_value(&analysis, &scope, n)) {
                Some(Value::Package(p)) => packages(&document, &scope, &p, false, &mut out),
                Some(value) => {
                    let on_super = receiver.is_some_and(|n| n.kind() == "super");
                    members(&scope, &value, false, on_super, &mut out);
                    if let (Some(receiver), Value::Object(ty)) = (receiver, &value) {
                        templates::postfix(&mut out, &document.text, receiver, start, tail, ty);
                    }
                }
                None => {}
            }
        } else if lead.ends_with('@') {
            complete = types(
                &document,
                &scope,
                &importer,
                &mut out,
                &|k| k == TypeKind::Annotation,
                false,
            );
        } else if word_before == "new" {
            complete = types(
                &document,
                &scope,
                &importer,
                &mut out,
                &|k| k != TypeKind::Annotation,
                true,
            );
        } else {
            let statement = names(&analysis, &scope, node, &mut out);
            if !typed.is_empty() && lead.ends_with([';', '{', '}']) {
                templates::offer(&mut out, statement, &self.shared.settings.lock().templates);
            }
            if !typed.is_empty() {
                complete = types(
                    &document,
                    &scope,
                    &importer,
                    &mut out,
                    &|k| k != TypeKind::Annotation,
                    false,
                );
            } else {
                // Type names and live templates only join the list once
                // there is a first letter. Ask again when it is typed.
                complete = false;
            }
        }

        context::prioritize(&mut out.items, &document.text, node, typed);
        out.items
            .sort_by(|a, b| (Reverse(a.score), &a.label).cmp(&(Reverse(b.score), &b.label)));
        complete &= out.items.len() <= MAX_ITEMS;
        out.items.truncate(MAX_ITEMS);
        Completions {
            from,
            items: out.items,
            complete,
        }
    }
}

fn enclosing<'t>(node: Node<'t>, kinds: &[&str]) -> Option<Node<'t>> {
    let mut current = Some(node);
    while let Some(n) = current {
        if kinds.contains(&n.kind()) {
            return Some(n);
        }
        current = n.parent();
    }
    None
}

/// The largest expression that ends at `end`.
fn expression_before<'t>(document: &'t Document, end: usize) -> Option<Node<'t>> {
    let mut node = document
        .tree
        .root_node()
        .descendant_for_byte_range(end.checked_sub(1)?, end)?;
    while let Some(parent) = node
        .parent()
        .filter(|p| p.end_byte() == end && p.kind() != "ERROR")
    {
        node = parent;
    }
    Some(node)
}

fn receiver_value<'a>(analysis: &Analysis<'a>, scope: &Scope, node: Node<'a>) -> Option<Value> {
    if matches!(node.kind(), "this" | "super") && scope.instances == 0 {
        return None;
    }
    // A simple receiver needs the same binding as navigation. In particular,
    // an instance field of an outer class is unavailable past a static boundary.
    let simple = match node.kind() {
        "identifier" => Some(node),
        "method_invocation" if node.child_by_field_name("object").is_none() => {
            node.child_by_field_name("name")
        }
        _ => None,
    };
    if let Some(name) = simple
        && scope.instances < scope.enclosing.len()
        && let Some(Symbol::Member(f)) = analysis.symbol(name)
        && !f.member().is_static()
        && !scope
            .enclosing
            .iter()
            .take(scope.instances)
            .any(|t| scope.graph.is_subtype(t, &f.owner.decl.name))
    {
        return None;
    }
    if syntax::is_type(node) {
        let ty = analysis.type_at(node);
        // A variable and a type look the same until the types are known.
        if analysis.graph.types.find(&ty.name).is_some() {
            return Some(Value::Type(ty));
        }
        let name = syntax::text_of(node, analysis.text);
        let local = analysis
            .locals(node)
            .into_iter()
            .find(|l| syntax::text_of(l.name, analysis.text) == name);
        if let Some(local) = local {
            return Some(Value::Object(analysis.local_type(&local)));
        }
        let field = scope.enclosing.iter().enumerate().find_map(|(depth, t)| {
            analysis.graph.field(t, name).filter(|f| {
                (depth < scope.instances || f.member().is_static()) && scope.member(t, f, false, false)
            })
        });
        return Some(match field {
            Some(f) => Value::Object(analysis.graph.member_type(&f, &f.member().ty)),
            None => Value::Package(name.to_owned()),
        });
    }
    match analysis.value(node)? {
        Value::Object(ty) => Some(Value::Object(analysis.bound(&ty, node))),
        other => Some(other),
    }
}

/// A method reference has no argument list. Only disambiguate overloads
/// when the target functional interface provides an exact signature.
pub(crate) fn reference_target<'a>(
    snapshot: &Snapshot,
    analysis: &Analysis<'a>,
    reference: Node<'a>,
    name: Node<'a>,
) -> Option<Symbol> {
    let scope = Scope::new(snapshot, analysis, name);
    let receiver = syntax::children(reference).next()?;
    let value = receiver_value(analysis, &scope, receiver)?;
    let ty = value.ty()?;
    let on_type = matches!(value, Value::Type(_));
    let methods = scope.graph.methods(ty, syntax::text_of(name, analysis.text));
    let visible = |f: &Found| {
        (on_type || !f.member().is_static()) && scope.member(ty, f, false, receiver.kind() == "super")
    };
    if let [only] = methods.as_slice() {
        return visible(only).then(|| analysis.symbol(name)).flatten();
    }
    let function = scope
        .graph
        .functional_method(&analysis.functional_type(reference)?)?;
    let args: Vec<_> = function
        .member()
        .params
        .iter()
        .map(|p| scope.graph.member_type(&function, &p.ty))
        .collect();
    let mut exact = methods.into_iter().filter(visible).filter(|f| {
        let args = if on_type && !f.member().is_static() {
            // In Type::method the first argument of an unbound instance
            // reference is the receiver, not an argument of the method.
            let Some((first, rest)) = args.split_first() else {
                return false;
            };
            if !scope.graph.is_subtype(first, &ty.name) {
                return false;
            }
            rest
        } else {
            &args
        };
        let params = &f.member().params;
        args.len() == params.len()
            && args.iter().zip(params).all(|(a, p)| {
                !a.is_unknown() && a.variable().is_none() && scope.graph.member_type(f, &p.ty) == *a
            })
    });
    let only = exact.next()?;
    exact.next().is_none().then_some(Symbol::Member(only))
}

fn members(scope: &Scope, of: &Value, reference: bool, on_super: bool, out: &mut Collector) {
    let Some(ty) = of.ty() else { return };
    let on_type = matches!(of, Value::Type(_));
    if on_type
        && scope
            .graph
            .types
            .find(&ty.name)
            .is_some_and(|e| !scope.visible_type(&e, false))
    {
        return;
    }
    if ty.dims > 0 && !reference {
        out.simple(
            50 + out.bonus(&TypeRef::new("int")),
            "length",
            "int",
            CompletionKind::Field,
        );
    }
    for found in scope.graph.members(ty) {
        let m = found.member();
        let owner = &found.owner.decl.name;
        if !scope.member(ty, &found, false, on_super)
            || on_type && !reference && !m.is_static()
            || !on_type && m.is_static() && m.kind == MemberKind::Method && found.owner.decl.is_interface()
            || reference && (!m.kind.is_callable() || !on_type && m.is_static())
        {
            continue;
        }
        let rank = match owner.as_str() {
            "java.lang.Object" => -60,
            _ if m.is_static() != on_type && !reference => -30,
            o if *o == ty.name => 20,
            _ => 10,
        };
        out.member(rank, &found, scope.graph);
    }
    if on_type && !reference {
        if let Some(entry) = scope.graph.types.find(&ty.name) {
            statics::nested(scope, &entry, false, out);
        }
        out.simple(-20, "class", "Class", CompletionKind::Keyword);
        if scope.has_instance(&ty.name) {
            out.simple(-25, "this", "", CompletionKind::Keyword);
        }
    }
}

fn kind_of(kind: TypeKind) -> CompletionKind {
    match kind {
        TypeKind::Interface | TypeKind::Annotation => CompletionKind::Interface,
        TypeKind::Enum => CompletionKind::Enum,
        _ => CompletionKind::Class,
    }
}

/// Everything that can be used by its simple name, except types.
fn names<'a>(analysis: &Analysis<'a>, scope: &Scope, at: Node<'a>, out: &mut Collector) -> bool {
    if at.parent().is_some_and(|p| p.kind() == "switch_label") {
        let switch = enclosing(at, &["switch_expression", "switch_statement"]);
        if let Some(condition) = switch.and_then(|s| s.child_by_field_name("condition")) {
            let ty = analysis.infer(condition);
            for found in analysis
                .graph
                .members(&ty)
                .iter()
                .filter(|f| f.member().kind == MemberKind::EnumConstant)
            {
                out.member(100, found, analysis.graph);
            }
        }
    }
    for local in analysis.locals(at) {
        let name = syntax::text_of(local.name, analysis.text);
        if name != PLACEHOLDER {
            let ty = analysis.local_type(&local);
            out.simple(60 + out.bonus(&ty), name, &ty.display(), CompletionKind::Variable);
        }
    }
    for (depth, ty) in scope.enclosing.iter().enumerate() {
        for found in analysis.graph.members(ty) {
            let inherited = found.owner.decl.name != ty.name;
            let m = found.member();
            if depth >= scope.instances && !m.is_static() || !scope.member(ty, &found, false, false) {
                continue;
            }
            let rank = match found.owner.decl.name.as_str() {
                "java.lang.Object" => -50,
                _ => 50 - 10 * depth as i32 - if inherited { 10 } else { 0 },
            };
            out.member(rank, &found, analysis.graph);
        }
    }
    statics::in_scope(scope, analysis.unit, out);

    let in_code = enclosing(
        at,
        &[
            "block",
            "constructor_body",
            "lambda_expression",
            "switch_block_statement_group",
        ],
    )
    .is_some();
    let code = [
        "return",
        "if",
        "else",
        "for",
        "while",
        "do",
        "switch",
        "case",
        "default",
        "break",
        "continue",
        "try",
        "catch",
        "finally",
        "throw",
        "new",
        "this",
        "super",
        "null",
        "true",
        "false",
        "instanceof",
        "var",
        "final",
        "synchronized",
    ];
    let body = [
        "public",
        "private",
        "protected",
        "static",
        "final",
        "abstract",
        "class",
        "interface",
        "enum",
        "record",
        "extends",
        "implements",
        "throws",
        "void",
        "default",
        "import",
        "package",
        "synchronized",
    ];
    for word in if in_code { &code[..] } else { &body[..] } {
        if matches!(*word, "this" | "super") && scope.instances == 0 {
            continue;
        }
        out.simple(30, word, "", CompletionKind::Keyword);
    }
    for word in [
        "int", "long", "boolean", "double", "float", "char", "byte", "short",
    ] {
        out.simple(20, word, "", CompletionKind::Keyword);
    }
    in_code
}

/// Types by simple name, with the import they need. Returns whether the list
/// is complete.
fn types(
    document: &Document,
    scope: &Scope,
    importer: &Importer,
    out: &mut Collector,
    wanted: &dyn Fn(TypeKind) -> bool,
    constructor: bool,
) -> bool {
    let snapshot = scope.snapshot;
    let offer = |out: &mut Collector, decl: &TypeDecl, rank: i32| {
        if !wanted(decl.kind) {
            return;
        }
        let name = decl.simple_name();
        let package = decl.name.rsplit_once('.').map_or("", |(p, _)| p);
        let already_static = document.unit.imports.iter().any(|i| {
            i.is_static
                && if i.wildcard {
                    i.path == package
                } else {
                    i.path == decl.name
                }
        }) && (decl.flags.contains(Flags::STATIC)
            || decl.kind == TypeKind::Record
            || scope
                .graph
                .types
                .find(package)
                .is_some_and(|e| e.decl.is_interface()));
        let (import, shown) = if already_static {
            (None, name.to_owned())
        } else {
            importer.plan(&decl.name)
        };
        let mut insert = shown;
        if constructor && !out.has_parens {
            insert += if decl.type_params.is_empty() {
                "(${})"
            } else {
                "<>(${})"
            };
        }
        // Types with the same name are told apart by their package.
        let rank = rank
            + if constructor
                && out
                    .expected
                    .as_ref()
                    .is_some_and(|t| t.dims == 0 && t.name == decl.name)
            {
                42
            } else {
                0
            };
        if out.seen.insert((name.to_owned(), format!("type {package}"))) {
            out.items.push(CompletionItem {
                import,
                score: rank,
                ..item(name, package, kind_of(decl.kind), insert)
            });
        }
    };

    let edited = document.view.unsaved.values().next().and_then(source_path);
    let disk = snapshot.index.types().filter(|e| source_path(e) != edited);
    for entry in document.view.unsaved.values().chain(disk) {
        let Some(score) = fit(out.typed, entry.decl.simple_name()) else {
            continue;
        };
        if entry.decl.flags.contains(Flags::GENERATED)
            || entry.decl.simple_name() == PLACEHOLDER
            || !scope.visible_type(entry, false)
        {
            continue;
        }
        let same_package = entry.unit().is_some_and(|u| u.package == document.unit.package);
        let nested = entry.unit().is_some_and(|u| {
            entry
                .decl
                .name
                .rsplit_once('.')
                .is_some_and(|(p, _)| p != u.package)
        });
        offer(
            out,
            &entry.decl,
            score + if same_package { 38 } else { 32 } - if nested { 10 } else { 0 },
        );
    }

    let classes = &snapshot.classes;
    if out.typed.is_empty() {
        return classes.library.archives.is_empty();
    }
    let visible = document.view.module.and_then(|m| classes.visible.get(m));
    let mut found: Vec<(i32, &str, usize)> = Vec::new();
    for (i, archive) in classes.library.archives.iter().enumerate() {
        if visible.is_some_and(|v| !v.contains(&(i as u32))) {
            continue;
        }
        for name in archive.type_names().filter(|n| !is_internal(n)) {
            let (package, simple) = name.rsplit_once('.').unwrap_or(("", name));
            let Some(fit) = prefix_or_words(out.typed, simple) else {
                continue;
            };
            let common = match package {
                "java.util" | "java.lang" => 28,
                "java.time" | "java.io" | "java.util.stream" | "java.util.function" | "java.math"
                | "java.nio.file" => 22,
                p if importer.uses(p) => 25,
                p if p.starts_with("org.springframework") || p.starts_with("java.") => 12,
                p if p.contains(".shaded.")
                    || p.contains(".internal")
                    || p.starts_with("java.awt")
                    || p.starts_with("javax.swing") =>
                {
                    -30
                }
                _ => 0,
            };
            // Nested types have a capitalised "package".
            let nested = package
                .rsplit('.')
                .next()
                .is_some_and(|p| p.starts_with(char::is_uppercase));
            found.push((
                fit + common - simple.len() as i32 / 4 - if nested { 25 } else { 0 },
                name,
                i,
            ));
        }
    }
    let total = found.len();
    found.sort_by_key(|(score, name, _)| (Reverse(*score), *name));
    for (score, name, i) in found.into_iter().take(120) {
        if let Some(decl) = classes.library.archives[i]
            .load(name)
            .filter(|d| d.flags.contains(Flags::PUBLIC))
        {
            offer(out, &decl, score);
        }
    }
    total <= 120
}

/// What can follow `package.` in an import or a qualified name.
fn packages(document: &Document, scope: &Scope, package: &str, importing: bool, out: &mut Collector) {
    let snapshot = scope.snapshot;
    let mut next: BTreeSet<&str> = BTreeSet::new();
    let step = |name: &str| -> Option<(usize, usize)> {
        let rest = if package.is_empty() {
            name
        } else {
            name.strip_prefix(package)?.strip_prefix('.')?
        };
        let end = rest.find('.').unwrap_or(rest.len());
        let start = name.len() - rest.len();
        Some((start, start + end))
    };
    let classes = &snapshot.classes;
    let visible = document.view.module.and_then(|m| classes.visible.get(m));
    let archives = classes.library.archives.iter().enumerate();
    let library = archives
        .filter(|(i, _)| visible.is_none_or(|v| v.contains(&(*i as u32))))
        .flat_map(|(_, a)| a.type_names())
        .filter(|n| !is_internal(n));
    let edited = document.view.unsaved.values().next().and_then(source_path);
    let disk = snapshot.index.types().filter(|e| source_path(e) != edited);
    for name in document
        .view
        .unsaved
        .values()
        .chain(disk)
        .map(|t| t.decl.name.as_str())
        .chain(library)
    {
        if let Some((start, end)) = step(name) {
            next.insert(&name[start..end]);
        }
    }
    for name in next {
        let full = if package.is_empty() {
            name.to_owned()
        } else {
            format!("{package}.{name}")
        };
        match document.view.find(&full) {
            Some(t) if scope.visible_type(&t, importing) => out.simple(10, name, "", kind_of(t.decl.kind)),
            Some(_) => {}
            None => out.simple(5, name, "", CompletionKind::Package),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_letters_match_the_starts_of_words() {
        assert_eq!(fit("get", "getName"), Some(100));
        assert_eq!(fit("GET", "getName"), Some(80));
        assert_eq!(fit("gOI", "getOrderItems"), Some(60));
        assert_eq!(fit("geOrIt", "getOrderItems"), Some(60));
        assert_eq!(fit("LQW", "LambdaQueryWrapper"), Some(60));
        assert_eq!(fit("rder", "getOrder"), Some(20));
        assert_eq!(fit("xyz", "getOrder"), None);
        assert_eq!(fit("goc", "get_order_count"), Some(60));
        assert_eq!(fit("r2d", "render2D"), Some(60));
        assert_eq!(fit("éŽ", "ÉcoleŽilina"), Some(60));
        assert_eq!(fit("𐐨i", "𐐀temId"), Some(60));
        assert_eq!(fit("订单", "查询订单详情"), None);
        assert_eq!(fit("订单详", "查询订单详情"), Some(20));
        assert_eq!(fit("i", "İstanbul"), Some(80));
        assert!(word_part('€') && word_part('\u{301}') && word_part('单'));
        assert!(!word_part('。') && !word_part('🍒'));
        assert_eq!(fit("AAAAAaB", "AAAAAaAaB"), Some(60));
        assert_eq!(fit(&format!("{}Z", "A".repeat(40)), &"A".repeat(80)), None);
    }
}
