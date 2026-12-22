//! The SQL in the annotations of MyBatis: `@Select("select …")`. It is written
//! as a string, as several, or as one that is put together with `+`.

use crate::nav::Document;
use sampan_database::mapper::{Bit, Piece};
use sampan_java::decl::TypeRef;
use sampan_java::syntax::{children, text_of};
use sampan_java::types::{Found, Graph};
use std::ops::Range;
use tree_sitter::Node;

const ANNOTATIONS: [&str; 4] = ["Select", "Insert", "Update", "Delete"];
const PACKAGE: &str = "org.apache.ibatis.annotations";

/// The statement of an annotation.
pub(super) struct InString {
    pub piece: Piece,
    /// Written between three quotes, where one alone needs no `\`.
    pub is_block: bool,
    /// The method it is for.
    pub method: Option<Found>,
    /// The class with that method.
    pub mapper: String,
    /// What the statement does, by the name of the annotation.
    pub deed: String,
}

/// What a `\` and the character behind it stand for, and how long that is.
fn escape(text: &str) -> (String, usize) {
    let Some(c) = text[1..].chars().next() else {
        return (String::new(), 1);
    };
    let value = match c {
        'n' => "\n",
        't' => "\t",
        'r' => "\r",
        's' => " ",
        'b' | 'f' | '\n' => "",
        'u' => {
            let digits = text[2..].trim_start_matches('u');
            let start = text.len() - digits.len();
            let code = digits.get(..4).and_then(|d| u32::from_str_radix(d, 16).ok());
            return match code.and_then(char::from_u32) {
                Some(c) => (c.to_string(), start + 4),
                None => (String::new(), start),
            };
        }
        other => return (other.to_string(), 1 + other.len_utf8()),
    };
    (value.to_owned(), 2)
}

/// Where the text of a string literal is, without its quotes.
fn inner(text: &str, at: &Range<usize>) -> Range<usize> {
    let literal = &text[at.clone()];
    let quotes = if literal.starts_with("\"\"\"") { 3 } else { 1 };
    let start = at.start + quotes.min(literal.len());
    let is_closed = literal.len() >= 2 * quotes && literal.ends_with(&"\"\"\""[..quotes]);
    start..if is_closed { at.end - quotes } else { at.end }
}

/// Adds what a string literal says.
fn add_literal(text: &str, at: &Range<usize>, bits: &mut Vec<Bit>) {
    let Range { start, end } = inner(text, at);
    let (mut done, mut i) = (start, start);
    while let Some(found) = text[i..end].find('\\') {
        i += found;
        bits.push(Bit::Here(done..i));
        let (value, length) = escape(&text[i..end]);
        bits.push(Bit::Other(value));
        i = (i + length).min(end);
        done = i;
    }
    bits.push(Bit::Here(done..end));
}

/// The value of a constant in the same file.
fn constant<'t>(name: &str, from: Node<'t>, text: &str) -> Option<Node<'t>> {
    let mut at = from;
    while let Some(parent) = at.parent() {
        if matches!(at.kind(), "interface_body" | "class_body") {
            let fields =
                children(at).filter(|c| matches!(c.kind(), "constant_declaration" | "field_declaration"));
            let mut declared = fields
                .flat_map(children)
                .filter(|c| c.kind() == "variable_declarator");
            let is_it = |d: &Node| {
                d.child_by_field_name("name")
                    .is_some_and(|n| text_of(n, text) == name)
            };
            if let Some(found) = declared.find(is_it) {
                return found.child_by_field_name("value");
            }
        }
        at = parent;
    }
    None
}

/// Adds what an expression says. Parts that are only known at run time are left out.
fn add(node: Node, text: &str, is_here: bool, depth: u32, bits: &mut Vec<Bit>, budget: &mut usize) -> bool {
    let cost = if node.kind() == "string_literal" {
        node.byte_range().len()
    } else {
        1
    };
    if depth > 40 || *budget < cost || bits.len() > 8192 {
        return false;
    }
    *budget -= cost;
    let mut complete = !node.has_error();
    match node.kind() {
        "string_literal" => {
            let from = bits.len();
            add_literal(text, &node.byte_range(), bits);
            if !is_here {
                // Somebody who is in the constant is not in this statement.
                for bit in &mut bits[from..] {
                    if let Bit::Here(range) = bit {
                        *bit = Bit::Other(text[range.clone()].to_owned());
                    }
                }
            }
        }
        "binary_expression" => {
            complete &= node
                .child_by_field_name("operator")
                .is_some_and(|op| text_of(op, text) == "+");
            for side in ["left", "right"] {
                if let Some(side) = node.child_by_field_name(side) {
                    complete &= add(side, text, is_here, depth + 1, bits, budget);
                }
            }
        }
        "parenthesized_expression" => {
            for child in children(node).filter(|c| !c.is_extra()) {
                complete &= add(child, text, is_here, depth + 1, bits, budget);
            }
        }
        // MyBatis puts a space between them.
        "element_value_array_initializer" | "array_initializer" => {
            for part in children(node).filter(|c| !c.is_extra()) {
                complete &= add(part, text, is_here, depth + 1, bits, budget);
                bits.push(Bit::Other(" ".to_owned()));
            }
        }
        "identifier" => {
            let Some(value) = constant(text_of(node, text), node, text) else {
                return false;
            };
            complete &= add(value, text, false, depth + 1, bits, budget);
        }
        _ => return false,
    }
    complete
}

