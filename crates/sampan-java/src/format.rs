//! Puts code into the usual shape, as IntelliJ IDEA does without any settings.
//!
//! Only the space between tokens changes, never the tokens. Line breaks stay
//! where somebody has put them, apart from those that belong to the structure:
//! each statement has its own line, and a block begins at the end of one.

use crate::syntax::{children, parse, text_of};
use std::ops::Range;
use tree_sitter::Node;

/// How code is indented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// Columns for each level.
    pub indent: usize,
    /// Columns for the lines that continue a statement.
    pub continuation: usize,
    /// The width of a tab, if tabs are used.
    pub tab: Option<usize>,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            indent: 4,
            continuation: 8,
            tab: None,
        }
    }
}

impl Style {
    /// What a text uses already.
    pub fn of(text: &str) -> Self {
        let (mut tabs, mut narrow, mut wide) = (0, 0, 0);
        for line in text.lines() {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            if line.starts_with('\t') {
                tabs += 1;
            } else if line[spaces..].starts_with('*') || line[spaces..].is_empty() {
                // The stars of a comment are one column further.
            } else if spaces % 4 == 2 {
                narrow += 1;
            } else if spaces > 0 {
                wide += 1;
            }
        }
        if tabs > narrow + wide {
            return Style {
                tab: Some(4),
                ..Default::default()
            };
        }
        // With two columns for each level, every other level has four.
        if narrow * 3 > wide {
            return Style {
                indent: 2,
                continuation: 4,
                tab: None,
            };
        }
        Style::default()
    }

    /// The white space that fills some columns.
    pub fn blank(&self, columns: usize) -> String {
        match self.tab {
            Some(width) => "\t".repeat(columns / width) + &" ".repeat(columns % width),
            None => " ".repeat(columns),
        }
    }

    pub fn width(&self, blank: &str) -> usize {
        let of = |c| if c == '\t' { self.tab.unwrap_or(4) } else { 1 };
        blank.chars().map(of).sum()
    }
}

/// What has to be replaced, in order. Nothing if the code cannot be read.
pub fn format(text: &str, style: &Style) -> Option<Vec<(Range<usize>, String)>> {
    let tree = parse(text);
    if tree.root_node().has_error() {
        return None;
    }
    // Long sums are deeply nested.
    std::thread::scope(|scope| {
        let work = || {
            let mut formatter = Formatter::new(text, *style);
            formatter.file(tree.root_node());
            formatter.edits
        };
        let thread = std::thread::Builder::new().stack_size(256 << 20);
        thread.spawn_scoped(scope, work).ok()?.join().ok()
    })
}

/// Whether a token may start a new line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Break {
    Never,
    /// Only where there is one already.
    Keep,
    Must,
}

/// What is wanted before the next token.
#[derive(Debug, Clone, Copy)]
struct Gap {
    line: Break,
    /// The column if it starts a line.
    indent: usize,
    /// At least that many empty lines.
    blank: usize,
}

/// More empty lines than that never stay.
const MAX_BLANK: usize = 2;

struct Formatter<'a> {
    text: &'a str,
    style: Style,
    edits: Vec<(Range<usize>, String)>,
    gap: Gap,
    before: Option<Node<'a>>,
    /// Where the last token ends in the text.
    end: usize,
    /// The indentation of the line that is being written, and how far it is.
    line: usize,
    column: usize,
    /// For every token the indentation of the line it starts, if it does.
    starts: Vec<Option<usize>>,
    /// Between `@formatter:off` and `@formatter:on`.
    off: bool,
}

fn is_comment(node: Node) -> bool {
    matches!(node.kind(), "line_comment" | "block_comment")
}

/// Nodes whose inside is not for us.
fn is_token(node: Node) -> bool {
    node.child_count() == 0
        || matches!(node.kind(), "string_literal" | "character_literal")
        || is_comment(node)
}

fn all_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

