//! Code completion.
//!
//! The word being typed is replaced by a placeholder before parsing. That
//! turns `order.` into a complete expression, which the parser understands.

mod context;
pub mod templates;

use crate::files::byte_offset;
use crate::nav::{Cursor, Document};
use crate::project::{Project, Snapshot};
use crate::refactor::imports::Importer;
use crate::search::is_internal;
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Value};
use sampan_java::places;
use sampan_java::syntax;
use sampan_java::types::{Found, Types};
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
    if typed.is_empty() {
        return Some(0);
    }
    if name.starts_with(typed) {
        return Some(100);
    }
    if name
        .get(..typed.len())
        .is_some_and(|n| n.eq_ignore_ascii_case(typed))
    {
        return Some(80);
    }
    if humps(
        &typed.chars().collect::<Vec<_>>(),
        &name.chars().collect::<Vec<_>>(),
    ) {
        return Some(60);
    }
    (typed.len() >= 3 && name.to_lowercase().contains(&typed.to_lowercase())).then_some(20)
}

fn humps(typed: &[char], name: &[char]) -> bool {
    let Some((&first, rest)) = typed.split_first() else {
        return true;
    };
    let starts =
        |i: usize| i == 0 || name[i].is_uppercase() || name[i - 1] == '_' || name[i].is_ascii_digit();
    fn from(typed: &[char], name: &[char], at: usize, starts: &dyn Fn(usize) -> bool) -> bool {
        let Some((&c, rest)) = typed.split_first() else {
            return true;
        };
        let same = |i: usize| name[i].eq_ignore_ascii_case(&c);
        // Go on in the same word, or jump to the start of a later one.
        at < name.len() && same(at) && from(rest, name, at + 1, starts)
            || (at + 1..name.len()).any(|i| starts(i) && same(i) && from(rest, name, i + 1, starts))
    }
    !name.is_empty() && name[0].eq_ignore_ascii_case(&first) && from(rest, name, 1, &starts)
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

    fn member(&mut self, rank: i32, found: &Found, ty: &TypeRef) {
        let m = found.member();
        let rank = rank + self.bonus(ty);
        let detail = ty.display();
        if !m.kind.is_callable() {
            let constant = m.kind == MemberKind::EnumConstant;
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
        let signature = m.signature().split_off(m.name.len());
        self.add(
            rank,
            CompletionItem {
                signature,
                ..item(&m.name, &detail, CompletionKind::Method, insert)
            },
        );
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
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let start = before.len()
            - before
                .chars()
                .rev()
                .take_while(|c| is_word(*c))
                .map(char::len_utf8)
                .sum::<usize>();
        let end = offset
            + after
                .chars()
                .take_while(|c| is_word(*c))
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
            has_parens: tail.trim_start_matches(' ').starts_with('('),
            items: Vec::new(),
            seen: HashSet::new(),
        };
        let lead = at.text[..start].trim_end();
        let word_before = lead.rsplit(|c: char| !is_word(c)).next().unwrap_or("");
        let statement = enclosing(node, &["import_declaration", "package_declaration"]);
        let mut complete = true;
        let importer = Importer::new(&document);

        if let Some(import) = statement {
            let path = document.text[import.start_byte()..start]
                .rsplit(char::is_whitespace)
                .next()
                .unwrap_or("");
            let package = path.trim_end_matches('.');
            packages(&snapshot, &document, package, &mut out);
        } else if let Some(receiver) = lead.strip_suffix("::") {
            if let Some(value) = expression_before(&document, receiver.trim_end().len())
                .and_then(|n| receiver_value(&analysis, n))
            {
                out.has_parens = true;
                members(&analysis, &value, node, true, &mut out);
                out.simple(0, "new", "", CompletionKind::Keyword);
            }
        } else if lead.ends_with('.') && !lead.ends_with("..") {
            let receiver = expression_before(&document, lead[..lead.len() - 1].trim_end().len());
            match receiver.and_then(|n| receiver_value(&analysis, n)) {
                Some(Value::Package(p)) => packages(&snapshot, &document, &p, &mut out),
                Some(value) => {
                    members(&analysis, &value, node, false, &mut out);
                    if let (Some(receiver), Value::Object(ty)) = (receiver, &value) {
                        templates::postfix(&mut out, &document.text, receiver, start, tail, ty);
                    }
                }
                None => {}
            }
        } else if lead.ends_with('@') {
            complete = types(
                &snapshot,
                &document,
                &importer,
                &mut out,
                &|k| k == TypeKind::Annotation,
                false,
            );
        } else if word_before == "new" {
            complete = types(
                &snapshot,
                &document,
                &importer,
                &mut out,
                &|k| k != TypeKind::Annotation,
                true,
            );
        } else {
            let statement = names(&analysis, node, &mut out);
            if !typed.is_empty() && lead.ends_with([';', '{', '}']) {
                templates::offer(&mut out, statement, &self.shared.settings.lock().templates);
            }
            if !typed.is_empty() {
                complete = types(
                    &snapshot,
                    &document,
                    &importer,
                    &mut out,
                    &|k| k != TypeKind::Annotation,
                    false,
                );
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

fn receiver_value<'a>(analysis: &Analysis<'a>, node: Node<'a>) -> Option<Value> {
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
        let field = analysis
            .this_types(node)
            .iter()
            .find_map(|t| analysis.graph.field(t, name));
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

fn members<'a>(analysis: &Analysis<'a>, of: &Value, at: Node<'a>, reference: bool, out: &mut Collector) {
    let Some(ty) = of.ty() else { return };
    let on_type = matches!(of, Value::Type(_));
    let here = analysis.enclosing_type(at);
    let package = &analysis.unit.package;
    if ty.dims > 0 {
        out.simple(
            50 + out.bonus(&TypeRef::new("int")),
            "length",
            "int",
            CompletionKind::Field,
        );
    }
    for found in analysis.graph.members(ty) {
        let m = found.member();
        let owner = &found.owner.decl.name;
        let top = |name: &str| {
            name.strip_prefix(package.as_str())
                .unwrap_or(name)
                .trim_start_matches('.')
                .split('.')
                .next()
                .unwrap_or("")
                .to_owned()
        };
        let same_package = found.owner.unit().map_or_else(
            || {
                owner
                    .strip_prefix(package.as_str())
                    .is_some_and(|r| r.starts_with('.') && !r[1..].starts_with(char::is_lowercase))
            },
            |unit| unit.package == *package,
        );
        let visible = if m.flags.contains(Flags::PUBLIC) {
            true
        } else if m.flags.contains(Flags::PRIVATE) {
            same_package && top(owner) == top(&here)
        } else {
            // `order.clone()` is only allowed where `order` is one of us.
            let inherited =
                |t: &TypeRef| analysis.graph.is_subtype(t, owner) && analysis.graph.is_subtype(ty, &t.name);
            same_package
                || m.flags.contains(Flags::PROTECTED) && analysis.this_types(at).iter().any(inherited)
        };
        if !visible || on_type && !reference && !m.is_static() || reference && !m.kind.is_callable() {
            continue;
        }
        let rank = match owner.as_str() {
            "java.lang.Object" => -60,
            _ if m.is_static() != on_type && !reference => -30,
            o if *o == ty.name => 20,
            _ => 10,
        };
        let shown = analysis.graph.member_type(&found, &m.ty);
        out.member(rank, &found, &shown);
    }
    if on_type && !reference {
        if let Some(entry) = analysis.graph.types.find(&ty.name) {
            for nested in entry.unit().into_iter().flat_map(|u| &u.types) {
                if nested.name.rsplit_once('.').is_some_and(|(o, _)| o == ty.name) {
                    out.simple(15, nested.simple_name(), "", kind_of(nested.kind));
                }
            }
        }
        out.simple(-20, "class", "Class", CompletionKind::Keyword);
        out.simple(-25, "this", "", CompletionKind::Keyword);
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
fn names<'a>(analysis: &Analysis<'a>, at: Node<'a>, out: &mut Collector) -> bool {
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
                out.member(100, found, &ty);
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
    for (depth, ty) in analysis.this_types(at).iter().enumerate() {
        for found in analysis.graph.members(ty) {
            let inherited = found.owner.decl.name != ty.name;
            let m = found.member();
            if inherited && m.flags.contains(Flags::PRIVATE) {
                continue;
            }
            let rank = match found.owner.decl.name.as_str() {
                "java.lang.Object" => -50,
                _ => 50 - 10 * depth as i32 - if inherited { 10 } else { 0 },
            };
            out.member(rank, &found, &analysis.graph.member_type(&found, &m.ty));
        }
    }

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
    snapshot: &Snapshot,
    document: &Document,
    importer: &Importer,
    out: &mut Collector,
    wanted: &dyn Fn(TypeKind) -> bool,
    constructor: bool,
) -> bool {
    let offer = |out: &mut Collector, decl: &TypeDecl, rank: i32| {
        if !wanted(decl.kind) {
            return;
        }
        let name = decl.simple_name();
        let (import, shown) = importer.plan(&decl.name);
        let mut insert = shown;
        if constructor && !out.has_parens {
            insert += if decl.type_params.is_empty() {
                "(${})"
            } else {
                "<>(${})"
            };
        }
        let package = decl.name.rsplit_once('.').map_or("", |(p, _)| p);
        // Types with the same name are told apart by their package.
        let Some(fit) = fit(out.typed, name) else { return };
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
                score: rank + fit,
                ..item(name, package, kind_of(decl.kind), insert)
            });
        }
    };

    for entry in document.view.unsaved.values().chain(snapshot.index.types()) {
        if entry.decl.flags.contains(Flags::GENERATED) || entry.decl.simple_name() == PLACEHOLDER {
            continue;
        }
        let same_package = entry.unit().is_some_and(|u| u.package == document.unit.package);
        let nested = entry
            .unit()
            .is_some_and(|u| entry.decl.name.matches('.').count() > u.package.matches('.').count() + 1);
        offer(
            out,
            &entry.decl,
            if same_package { 38 } else { 32 } - if nested { 10 } else { 0 },
        );
    }

    let classes = &snapshot.classes;
    let visible = document.view.module.and_then(|m| classes.visible.get(m));
    let mut found: Vec<(i32, &str, usize)> = Vec::new();
    for (i, archive) in classes.library.archives.iter().enumerate() {
        if visible.is_some_and(|v| !v.contains(&(i as u32))) {
            continue;
        }
        for name in archive.type_names().filter(|n| !is_internal(n)) {
            let (package, simple) = name.rsplit_once('.').unwrap_or(("", name));
            let Some(fit) = fit(out.typed, simple).filter(|f| *f >= 60) else {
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
            let fit = fit(out.typed, decl.simple_name()).unwrap_or(0);
            offer(out, &decl, score - fit);
        }
    }
    total <= 120
}

/// What can follow `package.` in an import or a qualified name.
fn packages(snapshot: &Snapshot, document: &Document, package: &str, out: &mut Collector) {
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
    for name in snapshot
        .index
        .types()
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
            Some(t) if t.decl.flags.contains(Flags::PUBLIC) || t.unit().is_some() => {
                out.simple(10, name, "", kind_of(t.decl.kind))
            }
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
    }
}
