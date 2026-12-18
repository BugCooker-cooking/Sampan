//! What a debugger wants to know about source code: where it can stop, what
//! the pointer is on, and which variables a line uses. Lines count from 0.

use crate::syntax::{child_of_kind, children, text_of, type_kind};
use std::collections::BTreeSet;
use std::ops::Range;
use tree_sitter::{Node, Point, Tree};

/// Where a breakpoint can go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub line: u32,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Line,
    /// The start of a method, which is `<init>` for constructors.
    Method {
        name: String,
        last_line: u32,
    },
    /// Every change of a field. The type is named as in `com.acme.Order.Item`.
    Field {
        owner: String,
        name: String,
    },
}

/// Finds the place that is meant by a line: the line itself, or the next one
/// with code in the same method. `exact` are the lines that have code according
/// to the compiler, if that is known.
pub fn place(text: &str, tree: &Tree, line: u32, exact: Option<&BTreeSet<u32>>) -> Option<Place> {
    let here = |node: Node| node.start_position().row as u32 == line;
    let mut body = None;
    let mut is_constant = false;
    let mut node = first_on_line(tree.root_node(), text, line)?;
    loop {
        match node.kind() {
            "enum_constant" => is_constant = true,
            "field_declaration" if here(node) => {
                let declarator = child_of_kind(node, "variable_declarator")?;
                let name = declarator.child_by_field_name("name")?;
                return Some(Place {
                    line,
                    what: What::Field {
                        owner: type_around(node, text)?,
                        name: text_of(name, text).to_owned(),
                    },
                });
            }
            "lambda_expression" | "static_initializer" => body = body.or(Some(node)),
            "block" if node.parent().is_some_and(|p| p.kind() == "class_body") => body = body.or(Some(node)),
            "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => {
                let code = node.child_by_field_name("body")?;
                let name = node.child_by_field_name("name")?;
                let last_line = node.end_position().row as u32;
                let declared = name.start_position().row as u32;
                let in_head = (node.start_position().row as u32..=declared).contains(&line);
                // A method in a single line has nothing but that line.
                if body.is_none() && in_head && last_line > code.start_position().row as u32 {
                    let name = match node.kind() {
                        "method_declaration" => text_of(name, text),
                        _ => "<init>",
                    };
                    return Some(Place {
                        line: declared,
                        what: What::Method {
                            name: name.to_owned(),
                            last_line,
                        },
                    });
                }
                body = body.or(Some(node));
            }
            _ => {}
        }
        match node.parent() {
            Some(parent) => node = parent,
            None => break,
        }
    }
    let Some(body) = body else {
        let has_code = is_constant && exact.is_some_and(|lines| lines.contains(&line));
        return has_code.then_some(Place {
            line,
            what: What::Line,
        });
    };
    let last = body.end_position().row as u32;
    let guessed;
    let lines = match exact {
        Some(lines) => lines,
        None => {
            let mut found = BTreeSet::new();
            lines_with_code(body, &mut found);
            guessed = found;
            &guessed
        }
    };
    let found = lines.range(line..=last).next();
    found.map(|line| Place {
        line: *line,
        what: What::Line,
    })
}

/// Where an expression can be put so that it sees what the code in a line
/// sees: before a statement, or in place of the body of a lambda.
pub fn room_at(text: &str, tree: &Tree, line: u32, in_lambda: bool) -> Option<Range<usize>> {
    let first = first_on_line(tree.root_node(), text, line)?;
    if in_lambda && let Some(body) = short_lambda(tree.root_node(), line) {
        return Some(body);
    }
    let mut node = first;
    loop {
        let parent = node.parent()?;
        if matches!(
            parent.kind(),
            "block" | "constructor_body" | "switch_block_statement_group"
        ) {
            return Some(node.start_byte()..node.start_byte());
        }
        node = parent;
    }
}

/// The body of the first lambda in a line that has no braces.
fn short_lambda(node: Node, line: u32) -> Option<Range<usize>> {
    let row = line as usize;
    if node.start_position().row > row || node.end_position().row < row {
        return None;
    }
    if node.kind() == "lambda_expression"
        && let Some(body) = node.child_by_field_name("body")
        && body.kind() != "block"
        && body.start_position().row == row
    {
        return Some(body.byte_range());
    }
    children(node).find_map(|child| short_lambda(child, line))
}