impl<'a> Formatter<'a> {
    fn new(text: &'a str, style: Style) -> Self {
        Formatter {
            text,
            style,
            edits: Vec::new(),
            gap: Gap {
                line: Break::Keep,
                indent: 0,
                blank: 0,
            },
            before: None,
            end: 0,
            line: 0,
            column: 0,
            starts: Vec::new(),
            off: false,
        }
    }

    fn want(&mut self, line: Break, indent: usize) {
        self.gap = Gap {
            line,
            indent,
            blank: 0,
        };
    }

    // ---- tokens --------------------------------------------------------

    /// Whether what begins with `node` gets a line of its own.
    fn starts_line(&self, node: Node) -> bool {
        let Some(before) = self.before else { return true };
        let has_break = self.text[self.end..node.start_byte()].contains('\n');
        // Who writes something next to a comment wants it there.
        let beside = is_comment(node) || before.kind() == "block_comment";
        match self.gap.line {
            _ if before.kind() == "line_comment" => true,
            Break::Never if !is_comment(node) || !has_break => false,
            Break::Must if !beside => true,
            _ => has_break,
        }
    }

    fn token(&mut self, node: Node<'a>) {
        let old = &self.text[self.end..node.start_byte()];
        let Some(before) = self.before else {
            return self.write(node, String::new(), old, true);
        };
        let gap = self.gap;
        if !self.starts_line(node) {
            let beside = is_comment(node) || before.kind() == "block_comment";
            let space = if beside && !old.contains('\n') {
                old.chars()
                    .count()
                    .max(usize::from(node.kind() == "line_comment"))
            } else {
                usize::from(self.has_space(before, node, old))
            };
            return self.write(node, " ".repeat(space), old, false);
        }
        let breaks = old.matches('\n').count();
        let blank = breaks.saturating_sub(1).min(MAX_BLANK).max(gap.blank);
        // Code that was commented out stays at the margin.
        let at_margin = node.kind() == "line_comment" && old.ends_with('\n');
        let indent = if at_margin { 0 } else { gap.indent };
        let new = "\n".repeat(blank + 1) + &self.style.blank(indent);
        self.line = indent;
        self.column = 0;
        self.write(node, new, old, true);
    }

    fn write(&mut self, node: Node<'a>, mut new: String, old: &str, starts: bool) {
        let comment = if is_comment(node) {
            text_of(node, self.text)
        } else {
            ""
        };
        if self.off {
            new = old.to_owned();
            if let Some((_, last)) = old.rsplit_once('\n') {
                self.line = self.style.width(last);
                self.column = 0;
            }
        }
        if comment.contains("@formatter:on") {
            self.off = false;
        } else if comment.contains("@formatter:off") {
            self.off = true;
        }
        if new != old {
            self.edits.push((self.end..node.start_byte(), new.clone()));
        }
        let last = new.rsplit('\n').next().unwrap_or("");
        self.column += self.style.width(last);
        let text = text_of(node, self.text);
        if starts && comment.starts_with("/*") && !self.off {
            self.align_comment(node);
        }
        match text.rsplit_once('\n') {
            Some((_, last)) => self.column = last.chars().count(),
            None => self.column += text.chars().count(),
        }
        self.end = node.end_byte();
        self.before = Some(node);
        self.starts.push(starts.then_some(self.line));
    }