/// The value of an annotation, with or without its name.
fn value_of<'t>(annotation: Node<'t>, text: &str) -> Option<Node<'t>> {
    let arguments = annotation.child_by_field_name("arguments")?;
    let pairs = || children(arguments).filter(|c| c.kind() == "element_value_pair");
    let is_value = |p: &Node| {
        p.child_by_field_name("key")
            .is_some_and(|k| text_of(k, text) == "value")
    };
    match pairs().find(is_value) {
        Some(pair) => pair.child_by_field_name("value"),
        None if pairs().next().is_some() => None,
        None => children(arguments).find(|c| !c.is_extra()),
    }
}

/// Whether it is one of those of MyBatis.
fn is_statement(annotation: Node, document: &Document) -> bool {
    let Some(name) = annotation.child_by_field_name("name") else {
        return false;
    };
    let name = text_of(name, &document.text);
    let (package, simple) = name.rsplit_once('.').unwrap_or(("", name));
    ANNOTATIONS.contains(&simple)
        && (package == PACKAGE
            || package.is_empty()
                && document.unit.imports.iter().any(|i| {
                    let is_all = i.wildcard && i.path == PACKAGE;
                    is_all || i.path.strip_prefix(PACKAGE) == Some(&format!(".{simple}"))
                }))
}

/// The statement around a place in a Java file.
pub(super) fn statement_at(document: &Document, graph: Graph, offset: usize) -> Option<InString> {
    let text = &document.text;
    let mut node = document
        .tree
        .root_node()
        .descendant_for_byte_range(offset, offset)?;
    while node.kind() != "string_literal" {
        node = node.parent()?;
    }
    let literal = node;
    let place = inner(text, &literal.byte_range());
    if offset < place.start || place.end < offset {
        return None;
    }
    while !matches!(node.kind(), "annotation") {
        node = node.parent()?;
    }
    if !is_statement(node, document) {
        return None;
    }
    let mut bits = Vec::new();
    let mut budget = 128 * 1024;
    add(value_of(node, text)?, text, true, 0, &mut bits, &mut budget);
    let piece = Piece::of_bits(text, &bits, offset)?;
    let mut owner = node;
    while owner.kind() != "method_declaration" {
        owner = owner.parent()?;
    }
    let mapper = document.analysis().enclosing_type(owner);
    let method = owner.child_by_field_name("name").and_then(|name| {
        let all = graph.methods(&TypeRef::new(mapper.clone()), text_of(name, text));
        let is_it = |m: &Found| m.member().span.offset as usize == name.start_byte();
        all.into_iter().find(is_it)
    });
    Some(InString {
        piece,
        is_block: text[literal.byte_range()].starts_with("\"\"\""),
        method,
        mapper,
        deed: node
            .child_by_field_name("name")
            .map(|n| text_of(n, text).to_uppercase())
            .unwrap_or_default(),
    })
}

pub(super) struct Annotated {
    pub at: Range<usize>,
    pub piece: Piece,
    pub complete: bool,
    pub mapper: String,
    pub method: Option<Found>,
    pub name: String,
    pub verb: String,
}