/// The innermost node that contains the start of a line.
fn first_on_line<'t>(root: Node<'t>, text: &str, line: u32) -> Option<Node<'t>> {
    let content = text.split('\n').nth(line as usize)?;
    let indent = content.len() - content.trim_start().len();
    let point = Point::new(line as usize, indent);
    root.descendant_for_point_range(point, point)
}

/// `com.acme.Order.Item` for something declared there. `None` inside of
/// anonymous and local classes, which have no such name.
fn type_around(node: Node, text: &str) -> Option<String> {
    let mut names = Vec::new();
    let mut at = node.parent();
    while let Some(n) = at {
        if type_kind(n).is_some() {
            names.push(text_of(n.child_by_field_name("name")?, text));
        } else if matches!(n.kind(), "object_creation_expression" | "block" | "enum_constant") {
            return None;
        } else if n.kind() == "program" {
            let package = child_of_kind(n, "package_declaration")
                .and_then(|p| children(p).find(|c| matches!(c.kind(), "scoped_identifier" | "identifier")));
            names.extend(package.map(|p| text_of(p, text)));
        }
        at = n.parent();
    }
    names.reverse();
    Some(names.join("."))
}

/// Guesses for which lines the compiler will make code.
fn lines_with_code(node: Node, out: &mut BTreeSet<u32>) {
    let first = node.start_position().row as u32;
    let last = node.end_position().row as u32;
    match node.kind() {
        "local_variable_declaration" => {
            let values = children(node).filter_map(|d| d.child_by_field_name("value"));
            out.extend(values.map(|v| v.start_position().row as u32));
        }
        "expression_statement"
        | "return_statement"
        | "if_statement"
        | "while_statement"
        | "for_statement"
        | "enhanced_for_statement"
        | "switch_expression"
        | "throw_statement"
        | "yield_statement"
        | "break_statement"
        | "continue_statement"
        | "assert_statement"
        | "synchronized_statement"
        | "catch_clause"
        | "resource"
        | "explicit_constructor_invocation"
        | "object_creation_expression" => {
            out.insert(first);
        }
        "method_invocation" => {
            out.extend(
                node.child_by_field_name("name")
                    .map(|n| n.start_position().row as u32),
            );
        }
        "lambda_expression" => {
            if let Some(body) = node.child_by_field_name("body") {
                let is_block = body.kind() == "block";
                out.insert(if is_block {
                    last
                } else {
                    body.start_position().row as u32
                });
            }
        }
        // A method without a result returns at its closing brace.
        "method_declaration" => {
            let returns = node
                .child_by_field_name("type")
                .is_none_or(|t| t.kind() != "void_type");
            if !returns {
                out.insert(last);
            }
        }
        "constructor_declaration" | "compact_constructor_declaration" | "static_initializer" => {
            out.insert(last);
        }
        // Classes inside of a method have code of their own.
        _ => {}
    }
    for child in children(node) {
        lines_with_code(child, out);
    }
}

/// Whether lambdas start in a line, so that stopping there can mean several
/// things.
pub fn has_lambda(tree: &Tree, line: u32) -> bool {
    fn search(node: Node, line: u32) -> bool {
        let (first, last) = (node.start_position().row as u32, node.end_position().row as u32);
        (first..=last).contains(&line)
            && (node.kind() == "lambda_expression" && first == line && has_code_of_its_own(node, line)
                || children(node).any(|c| search(c, line)))
    }
    // A body that begins in the next line has lines for breakpoints itself.
    fn has_code_of_its_own(lambda: Node, line: u32) -> bool {
        lambda.child_by_field_name("body").is_some_and(|body| {
            body.kind() != "block" && body.start_position().row as u32 == line
                || children(body).any(|c| c.start_position().row as u32 == line)
        })
    }
    search(tree.root_node(), line)
}

/// The expression around a position whose value can be shown without running
/// anything: a name, or fields of one.
pub fn expression_at(text: &str, tree: &Tree, offset: usize) -> Option<Range<usize>> {
    let node = tree
        .root_node()
        .descendant_for_byte_range(offset, offset)
        .filter(|n| matches!(n.kind(), "identifier" | "this"))
        .or_else(|| {
            let before = offset.checked_sub(1)?;
            let node = tree.root_node().descendant_for_byte_range(before, before)?;
            matches!(node.kind(), "identifier" | "this").then_some(node)
        })?;
    let parent = node.parent()?;
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    match parent.kind() {
        "field_access" if is("field") => is_plain(parent).then(|| parent.byte_range()),
        "method_invocation" | "method_reference" if is("name") => None,
        // Names that are not those of variables.
        "scoped_identifier"
        | "package_declaration"
        | "import_declaration"
        | "method_declaration"
        | "constructor_declaration"
        | "class_declaration"
        | "interface_declaration"
        | "enum_declaration"
        | "record_declaration"
        | "annotation"
        | "marker_annotation"
        | "element_value_pair"
        | "labeled_statement"
        | "break_statement"
        | "continue_statement"
        | "enum_constant" => None,
        _ => Some(node.byte_range()),
    }
    .filter(|range| text.get(range.clone()).is_some())
}