    /// Moves the lines of a comment along with its start.
    fn align_comment(&mut self, node: Node) {
        let line_start = self.text[..node.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        let old_column = self.style.width(&self.text[line_start..node.start_byte()]);
        let mut at = node.start_byte();
        for (i, line) in text_of(node, self.text).split('\n').enumerate() {
            let rest = line.trim_start();
            if i > 0 && !rest.is_empty() {
                let blank = &line[..line.len() - rest.len()];
                let wanted = if rest.starts_with('*') {
                    self.style.blank(self.line) + " "
                } else if old_column == self.line {
                    blank.to_owned()
                } else {
                    let width = self.style.width(blank) + self.line;
                    self.style.blank(width.saturating_sub(old_column))
                };
                if wanted != blank {
                    self.edits.push((at..at + blank.len(), wanted));
                }
            }
            at += line.len() + 1;
        }
    }

    /// Whether there is a space between two tokens on the same line.
    fn has_space(&self, a: Node, b: Node, old: &str) -> bool {
        fn parent<'t>(n: Node<'t>) -> &'t str {
            n.parent().map_or("", |p| p.kind())
        }
        fn grandparent<'t>(n: Node<'t>) -> &'t str {
            n.parent().map_or("", parent)
        }
        let (in_a, in_b) = (parent(a), parent(b));
        let in_generics = |kind: &str| matches!(kind, "type_arguments" | "type_parameters");
        let in_values = |kind: &str| matches!(kind, "array_initializer" | "element_value_array_initializer");
        match b.kind() {
            // `for (; ; )`
            ";" if a.kind() == ";" => return in_b == "for_statement",
            // A loop without a body.
            ";" if a.kind() == ")"
                && matches!(
                    in_b,
                    "while_statement" | "for_statement" | "enhanced_for_statement" | "if_statement"
                ) =>
            {
                return !old.is_empty();
            }
            ";" | "," | "]" | "[" | "." | "..." | "::" => return false,
            ")" => return a.kind() == ";" && in_b == "for_statement",
            ":" => return !matches!(in_b, "switch_block_statement_group" | "labeled_statement"),
            "++" | "--" if in_b == "update_expression" && b.prev_sibling().is_some() => return false,
            "(" => match in_b {
                "argument_list"
                | "annotation_argument_list"
                | "annotation_type_element_declaration"
                | "record_pattern_body" => return false,
                "formal_parameters" if grandparent(b) != "lambda_expression" => return false,
                _ => {}
            },
            "<" if in_b == "type_parameters" => {
                return matches!(grandparent(b), "method_declaration" | "constructor_declaration");
            }
            "<" if in_b == "type_arguments" => return a.kind() == "new",
            ">" if in_generics(in_b) => return false,
            "{" if in_values(in_b) => return !matches!(a.kind(), "]" | "(" | "{" | ">"),
            "}" if in_values(in_b) => return false,
            "}" => return a.kind() != "{" && !old.is_empty(),
            _ => {}
        }
        match a.kind() {
            "(" | "[" | "." | "::" | "@" | "~" => false,
            "!" => false,
            "{" if in_values(in_a) => false,
            "{" => !old.is_empty(),
            "<" if in_generics(in_a) => false,
            ">" if in_a == "type_arguments" => {
                let owner = grandparent(a);
                owner == "generic_type"
                    || !matches!(
                        b.kind(),
                        "identifier" | "type_identifier" | "this" | "super" | "new"
                    )
            }
            sign @ ("+" | "-") if in_a == "unary_expression" => b.kind().starts_with(sign),
            "++" | "--" if in_a == "update_expression" && a.prev_sibling().is_none() => false,
            _ => true,
        }
    }

    // ---- files and bodies ------------------------------------------------

    fn file(&mut self, root: Node<'a>) {
        let items = all_children(root);
        let is_import = |n: Option<&Node>| n.is_some_and(|n| n.kind() == "import_declaration");
        let mut last: Option<Node> = None;
        let mut after_comment = false;
        for (i, item) in items.iter().enumerate() {
            let next = items[i..].iter().find(|n| !is_comment(**n));
            let apart = match last {
                None => false,
                Some(last) if last.kind() == "package_declaration" => true,
                Some(last) => !is_import(Some(&last)) || !is_import(next),
            };
            self.want(Break::Must, 0);
            let is_stray = item.kind() == ";";
            self.gap.blank = usize::from(apart && !after_comment && !is_stray && next.is_some());
            self.statement(*item);
            after_comment = is_comment(*item) && self.starts.last().is_some_and(Option::is_some);
            if !is_comment(*item) {
                last = Some(*item);
            }
        }
        let rest = &self.text[self.end..];
        let wanted = if rest.contains('\n') { "\n" } else { "" };
        if rest != wanted && !self.off {
            self.edits.push((self.end..self.text.len(), wanted.to_owned()));
        }
    }

    /// The empty lines that belong between two members of a class.
    fn between_members(last: Option<Node>, next: Option<&Node>) -> usize {
        let is_big = |n: Node| {
            !matches!(
                n.kind(),
                "field_declaration"
                    | "constant_declaration"
                    | "annotation_type_element_declaration"
                    | ";"
                    | "enum_constant"
            )
        };
        match (last, next) {
            (Some(a), Some(b)) => usize::from((is_big(a) || is_big(*b)) && b.kind() != ";"),
            _ => 0,
        }
    }

    /// `{`, members and `}`. `base` is where the line with the declaration starts.
    fn class_body(&mut self, node: Node<'a>, base: usize) {
        let items = all_children(node);
        self.want(Break::Never, base);
        self.token(items[0]);
        self.members(None, &items[1..items.len() - 1], base + self.style.indent);
        self.want(
            if items.len() == 2 {
                Break::Keep
            } else {
                Break::Must
            },
            base,
        );
        self.token(items[items.len() - 1]);
    }

    /// `last` is what is there before.
    fn members(&mut self, mut last: Option<Node<'a>>, items: &[Node<'a>], indent: usize) {
        let mut after_comment = false;
        for (i, item) in items.iter().enumerate() {
            let next = items[i..].iter().find(|n| !is_comment(**n));
            let is_stray = item.kind() == ";";
            self.want(if is_stray { Break::Keep } else { Break::Must }, indent);
            // A comment is as far away as what it belongs to.
            if !after_comment {
                self.gap.blank = Self::between_members(last, next);
            }
            let is_beside = is_comment(*item) && !self.starts_line(*item);
            self.statement(*item);
            after_comment = is_comment(*item) && !is_beside;
            if !is_comment(*item) {
                last = Some(*item);
            }
        }
    }

    fn enum_body(&mut self, node: Node<'a>, base: usize) {
        let indent = base + self.style.indent;
        let has_members = children(node).any(|c| c.kind() == "enum_body_declarations");
        for item in all_children(node) {
            match item.kind() {
                "{" => self.want(Break::Never, base),
                "}" => self.want(if has_members { Break::Must } else { Break::Keep }, base),
                "enum_body_declarations" => {
                    let items = all_children(item);
                    self.want(Break::Keep, indent);
                    self.token(items[0]);
                    self.members(Some(items[0]), &items[1..], indent);
                    continue;
                }
                _ => self.want(Break::Keep, indent),
            }
            self.node(item, indent);
        }
    }

    /// `{`, statements and `}`.
    fn block(&mut self, node: Node<'a>, base: usize) {
        let items = all_children(node);
        self.token(items[0]);
        for item in &items[1..items.len() - 1] {
            self.want(Break::Must, base + self.style.indent);
            self.statement(*item);
        }
        self.want(
            if items.len() == 2 {
                Break::Keep
            } else {
                Break::Must
            },
            base,
        );
        self.token(items[items.len() - 1]);
    }

    fn switch_block(&mut self, node: Node<'a>, base: usize) {
        let indent = base + self.style.indent;
        let inner = indent + self.style.indent;
        for item in all_children(node) {
            match item.kind() {
                "{" => {
                    self.want(Break::Never, base);
                    self.token(item);
                }
                "}" => {
                    self.want(Break::Must, base);
                    self.token(item);
                }
                "switch_block_statement_group" => {
                    for part in all_children(item) {
                        match part.kind() {
                            "switch_label" => {
                                self.want(Break::Must, indent);
                                self.node(part, indent + self.style.continuation);
                            }
                            ":" => {
                                self.want(Break::Never, indent);
                                self.token(part);
                            }
                            // `case 1: {`
                            "block" if !self.text[self.end..part.start_byte()].contains('\n') => {
                                self.want(Break::Never, indent);
                                self.block(part, indent);
                            }
                            _ => {
                                self.want(Break::Must, inner);
                                self.statement(part);
                            }
                        }
                    }
                }
                // A comment after the last statement of a case belongs to it, if
                // it was written there.
                "line_comment" | "block_comment" => {
                    let deep = self.before.is_some_and(|b| b.kind() != "{") && {
                        let start = self.text[..item.start_byte()].rfind('\n').map_or(0, |i| i + 1);
                        let next = item.next_named_sibling().filter(|n| !is_comment(*n));
                        next.is_none_or(|n| {
                            n.start_position().column < self.text[start..item.start_byte()].len()
                        })
                    };
                    self.want(Break::Must, if deep { inner } else { indent });
                    self.token(item);
                }
                _ => {
                    self.want(Break::Must, indent);
                    self.statement(item);
                }
            }
        }
    }

    // ---- statements and declarations ---------------------------------------

    /// The indentation of the line on which something starts now.
    fn level(&self, node: Node) -> usize {
        if self.starts_line(node) {
            self.gap.indent
        } else {
            self.line
        }
    }

    /// The statement after `if (...)` and the like.
    fn nested(&mut self, node: Node<'a>, own: usize) {
        match node.kind() {
            "block" => {
                self.want(Break::Never, own);
                self.block(node, own);
            }
            ";" => {
                self.want(Break::Keep, own + self.style.indent);
                self.token(node);
            }
            _ => {
                self.want(Break::Keep, own + self.style.indent);
                self.statement(node);
            }
        }
    }

    /// Something that starts where `gap` says, with its own level.
    fn statement(&mut self, node: Node<'a>) {
        if is_token(node) {
            return self.token(node);
        }
        match node.kind() {
            "block" | "constructor_body" => {
                let base = self.gap.indent;
                self.block(node, base);
            }
            "if_statement" => self.if_statement(node, None),
            "switch_expression" => self.with_bodies(node),
            "modifiers" => unreachable!("modifiers belong to a declaration"),
            kind if kind.ends_with("_declaration") || kind == "static_initializer" => self.declaration(node),
            _ => self.with_bodies(node),
        }
    }

    fn if_statement(&mut self, node: Node<'a>, outer: Option<usize>) {
        let items = all_children(node);
        let own = outer.unwrap_or_else(|| self.level(node));
        self.token(items[0]);
        let mut after_else = false;
        for item in &items[1..] {
            match item.kind() {
                "parenthesized_expression" => {
                    self.want(Break::Never, own);
                    self.node(*item, own + self.style.continuation);
                }
                "else" => {
                    let after_block = self.before.is_some_and(|b| b.kind() == "}");
                    self.want(if after_block { Break::Never } else { Break::Must }, own);
                    self.token(*item);
                    after_else = true;
                }
                "if_statement" if after_else => {
                    self.want(Break::Never, own);
                    self.if_statement(*item, Some(own));
                }
                "line_comment" | "block_comment" => {
                    self.want(Break::Keep, own);
                    self.token(*item);
                }
                _ => self.nested(*item, own),
            }
        }
    }

    /// Statements that may have blocks: loops, `try`, `return` and all others.
    fn with_bodies(&mut self, node: Node<'a>) {
        let items = all_children(node);
        let more = self.style.continuation;
        let own = self.level(node);
        let is_label = node.kind() == "labeled_statement";
        self.node(items[0], own + more);
        for (i, item) in items.iter().enumerate().skip(1) {
            let body = node.child_by_field_name("body") == Some(*item);
            match item.kind() {
                _ if is_label && item.kind() != ":" => {
                    self.want(Break::Keep, own);
                    self.statement(*item);
                }
                "block" => self.nested(*item, own),
                "switch_block" => self.switch_block(*item, own),
                _ if body => self.nested(*item, own),
                "catch_clause" | "finally_clause" => {
                    self.want(Break::Never, own);
                    self.clause(*item, own);
                }
                "line_comment" | "block_comment" => {
                    self.want(Break::Keep, own);
                    self.token(*item);
                }
                "while" if node.kind() == "do_statement" => {
                    let after_block = self.before.is_some_and(|b| b.kind() == "}");
                    self.want(if after_block { Break::Never } else { Break::Must }, own);
                    self.token(*item);
                }
                "(" => {
                    self.want(Break::Never, own);
                    self.token(*item);
                    let end = items
                        .iter()
                        .position(|n| n.kind() == ")")
                        .expect("there is no error");
                    self.aligned(&items[i + 1..end], own);
                    self.want(Break::Keep, own);
                    self.token(items[end]);
                    return self.rest_of_loop(&items[end + 1..], own);
                }
                _ => {
                    self.want(Break::Keep, own + more);
                    self.node(*item, own + more);
                }
            }
        }
    }

    fn rest_of_loop(&mut self, items: &[Node<'a>], own: usize) {
        for item in items {
            if is_comment(*item) {
                self.want(Break::Keep, own);
                self.token(*item);
            } else {
                self.nested(*item, own);
            }
        }
    }

    /// `catch (...) {}` or `finally {}`
    fn clause(&mut self, node: Node<'a>, own: usize) {
        let more = own + self.style.continuation;
        for (i, item) in all_children(node).into_iter().enumerate() {
            match item.kind() {
                "block" => {
                    self.nested(item, own);
                    continue;
                }
                _ if i == 0 => {}
                "catch_formal_parameter" => self.want(Break::Keep, more),
                _ => self.want(Break::Never, own),
            }
            self.node(item, more);
        }
    }

    /// Classes, methods and fields.
    fn declaration(&mut self, node: Node<'a>) {
        let more = self.style.continuation;
        let own = self.level(node);
        let wraps = node.kind() != "local_variable_declaration";
        // `@Override` has a line of its own, `@Nullable` after `public` does not.
        let after_annotation = if wraps { Break::Must } else { Break::Keep };
        let mut after = false;
        let mut is_first = true;
        for item in all_children(node) {
            let parts = match item.kind() {
                "modifiers" => all_children(item),
                _ => vec![item],
            };
            for part in parts {
                let is_annotation = part.kind().ends_with("annotation");
                if !std::mem::take(&mut is_first) {
                    match after {
                        true => self.want(after_annotation, own),
                        false => self.want(Break::Keep, own + more),
                    }
                    after &= is_annotation || is_comment(part);
                } else {
                    after = is_annotation;
                }
                match part.kind() {
                    "class_body" | "interface_body" | "annotation_type_body" => self.class_body(part, own),
                    "enum_body" => self.enum_body(part, own),
                    "block" | "constructor_body" | "module_body" => {
                        self.gap.line = Break::Never;
                        self.gap.indent = own;
                        self.block(part, own);
                    }
                    _ => self.node(part, own + more),
                }
            }
        }
    }

    // ---- expressions and everything else -------------------------------------

    /// Parts of a list in parentheses, below each other if the first one is
    /// next to the parenthesis.
    fn aligned(&mut self, items: &[Node<'a>], base: usize) {
        let more = base + self.style.continuation;
        let mut indent = more;
        for (i, item) in items.iter().enumerate() {
            self.want(Break::Keep, indent);
            let column = self.column;
            let first = self.starts.len();
            if item.kind() == "local_variable_declaration" {
                self.statement(*item);
            } else {
                self.node(*item, indent + self.style.continuation);
            }
            if i == 0 && self.starts[first].is_none() {
                indent = column;
            }
        }
    }

    /// Anything inside of a statement. `more` is for tokens that start a line.
    fn node(&mut self, node: Node<'a>, more: usize) {
        if is_token(node) {
            return self.token(node);
        }
        match node.kind() {
            "argument_list"
            | "annotation_argument_list"
            | "array_initializer"
            | "element_value_array_initializer"
            | "parenthesized_expression"
            | "record_pattern_body" => self.enclosed(node),
            "formal_parameters" | "resource_specification" | "inferred_parameters" => {
                let items = all_children(node);
                let in_lambda = node.parent().is_some_and(|p| p.kind() == "lambda_expression");
                if !in_lambda {
                    self.gap.line = Break::Never;
                }
                self.token(items[0]);
                let base = self.line;
                self.aligned(&items[1..items.len() - 1], base);
                self.want(Break::Keep, base);
                self.token(items[items.len() - 1]);
            }
            "block" => {
                self.gap.line = Break::Never;
                let base = self.line;
                self.block(node, base);
            }
            "class_body" => {
                let base = self.line;
                self.class_body(node, base);
            }
            "switch_block" => {
                let base = self.line;
                self.switch_block(node, base);
            }
            kind => {
                let outer = self.gap.indent;
                let at = self.starts.len();
                let mut more = more;
                let mut after_annotation = false;
                for (i, item) in all_children(node).into_iter().enumerate() {
                    if i > 0 {
                        self.want(Break::Keep, if after_annotation { outer } else { more });
                    }
                    self.node(item, more);
                    // What starts a line has its own level below it.
                    if i == 0
                        && let Some(own) = self.starts[at]
                    {
                        more = more.max(own + self.style.continuation);
                    }
                    after_annotation = match item.kind() {
                        "modifiers" => children(item)
                            .last()
                            .is_some_and(|l| l.kind().ends_with("annotation")),
                        inner => kind == "modifiers" && inner.ends_with("annotation"),
                    };
                }
            }
        }
    }

    /// `(...)` or `{...}` around expressions.
    fn enclosed(&mut self, node: Node<'a>) {
        let items = all_children(node);
        self.token(items[0]);
        let base = self.line;
        let inner = base + self.style.continuation;
        for item in &items[1..items.len() - 1] {
            self.want(Break::Keep, inner);
            self.node(*item, inner);
        }
        self.want(Break::Keep, base);
        self.token(items[items.len() - 1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formatted(text: &str, style: &Style) -> String {
        let mut out = text.to_owned();
        for (range, new) in format(text, style).expect("it can be read").into_iter().rev() {
            out.replace_range(range, &new);
        }
        out
    }

    fn check(before: &str, after: &str) {
        let style = Style::default();
        let once = formatted(before, &style);
        assert_eq!(once, after, "\n{once}");
        assert_eq!(formatted(&once, &style), once, "once is enough");
    }

    #[test]
    fn statements_and_blocks() {
        check(
            "package a;\nimport b.C;\nclass A{int x=1;void f(){if(x>0){x--;}else x ++;\nfor(int i=0;i<3;i++)f();while(true){}}\n\n\n\n\n  int y;}",
            "package a;\n\nimport b.C;\n\nclass A {\n    int x = 1;\n\n    void f() {\n        if (x > 0) {\n            x--;\n        } else x++;\n        for (int i = 0; i < 3; i++) f();\n        while (true) {}\n    }\n\n\n    int y;\n}",
        );
        check(
            "class A {\n  void f()\n  {\n    try\n    {\n      g();\n    }\n    catch(X|Y e)\n    {\n    }\n    finally {h();}\n    do { i(); } while(x);\n  }\n}\n",
            "class A {\n    void f() {\n        try {\n            g();\n        } catch (X | Y e) {\n        } finally {\n            h();\n        }\n        do {\n            i();\n        } while (x);\n    }\n}\n",
        );
        check(
            "class A { int f(int x) { switch(x){case 1:case 2: return 1; case 3: { x++; break; }\n // other\n default: } return switch(x){case 1->2; default->{yield 3;}}; } }",
            "class A {\n    int f(int x) {\n        switch (x) {\n            case 1:\n            case 2:\n                return 1;\n            case 3: {\n                x++;\n                break;\n            }\n            // other\n            default:\n        }\n        return switch (x) {\n            case 1 -> 2;\n            default -> {\n                yield 3;\n            }\n        };\n    }\n}",
        );
    }

    #[test]
    fn lines_that_go_on() {
        check(
            "class A {\n    Object f() {\n      return list.stream()\n      .filter(x -> {\n      return x;\n      })\n      .map(a,\n      b)\n      .toList();\n    }\n}\n",
            "class A {\n    Object f() {\n        return list.stream()\n                .filter(x -> {\n                    return x;\n                })\n                .map(a,\n                        b)\n                .toList();\n    }\n}\n",
        );
        check(
            "class A {\n    void f(int a,\n    int b) {\n    g(a,\n    new Runnable() {\n    public void run() {}\n    });\n    if (a\n    && b) return;\n    String s =\n    a\n    + b;\n    }\n}\n",
            "class A {\n    void f(int a,\n           int b) {\n        g(a,\n                new Runnable() {\n                    public void run() {}\n                });\n        if (a\n                && b) return;\n        String s =\n                a\n                        + b;\n    }\n}\n",
        );
        check(
            "class A {\n    String[] a = {\n    \"x\", \"y\"\n    };\n    int[] b = new int[] { 1,2 };\n}\n",
            "class A {\n    String[] a = {\n            \"x\", \"y\"\n    };\n    int[] b = new int[]{1, 2};\n}\n",
        );
    }

    #[test]
    fn spaces() {
        check(
            "class A<T extends B&C>{<X>Map<String,List<X>>f(X...x){return(int)-x[0]+ - - 1*(a?b:c);}}",
            "class A<T extends B & C> {\n    <X> Map<String, List<X>> f(X... x) {\n        return (int) -x[0] + - -1 * (a ? b : c);\n    }\n}",
        );
        check(
            "@A(x=1,y={\"a\" , \"b\"}) class B { @Override public void f ( final @N int a ) { this . <T> g(  ) ; h=A :: new; for(;;) ; } @X private int c; public @N int d; }",
            "@A(x = 1, y = {\"a\", \"b\"})\nclass B {\n    @Override\n    public void f(final @N int a) {\n        this.<T>g();\n        h = A::new;\n        for (; ; ) ;\n    }\n\n    @X\n    private int c;\n    public @N int d;\n}",
        );
    }

    #[test]
    fn comments() {
        check(
            "/* c */\npackage a;\nclass A {// x\n  int a;    // aligned\n//  int old;\n\t/**\n\t* Doc.\n\t*/\n  void f(/* none */) {\n    g(); /* y */ h();\n  }\n  // end\n}\n",
            "/* c */\npackage a;\n\nclass A { // x\n    int a;    // aligned\n\n//  int old;\n    /**\n     * Doc.\n     */\n    void f(/* none */) {\n        g(); /* y */ h();\n    }\n    // end\n}\n",
        );
        let off =
            "class A {\n    // @formatter:off\n    int   a  =  1;\n    // @formatter:on\n    int b = 1;\n}\n";
        check(&off.replace("b = 1", "b=1"), off);
    }

    #[test]
    fn enums_and_annotations() {
        check(
            "enum E { A, B(1){ void x(){} };\nint c; E(){} }\nenum F {A,B}\n@interface G{int value()default 1;String[]x()default{};}\n",
            "enum E { A, B(1) {\n    void x() {}\n};\n    int c;\n\n    E() {}\n}\n\nenum F {A, B}\n\n@interface G {\n    int value() default 1;\n    String[] x() default {};\n}\n",
        );
    }

    #[test]
    fn styles() {
        let two = "class A {\n  int a;\n  void f() {\n    g();\n  }\n}\n";
        assert_eq!(Style::of(two).indent, 2);
        assert_eq!(Style::of(&two.replace("  ", "    ")), Style::default());
        let tabs = two.replace("  ", "\t");
        assert_eq!(
            formatted(&tabs, &Style::of(&tabs)),
            tabs.replace("\tvoid", "\n\tvoid")
        );
    }

    #[test]
    fn code_with_mistakes_is_left_alone() {
        assert_eq!(format("class A { int = 1; }", &Style::default()), None);
    }
}