/// Find only mapper annotations, without reparsing the document per method.
/// An unknown constant means the SQL is incomplete, even if the rest is valid.
pub(super) fn annotations(document: &Document, graph: Graph) -> Vec<Annotated> {
    let mut result = Vec::new();
    let mut stack = vec![document.tree.root_node()];
    let text = &document.text;
    let mut budget = 512 * 1024;
    while let Some(node) = stack.pop() {
        if matches!(node.kind(), "block" | "constructor_body") {
            continue;
        }
        if node.kind() != "annotation" {
            stack.extend(children(node));
            continue;
        }
        if !is_statement(node, document) {
            continue;
        }
        let mut parent = node.parent();
        while let Some(outer) = parent {
            if outer.kind() == "method_declaration" {
                break;
            }
            parent = outer.parent();
        }
        let Some(method_node) = parent else {
            continue;
        };
        let Some(name) = method_node.child_by_field_name("name") else {
            continue;
        };
        let Some(value) = value_of(node, text) else {
            continue;
        };
        let mapper = document.analysis().enclosing_type(method_node);
        let found = graph
            .methods(&TypeRef::new(mapper.clone()), text_of(name, text))
            .into_iter()
            .find(|m| m.member().span.offset as usize == name.start_byte());
        let at = node.start_byte();
        let mut bits = vec![Bit::Here(at..at)];
        let complete = add(value, text, true, 0, &mut bits, &mut budget);
        let Some(piece) = Piece::of_bits(text, &bits, at) else {
            continue;
        };
        let Some(verb) = node.child_by_field_name("name") else {
            continue;
        };
        result.push(Annotated {
            at: node.start_byte()..method_node.end_byte(),
            piece,
            complete,
            mapper,
            method: found,
            name: text_of(name, text).to_owned(),
            verb: text_of(verb, text)
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_uppercase(),
        });
        if result.len() == 256 || budget == 0 {
            break;
        }
    }
    result.sort_by_key(|s| s.at.start);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Snapshot;
    use sampan_database::mapper::Mapper;
    use std::path::Path;

    /// The statement at the bar, in one line, and the method it is for.
    fn put(body: &str) -> Option<(String, String)> {
        let text =
            format!("package shop;\nimport org.apache.ibatis.annotations.*;\ninterface Orders {{ {body} }}");
        let offset = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let snapshot = Snapshot::default();
        let document = Document::new(&snapshot, Path::new("/a/Orders.java"), text.clone(), true);
        let graph = Graph {
            types: &document.view,
        };
        let found = statement_at(&document, graph, offset)?;
        assert_eq!(found.mapper, "shop.Orders");
        let piece = found.piece;
        assert_eq!(piece.origin(&(piece.cursor..piece.cursor)), Some(offset..offset));
        let (before, after) = piece.text.split_at(piece.cursor);
        let line = format!("{before}|{after}");
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        Some((
            line,
            found.method.map(|m| m.member().signature()).unwrap_or_default(),
        ))
    }

    #[track_caller]
    fn is(body: &str, statement: &str) {
        assert_eq!(put(body).map(|p| p.0).as_deref(), Some(statement), "{body}");
    }

    #[test]
    fn strings_are_put_together() {
        is(r#"@Select("SELECT |") int a();"#, "SELECT |");
        is(r#"@Select("|") int a();"#, "|");
        is(
            r#"@Select({"SELECT id,", "name FROM t_user |", "WHERE id = 1"}) int a();"#,
            "SELECT id, name FROM t_user | WHERE id = 1",
        );
        is(
            r#"@Select(value = "SELECT id" + " FROM t_order o " + ("WHERE |"), databaseId = "mysql") int a();"#,
            "SELECT id FROM t_order o WHERE |",
        );
        is(
            r#"@Update("UPDATE \"t_order\" SET\n\u0061 = | 1") int a();"#,
            "UPDATE \"t_order\" SET a = | 1",
        );
        is(
            "@Select(\"\"\"\n    SELECT \"id\" \\\n    FROM t_order |\n    \"\"\") int a();",
            "SELECT \"id\" FROM t_order |",
        );
    }

    #[test]
    fn constants_are_put_in() {
        is(
            r#"String COLUMNS = "id, " + "name"; @Select("SELECT " + COLUMNS + " FROM t_user WHERE |") int a();"#,
            "SELECT id, name FROM t_user WHERE |",
        );
        // That is written somewhere else.
        is(
            r#"@Select("SELECT " + Names.ALL + " FROM t_user WHERE |") int a();"#,
            "SELECT FROM t_user WHERE |",
        );
    }

    #[test]
    fn the_method_is_the_one_below() {
        let found =
            put(r#"@Select("SELECT |") User find(@Param("id") Long id, String name); User find(Long id);"#);
        assert_eq!(found.unwrap().1, "find(Long id, String name)");
    }

    #[test]
    fn other_strings_are_not_for_the_database() {
        assert_eq!(
            put(r#"@Select(value = "SELECT 1", databaseId = "|") int a();"#),
            None
        );
        assert_eq!(put(r#"@Result(column = "|") int a();"#), None);
        assert_eq!(put(r#"String A = "select |";"#), None);
        assert_eq!(put(r#"@Select("SELECT 1") | int a();"#), None);
        let text = r#"package a; import com.acme.Select; interface A { @Select("SELECT ") int a(); }"#;
        let snapshot = Snapshot::default();
        let document = Document::new(&snapshot, Path::new("/a/A.java"), text.into(), true);
        let graph = Graph {
            types: &document.view,
        };
        assert!(statement_at(&document, graph, text.find("SELECT").unwrap()).is_none());
    }

    #[test]
    fn scripts_lead_back_to_the_file_too() {
        let text = r#"import org.apache.ibatis.annotations.Select; interface A { @Select({"<script>", "SELECT 1 FROM t <where><if test=\"a\">id = ", "</if></where>", "</script>"}) int a(); }"#;
        let snapshot = Snapshot::default();
        let document = Document::new(&snapshot, Path::new("/a/A.java"), text.into(), true);
        let graph = Graph {
            types: &document.view,
        };
        let offset = text.find("id = ").unwrap() + 5;
        let outer = statement_at(&document, graph, offset).unwrap().piece;
        let inner = Mapper::script(&outer.text)
            .script_at(outer.cursor, &|_| None)
            .unwrap();
        assert!(inner.text[..inner.cursor].ends_with("id = "), "{inner:?}");
        let at = inner
            .origin(&(inner.cursor - 5..inner.cursor))
            .and_then(|r| outer.origin(&r));
        assert_eq!(at, Some(offset - 5..offset));
    }
}