fn is_plain(node: Node) -> bool {
    match node.kind() {
        "identifier" | "this" | "super" => true,
        "field_access" => children(node).all(is_plain),
        _ => false,
    }
}

fn is_callable(node: Node) -> bool {
    matches!(
        node.kind(),
        "method_declaration"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "static_initializer"
            | "lambda_expression"
    )
}

/// Whether a local variable can exist while the program is in a line: the
/// method or lambda that declares it has to contain the line.
pub fn can_be_alive(tree: &Tree, declared: usize, line: u32) -> bool {
    let mut node = tree.root_node().descendant_for_byte_range(declared, declared);
    while let Some(n) = node {
        if is_callable(n) {
            return (n.start_position().row..=n.end_position().row).contains(&(line as usize));
        }
        node = n.parent();
    }
    false
}

/// Where the code around a line uses variables, from the start of the method
/// down to that line. Only the first use of a name in each line counts.
pub fn used_variables<'t>(text: &str, tree: &'t Tree, line: u32) -> Vec<Node<'t>> {
    let mut node = first_on_line(tree.root_node(), text, line);
    while let Some(n) = node.filter(|n| !is_callable(*n)) {
        node = n.parent();
    }
    let mut out = Vec::new();
    if let Some(scope) = node {
        collect_variables(scope, text, line, &mut out);
    }
    out
}

fn collect_variables<'t>(node: Node<'t>, text: &str, up_to: u32, out: &mut Vec<Node<'t>>) {
    let row = node.start_position().row;
    if row > up_to as usize {
        return;
    }
    // What a lambda or a class inside of the method does happens elsewhere.
    let ends_before = node.end_position().row < up_to as usize;
    if ends_before && matches!(node.kind(), "lambda_expression" | "class_body") {
        return;
    }
    if node.kind() == "identifier" && is_variable(node) {
        let is_known = |n: &Node| n.start_position().row == row && text_of(*n, text) == text_of(node, text);
        if !out.iter().rev().any(is_known) {
            out.push(node);
        }
    }
    for child in children(node) {
        collect_variables(child, text, up_to, out);
    }
}

fn is_variable(node: Node) -> bool {
    let Some(parent) = node.parent() else { return false };
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    match parent.kind() {
        "method_invocation" | "method_declaration" | "constructor_declaration" => !is("name"),
        "field_access" => !is("field"),
        "annotation" | "marker_annotation" | "element_value_pair" | "scoped_identifier"
        | "labeled_statement" | "break_statement" | "continue_statement" | "method_reference" => false,
        _ => true,
    }
}

/// What has to be known about the surroundings to write a method.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Surroundings {
    pub in_interface: bool,
    /// The type parameters of the method around the line: `<T extends Order>`.
    pub type_params: String,
}

/// Adds a method to the type that contains a line. Everything stays in its
/// line, so that messages about the new code can be told from others. `owner`
/// is the name of the type, if it has one.
pub fn add_method(
    text: &str,
    tree: &Tree,
    line: u32,
    owner: Option<&str>,
    method: impl FnOnce(&Surroundings) -> String,
) -> Option<String> {
    let mut around = Surroundings::default();
    let mut node = first_on_line(tree.root_node(), text, line)?;
    let body = loop {
        match node.kind() {
            "method_declaration" | "constructor_declaration" if around.type_params.is_empty() => {
                if let Some(params) = node.child_by_field_name("type_parameters") {
                    around.type_params = text_of(params, text).to_owned();
                }
            }
            // An anonymous class.
            "class_body" if node.parent()?.kind() == "object_creation_expression" => {
                if owner.is_none() {
                    break node;
                }
            }
            _ if type_kind(node).is_some() => {
                let name = node.child_by_field_name("name")?;
                let is_owner = owner.is_none_or(|o| o.rsplit('.').next() == Some(text_of(name, text)));
                if is_owner {
                    around.in_interface = node.kind() == "interface_declaration";
                    break node.child_by_field_name("body")?;
                }
                around.type_params.clear();
            }
            _ => {}
        }
        node = node.parent()?;
    };
    let end = body.end_byte() - 1;
    // The constants of an enum end with a semicolon only if something follows.
    let separator = match body.kind() {
        "enum_body" if child_of_kind(body, "enum_body_declarations").is_none() => ";",
        _ => "",
    };
    let method = method(&around);
    Some(format!("{}{separator} {method} {}", &text[..end], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;

    const CODE: &str = r#"package shop;

import java.util.List;

public class Service {
    private final int limit = 3;
    private String name;

    // A comment.
    public int total(List<Order> orders) {
        int sum;

        // Another one.
        for (Order order : orders) {
            sum += order.total();
        }
        Runnable later = () -> {
            System.out.println(name);
        };
        return orders.stream()
            .mapToInt(o -> o.total())
            .sum();
    }

    abstract int nothing();

    int limit() { return this.limit; }

    static class Inner<T> {
        long count;

        <K> Inner(K key) {
            count = key.hashCode() + new Object() {
                int own = 5;
                int get() {
                    return own;
                }
            }.get();
        }
    }

    enum Color { RED, GREEN }
}
"#;

    fn line_of(part: &str) -> u32 {
        let at = CODE.find(part).unwrap();
        CODE[..at].matches('\n').count() as u32
    }

    fn at(line: u32) -> Option<(String, What)> {
        let found = place(CODE, &parse(CODE), line, None)?;
        let text = CODE.lines().nth(found.line as usize).unwrap().trim().to_owned();
        Some((text, found.what))
    }

    #[test]
    fn expressions_find_room_next_to_the_code() {
        let tree = parse(CODE);
        let before = |line: u32, in_lambda: bool| {
            let room = room_at(CODE, &tree, line - 1, in_lambda)?;
            let end = CODE[room.start..].find('\n').unwrap_or(0);
            Some((CODE[room.clone()].to_owned(), &CODE[room.start..room.start + end]))
        };
        let line = |part: &str| {
            let at = CODE.find(part).expect("in the code");
            CODE[..at].matches('\n').count() as u32 + 1
        };
        let statement = |code| Some((String::new(), code));
        assert_eq!(before(line("sum += "), false), statement("sum += order.total();"));
        // In the middle of a statement there is no room for another one.
        assert_eq!(
            before(line(".mapToInt"), false),
            statement("return orders.stream()")
        );
        assert_eq!(
            before(line(".mapToInt"), true),
            Some(("o.total()".to_owned(), "o.total())"))
        );
        // Lambdas with braces have statements of their own.
        assert_eq!(
            before(line("System.out.println(name)"), true),
            statement("System.out.println(name);")
        );
        assert_eq!(before(line("private String name"), false), None);
    }

    #[test]
    fn breakpoints_go_where_code_is() {
        let line = |part: &str| at(line_of(part)).map(|(text, what)| (text, what == What::Line));
        let code = |text: &str| Some((text.to_owned(), true));
        assert_eq!(line("sum += "), code("sum += order.total();"));
        // Not on a declaration without a value, an empty line or a comment.
        assert_eq!(line("int sum;"), code("for (Order order : orders) {"));
        assert_eq!(at(line_of("int sum;") + 1), at(line_of("for (Order")));
        assert_eq!(line("System.out"), code("System.out.println(name);"));
        assert_eq!(line(".mapToInt"), code(".mapToInt(o -> o.total())"));
        assert_eq!(line("int limit()"), code("int limit() { return this.limit; }"));
        assert_eq!(line("return own"), code("return own;"));
        assert_eq!(line("import java"), None);
        assert_eq!(line("// A comment"), None);
        assert_eq!(line("abstract int"), None);
        assert_eq!(at(10_000), None);
    }

    #[test]
    fn breakpoints_for_fields_and_methods() {
        let field = |owner: &str, name: &str| What::Field {
            owner: owner.into(),
            name: name.into(),
        };
        assert_eq!(
            at(line_of("private String name")).unwrap().1,
            field("shop.Service", "name")
        );
        assert_eq!(
            at(line_of("long count")).unwrap().1,
            field("shop.Service.Inner", "count")
        );
        // A class without a name cannot be asked for its fields.
        assert_eq!(at(line_of("int own = 5")), None);
        assert_eq!(
            at(line_of("public int total")).unwrap().1,
            What::Method {
                name: "total".into(),
                last_line: line_of("abstract int") - 2
            }
        );
        let What::Method { name, .. } = at(line_of("<K> Inner")).unwrap().1 else {
            panic!("no method");
        };
        assert_eq!(name, "<init>");
    }

    #[test]
    fn the_compiler_knows_better() {
        let tree = parse(CODE);
        let exact = BTreeSet::from([line_of("return orders"), line_of(".sum()")]);
        let found = |part: &str| place(CODE, &tree, line_of(part), Some(&exact)).map(|p| p.line);
        assert_eq!(found("int sum;"), Some(line_of("return orders")));
        assert_eq!(found(".mapToInt"), Some(line_of(".sum()")));
        assert_eq!(found("count = key"), None);
    }

    #[test]
    fn lambdas_in_a_line() {
        let tree = parse(CODE);
        assert!(has_lambda(&tree, line_of(".mapToInt")));
        for other in ["Runnable later", "System.out", "return orders", "sum +="] {
            assert!(!has_lambda(&tree, line_of(other)), "{other}");
        }
    }

    #[test]
    fn expressions_under_the_pointer() {
        let tree = parse(CODE);
        let at = |part: &str, skip: usize| {
            let offset = CODE.find(part).unwrap() + skip;
            expression_at(CODE, &tree, offset).map(|r| &CODE[r])
        };
        assert_eq!(at("order.total()", 2), Some("order"));
        assert_eq!(at("order.total()", 7), None);
        assert_eq!(at("this.limit", 6), Some("this.limit"));
        assert_eq!(at("this.limit", 1), Some("this"));
        assert_eq!(at("System.out", 8), Some("System.out"));
        assert_eq!(at("sum += ", 3), Some("sum"), "right behind the name");
        assert_eq!(at("java.util", 6), None);
        assert_eq!(at("class Service", 8), None);
    }

    #[test]
    fn variables_live_in_their_method() {
        let tree = parse(CODE);
        let declared = |part: &str| CODE.find(part).unwrap();
        assert!(can_be_alive(&tree, declared("sum;"), line_of("System.out")));
        assert!(!can_be_alive(&tree, declared("sum;"), line_of("count = key")));
        assert!(can_be_alive(&tree, declared("key)"), line_of("count = key")));
        assert!(!can_be_alive(&tree, declared("o -> "), line_of(".sum()")));
    }

    #[test]
    fn names_for_values_next_to_the_code() {
        let tree = parse(CODE);
        let names = |part: &str| -> Vec<(u32, &str)> {
            used_variables(CODE, &tree, line_of(part))
                .into_iter()
                .map(|n| (n.start_position().row as u32, text_of(n, CODE)))
                .collect()
        };
        let in_loop = [
            ("public int total", "orders"),
            ("int sum;", "sum"),
            ("for (Order", "order"),
            ("for (Order", "orders"),
            ("sum += ", "sum"),
            ("sum += ", "order"),
        ];
        assert_eq!(
            names("sum += "),
            in_loop.map(|(line, name)| (line_of(line), name))
        );
        // The lambda has ended, so its variables are not shown.
        let in_lambda = line_of("System.out");
        assert!(names("return orders").iter().all(|(line, _)| *line != in_lambda));
        assert_eq!(names("System.out"), [(in_lambda, "System"), (in_lambda, "name")]);
    }

    #[test]
    fn a_method_is_added_to_the_right_type() {
        let add = |part: &str, owner: Option<&str>| {
            let line = line_of(part);
            let added = add_method(CODE, &parse(CODE), line, owner, |s| {
                format!("{}int x;{}", s.type_params, s.in_interface)
            });
            added.unwrap()
        };
        let inner = add("count = key", Some("shop.Service.Inner"));
        assert!(inner.contains("\n     <K>int x;false }\n\n    enum"), "{inner}");
        let anonymous = add("return own", None);
        assert!(
            anonymous.contains("\n             int x;false }.get()"),
            "{anonymous}"
        );
        let outer = add("return own", Some("shop.Service"));
        assert!(outer.ends_with("\n int x;false }\n"), "{outer}");
        let of_enum = add("RED", Some("shop.Service.Color"));
        assert!(of_enum.contains("GREEN ; int x;false }"), "{of_enum}");
        assert_eq!(inner.lines().count(), CODE.lines().count());
    }
}
