//! Source files through tree-sitter.

use crate::decl::*;
use serde::Serialize;
use std::cell::RefCell;
use tree_sitter::{Node, Parser, Point, Tree};
use ts_rs::TS;

/// Parses Java. Broken code gives a tree with error nodes, never a failure.
pub fn parse(text: &str) -> Tree {
    thread_local! {
        static PARSER: RefCell<Parser> = RefCell::new({
            let mut parser = Parser::new();
            parser.set_language(&tree_sitter_java::LANGUAGE.into()).expect("the grammar matches the library");
            parser
        });
    }
    PARSER.with_borrow_mut(|p| p.parse(text, None).expect("parsing is never cancelled"))
}

pub fn children<'t>(node: Node<'t>) -> impl Iterator<Item = Node<'t>> {
    let mut cursor = node.walk();
    let nodes: Vec<_> = node.named_children(&mut cursor).collect();
    nodes.into_iter()
}

pub fn text_of<'s>(node: Node, text: &'s str) -> &'s str {
    text.get(node.byte_range()).unwrap_or("")
}

pub fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    children(node).find(|c| c.kind() == kind)
}

/// Words that cannot be names, and `_`, which is one only in old versions.
const RESERVED: &[&str] = &[
    "_",
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
];

/// Whether something can be the name of a class, a method or a variable.
pub fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    let starts = chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$');
    starts && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$') && !RESERVED.contains(&text)
}

/// Converts a byte column to UTF-16 units.
pub fn utf16_column(text: &str, offset: usize, point: Point) -> u32 {
    let line_start = offset - point.column;
    text.get(line_start..offset)
        .map_or(point.column, |s| s.encode_utf16().count()) as u32
}

pub fn span_of(node: Node, text: &str) -> Span {
    let start = node.start_position();
    let column = utf16_column(text, node.start_byte(), start);
    let length = text_of(node, text)
        .lines()
        .next()
        .unwrap_or("")
        .encode_utf16()
        .count() as u32;
    Span {
        line: start.row as u32,
        column,
        end_column: column + length,
        offset: node.start_byte() as u32,
    }
}

pub fn read(text: &str) -> SourceUnit {
    read_tree(text, &parse(text))
}

pub fn read_tree(text: &str, tree: &Tree) -> SourceUnit {
    let mut unit = SourceUnit::default();
    for node in children(tree.root_node()) {
        match node.kind() {
            "package_declaration" => {
                let name = children(node).find(|c| matches!(c.kind(), "scoped_identifier" | "identifier"));
                unit.package = name.map(|n| compact(text_of(n, text))).unwrap_or_default();
            }
            "import_declaration" => {
                if let Some(path) =
                    children(node).find(|c| matches!(c.kind(), "scoped_identifier" | "identifier"))
                {
                    let before = text.get(node.start_byte()..path.start_byte()).unwrap_or("");
                    unit.imports.push(Import {
                        path: compact(text_of(path, text)),
                        is_static: before.contains("static"),
                        wildcard: child_of_kind(node, "asterisk").is_some(),
                    });
                }
            }
            _ => {}
        }
    }
    let package = unit.package.clone();
    for node in children(tree.root_node()) {
        read_type(node, text, &package, &mut unit.types);
    }
    unit
}

/// Removes the spaces that may surround the dots of a name.
fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn type_kind(node: Node) -> Option<TypeKind> {
    Some(match node.kind() {
        "class_declaration" => TypeKind::Class,
        "interface_declaration" => TypeKind::Interface,
        "enum_declaration" => TypeKind::Enum,
        "record_declaration" => TypeKind::Record,
        "annotation_type_declaration" => TypeKind::Annotation,
        _ => return None,
    })
}

fn read_type(node: Node, text: &str, outer: &str, out: &mut Vec<TypeDecl>) {
    let (Some(kind), Some(name)) = (type_kind(node), node.child_by_field_name("name")) else {
        return;
    };
    let simple = text_of(name, text);
    let full = if outer.is_empty() {
        simple.to_owned()
    } else {
        format!("{outer}.{simple}")
    };
    let (mut flags, annotations) = modifiers(node, text);
    if kind != TypeKind::Class && kind != TypeKind::Record {
        flags |= Flags::STATIC;
    }
    let list_types = |holder: Option<Node>| -> Vec<TypeRef> {
        holder
            .into_iter()
            .flat_map(children)
            .flat_map(|c| {
                if c.kind() == "type_list" {
                    children(c).collect()
                } else {
                    vec![c]
                }
            })
            .map(|t| type_ref(t, text))
            .collect()
    };
    let superclass = list_types(node.child_by_field_name("superclass"))
        .into_iter()
        .next();
    let interfaces = match kind {
        TypeKind::Interface => list_types(child_of_kind(node, "extends_interfaces")),
        _ => list_types(node.child_by_field_name("interfaces")),
    };
    let mut decl = TypeDecl {
        name: full.clone(),
        kind,
        flags,
        type_params: type_params(node, text),
        superclass,
        interfaces,
        annotations,
        members: Vec::new(),
        span: span_of(name, text),
    };
    if kind == TypeKind::Record {
        for p in params(node, text).into_iter().zip(param_names(node)) {
            let (param, name) = p;
            let span = span_of(name, text);
            let base = member(
                &param.name,
                MemberKind::Field,
                Flags::PRIVATE | Flags::FINAL,
                param.ty.clone(),
                span,
            );
            let accessor = Member {
                kind: MemberKind::Method,
                flags: Flags::PUBLIC,
                ..base.clone()
            };
            decl.members.extend([base, accessor]);
        }
    }

    let mut nested = Vec::new();
    let body = node.child_by_field_name("body");
    let in_body = body.into_iter().flat_map(children).flat_map(|c| {
        // Methods of an enum follow its constants in a node of their own.
        if c.kind() == "enum_body_declarations" {
            children(c).collect()
        } else {
            vec![c]
        }
    });
    for item in in_body {
        if type_kind(item).is_some() {
            nested.push(item);
        } else {
            read_members(item, text, &decl.name, kind, &mut decl.members);
        }
    }
    if decl.kind == TypeKind::Enum {
        let this = TypeRef::new(full.clone());
        let array = TypeRef {
            dims: 1,
            ..this.clone()
        };
        let made = Flags::PUBLIC | Flags::STATIC;
        decl.members
            .push(member("values", MemberKind::Method, made, array, decl.span));
        let mut value_of = member("valueOf", MemberKind::Method, made, this, decl.span);
        value_of.params.push(Param::new("name", TypeRef::new("String")));
        decl.members.push(value_of);
    }
    out.push(decl);
    for n in nested {
        read_type(n, text, &full, out);
    }
}

fn member(name: &str, kind: MemberKind, flags: Flags, ty: TypeRef, span: Span) -> Member {
    Member {
        name: name.to_owned(),
        kind,
        flags,
        ty,
        params: Vec::new(),
        type_params: Vec::new(),
        throws: Vec::new(),
        annotations: Vec::new(),
        span,
    }
}

fn read_members(node: Node, text: &str, owner: &str, owner_kind: TypeKind, out: &mut Vec<Member>) {
    let in_interface = matches!(owner_kind, TypeKind::Interface | TypeKind::Annotation);
    let (mut flags, annotations) = modifiers(node, text);
    let name = node.child_by_field_name("name");
    match node.kind() {
        "enum_constant" => {
            let Some(name) = name else { return };
            let flags = Flags::PUBLIC | Flags::STATIC | Flags::FINAL;
            let ty = TypeRef::new(owner);
            let m = member(
                text_of(name, text),
                MemberKind::EnumConstant,
                flags,
                ty,
                span_of(name, text),
            );
            out.push(Member { annotations, ..m });
        }
        "field_declaration" | "constant_declaration" => {
            if in_interface {
                flags |= Flags::PUBLIC | Flags::STATIC | Flags::FINAL;
            }
            let Some(ty) = node.child_by_field_name("type") else {
                return;
            };
            let ty = type_ref(ty, text);
            for d in children(node).filter(|c| c.kind() == "variable_declarator") {
                let Some(name) = d.child_by_field_name("name") else {
                    continue;
                };
                let ty = with_dims(ty.clone(), d, text);
                let m = member(
                    text_of(name, text),
                    MemberKind::Field,
                    flags,
                    ty,
                    span_of(name, text),
                );
                out.push(Member {
                    annotations: annotations.clone(),
                    ..m
                });
            }
        }
        "method_declaration" | "annotation_type_element_declaration" => {
            if in_interface {
                let concrete = node.child_by_field_name("body").is_some();
                if !flags.contains(Flags::PRIVATE) {
                    flags |= Flags::PUBLIC;
                }
                if !concrete {
                    flags |= Flags::ABSTRACT;
                }
            }
            let (Some(name), Some(ty)) = (name, node.child_by_field_name("type")) else {
                return;
            };
            let ty = with_dims(type_ref(ty, text), node, text);
            let m = member(
                text_of(name, text),
                MemberKind::Method,
                flags,
                ty,
                span_of(name, text),
            );
            out.push(callable(m, node, text, annotations));
        }
        "constructor_declaration" => {
            let Some(name) = name else { return };
            let m = member(
                text_of(name, text),
                MemberKind::Constructor,
                flags,
                TypeRef::new(owner),
                span_of(name, text),
            );
            out.push(callable(m, node, text, annotations));
        }
        _ => {}
    }
}

fn callable(mut m: Member, node: Node, text: &str, annotations: Vec<Annotation>) -> Member {
    m.params = params(node, text);
    m.type_params = type_params(node, text);
    let thrown = child_of_kind(node, "throws").into_iter().flat_map(children);
    m.throws = thrown
        .filter(|t| is_type(*t))
        .map(|t| type_ref(t, text))
        .collect();
    m.annotations = annotations;
    let varargs = node
        .child_by_field_name("parameters")
        .is_some_and(|p| children(p).last().is_some_and(|l| l.kind() == "spread_parameter"));
    if varargs {
        m.flags |= Flags::VARARGS;
    }
    m
}

fn modifiers(node: Node, text: &str) -> (Flags, Vec<Annotation>) {
    let mut flags = Flags::empty();
    let mut annotations = Vec::new();
    let Some(list) = child_of_kind(node, "modifiers") else {
        return (flags, annotations);
    };
    let mut cursor = list.walk();
    for m in list.children(&mut cursor) {
        match m.kind() {
            "public" => flags |= Flags::PUBLIC,
            "private" => flags |= Flags::PRIVATE,
            "protected" => flags |= Flags::PROTECTED,
            "static" => flags |= Flags::STATIC,
            "final" => flags |= Flags::FINAL,
            "abstract" => flags |= Flags::ABSTRACT,
            "default" => flags |= Flags::DEFAULT,
            "marker_annotation" | "annotation" => {
                let args = m
                    .child_by_field_name("arguments")
                    .map_or("", |a| text_of(a, text));
                annotations.push(Annotation {
                    name: m
                        .child_by_field_name("name")
                        .map(|n| compact(text_of(n, text)))
                        .unwrap_or_default(),
                    args: args
                        .strip_prefix('(')
                        .and_then(|a| a.strip_suffix(')'))
                        .unwrap_or(args)
                        .trim()
                        .to_owned(),
                });
            }
            _ => {}
        }
    }
    (flags, annotations)
}

fn type_params(node: Node, text: &str) -> Vec<TypeParam> {
    child_of_kind(node, "type_parameters")
        .into_iter()
        .flat_map(children)
        .filter(|c| c.kind() == "type_parameter")
        .filter_map(|p| {
            let name = children(p).find(|c| matches!(c.kind(), "type_identifier" | "identifier"))?;
            let bound = child_of_kind(p, "type_bound").and_then(|b| children(b).next());
            Some(TypeParam {
                name: text_of(name, text).to_owned(),
                bound: bound.map(|b| type_ref(b, text)),
            })
        })
        .collect()
}

fn param_nodes(node: Node) -> Vec<Node> {
    node.child_by_field_name("parameters")
        .into_iter()
        .flat_map(children)
        .filter(|c| matches!(c.kind(), "formal_parameter" | "spread_parameter"))
        .collect()
}

fn param_names(node: Node) -> Vec<Node> {
    param_nodes(node).into_iter().filter_map(param_name).collect()
}

/// The name of a `formal_parameter` or `spread_parameter`.
pub fn param_name(p: Node) -> Option<Node> {
    p.child_by_field_name("name")
        .or_else(|| child_of_kind(p, "variable_declarator").and_then(|d| d.child_by_field_name("name")))
}

pub fn param_type(p: Node, text: &str) -> TypeRef {
    let ty = p
        .child_by_field_name("type")
        .or_else(|| children(p).find(|c| is_type(*c)));
    let mut ty = with_dims(ty.map_or_else(TypeRef::unknown, |t| type_ref(t, text)), p, text);
    if p.kind() == "spread_parameter" {
        ty.dims += 1;
    }
    ty
}

fn params(node: Node, text: &str) -> Vec<Param> {
    param_nodes(node)
        .into_iter()
        .map(|p| Param {
            name: param_name(p)
                .map(|n| text_of(n, text).to_owned())
                .unwrap_or_default(),
            ty: param_type(p, text),
            annotations: modifiers(p, text).1,
        })
        .collect()
}

/// Adds the brackets in declarations such as `int values[]`.
pub fn with_dims(mut ty: TypeRef, node: Node, text: &str) -> TypeRef {
    if let Some(dims) = node.child_by_field_name("dimensions") {
        ty.dims += text_of(dims, text).matches('[').count() as u8;
    }
    ty
}

pub fn is_type(node: Node) -> bool {
    matches!(
        node.kind(),
        "type_identifier"
            | "scoped_type_identifier"
            | "generic_type"
            | "array_type"
            | "integral_type"
            | "floating_point_type"
            | "boolean_type"
            | "void_type"
            | "annotated_type"
    )
}

pub fn type_ref(node: Node, text: &str) -> TypeRef {
    match node.kind() {
        "generic_type" => {
            let mut ty = children(node)
                .next()
                .map_or_else(TypeRef::unknown, |n| type_ref(n, text));
            if let Some(args) = child_of_kind(node, "type_arguments") {
                ty.args = children(args).map(|a| type_ref(a, text)).collect();
            }
            ty
        }
        "array_type" => {
            let element = node
                .child_by_field_name("element")
                .map_or_else(TypeRef::unknown, |e| type_ref(e, text));
            with_dims(element, node, text)
        }
        // `? extends T` and `? super T` both tell us about T.
        "wildcard" => {
            let bound = children(node).filter(|c| is_type(*c)).last();
            let is_super = child_of_kind(node, "super").is_some();
            bound.map_or_else(TypeRef::unknown, |b| TypeRef {
                wild: if is_super { Wild::Super } else { Wild::Extends },
                ..type_ref(b, text)
            })
        }
        "annotated_type" => children(node)
            .filter(|c| is_type(*c))
            .last()
            .map_or_else(TypeRef::unknown, |t| type_ref(t, text)),
        "scoped_type_identifier" => {
            let name: Vec<_> = children(node)
                .filter(|c| !c.kind().contains("annotation"))
                .map(|c| type_ref(c, text).name)
                .collect();
            TypeRef::new(name.join("."))
        }
        _ => TypeRef::new(compact(text_of(node, text))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyntaxIssue {
    pub span: Span,
    /// The token that is missing, or `None` for code that makes no sense.
    pub missing: Option<String>,
}

/// Syntax errors, at most `limit`. One mistake often breaks the rest of a
/// file, so errors inside other errors are left out.
pub fn issues(text: &str, tree: &Tree, limit: usize) -> Vec<SyntaxIssue> {
    let mut found = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if found.len() >= limit {
            break;
        }
        if node.is_missing() {
            // Point at the end of the code before the gap, not at the next line.
            let before = text[..node.start_byte()].trim_end();
            let line_start = before.rfind('\n').map_or(0, |i| i + 1);
            let end = before[line_start..].encode_utf16().count() as u32;
            let span = Span {
                line: before.matches('\n').count() as u32,
                column: end.saturating_sub(1),
                end_column: end,
                offset: before.len().saturating_sub(1) as u32,
            };
            found.push(SyntaxIssue {
                span,
                missing: Some(node.kind().to_owned()),
            });
        } else if node.is_error() {
            found.push(SyntaxIssue {
                span: span_of(where_it_broke(node), text),
                missing: None,
            });
        } else if node.has_error() {
            let mut cursor = node.walk();
            let below: Vec<_> = node.children(&mut cursor).collect();
            stack.extend(below.into_iter().rev());
        }
    }
    found
}

/// When code breaks off, everything from the start of the class can end up in
/// one error. The parser gave up at its end, so that is the place to look at.
fn where_it_broke(error: Node) -> Node {
    if error.start_position().row == error.end_position().row {
        return error;
    }
    let mut leaves = Vec::new();
    let mut stack = vec![error];
    while let Some(node) = stack.pop() {
        let mut cursor = node.walk();
        let below: Vec<_> = node.children(&mut cursor).collect();
        if below.is_empty() && !node.is_extra() && node.end_byte() > node.start_byte() {
            leaves.push(node);
        }
        stack.extend(below.into_iter().rev());
    }
    // Closing brackets belong to what came before the mistake.
    let closes = |n: &Node| matches!(n.kind(), "}" | ")" | "]" | ";");
    leaves.iter().rfind(|n| !closes(n)).copied().unwrap_or(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: &str = r#"
package com.acme.shop;

import java.util.*;
import static com.acme.Util.check;
import com.acme.Money;

/** 订单 */
@RestController
@RequestMapping("/orders")
public class OrderController<T extends Money> extends Base<T> implements Api, Closeable {
    private final Map<String, List<? extends Money>> prices = new HashMap<>(), other;
    @Autowired private OrderService service;
    public OrderController(OrderService service) { this.service = service; }
    @GetMapping("/{id}")
    public <R> List<R> list(@PathVariable Long id, String... 名称) throws IOException { return null; }
    int legacy()[] { return null; }
    enum State { NEW("n") { void f() {} }, DONE; private String code; State(String c) {} String code() { return code; } }
    record Point(int x, int y) { }
    interface Callback { int LIMIT = 3; void call(); default void twice() {} }
    @interface Marker { String value() default ""; }
}
"#;

    #[test]
    fn reads_declarations() {
        let unit = read(ORDER);
        assert_eq!(unit.package, "com.acme.shop");
        assert_eq!(unit.imports.len(), 3);
        assert!(unit.imports[0].wildcard && unit.imports[1].is_static && !unit.imports[2].is_static);

        let names: Vec<_> = unit
            .types
            .iter()
            .map(|t| t.name.trim_start_matches("com.acme.shop."))
            .collect();
        let p = "OrderController";
        assert_eq!(
            names,
            [
                p,
                &format!("{p}.State"),
                &format!("{p}.Point"),
                &format!("{p}.Callback"),
                &format!("{p}.Marker")
            ]
        );
        let c = &unit.types[0];
        assert_eq!(c.superclass.as_ref().unwrap().display(), "Base<T>");
        assert_eq!(c.interfaces.len(), 2);
        assert_eq!(
            c.annotation("RequestMapping").unwrap().arg("value"),
            Some("\"/orders\"")
        );
        assert_eq!(c.type_params[0].bound.as_ref().unwrap().name, "Money");

        let signature = |name: &str| {
            let m = c.members.iter().find(|m| m.name == name).unwrap();
            format!("{} {}", m.ty.display(), m.signature())
        };
        assert_eq!(signature("prices"), "Map<String, List<Money>> prices");
        assert_eq!(signature("other"), "Map<String, List<Money>> other");
        assert_eq!(signature("list"), "List<R> list(Long id, String... 名称)");
        assert_eq!(signature("legacy"), "int[] legacy()");
        let list = c.members.iter().find(|m| m.name == "list").unwrap();
        assert!(list.params[0].annotation("PathVariable").is_some());
        assert!(list.params[1].annotations.is_empty());
        assert!(c.members.iter().any(|m| m.kind == MemberKind::Constructor));
    }

    #[test]
    fn enums_records_and_interfaces_get_their_implied_members() {
        let unit = read(ORDER);
        let members = |i: usize| {
            unit.types[i]
                .members
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            members(1),
            ["NEW", "DONE", "code", "State", "code", "values", "valueOf"]
        );
        assert_eq!(members(2), ["x", "x", "y", "y"]);
        let callback = &unit.types[3];
        assert!(callback.members[0].is_static());
        assert!(callback.members[1].flags.contains(Flags::ABSTRACT));
        assert!(!callback.members[2].flags.contains(Flags::ABSTRACT));
    }

    #[test]
    fn columns_count_utf16_units() {
        let text = "class A { /* 订单😀 */ int x; }";
        let span = read(text).types[0].members[0].span;
        let units: Vec<u16> = text.encode_utf16().collect();
        let name = &units[span.column as usize..span.end_column as usize];
        assert_eq!(String::from_utf16(name).unwrap(), "x");
    }

    #[test]
    fn what_can_be_a_name() {
        for good in ["price", "Price2", "_price", "$x", "价格", "record", "var"] {
            assert!(is_name(good), "{good}");
        }
        for bad in ["", "2price", "a-b", "a.b", "class", "true", "_", "a b"] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_missing_semicolon_is_reported_where_it_belongs() {
        let text = "class A {\n    void f() {\n        int x = 1\n        int y = 2;\n    }\n}\n";
        let found = issues(text, &parse(text), 10);
        assert_eq!(found[0].missing.as_deref(), Some(";"));
        assert_eq!((found[0].span.line, found[0].span.end_column), (2, 17));
        assert!(issues(ORDER, &parse(ORDER), 10).is_empty());
    }

    #[test]
    fn unfinished_code_is_marked_where_it_stops() {
        for broken in [
            "service.find().",
            "foo(a, ",
            "if (a == ",
            "new ",
            "int x = ;",
            "return a +",
            "String s = service.",
        ] {
            let text = format!(
                "package p;\n@Service\npublic class A {{\n    int f;\n    void before() {{ f = 1; }}\n    void g() {{\n        {broken}\n    }}\n}}\n"
            );
            let found = issues(&text, &parse(&text), 10);
            assert!(!found.is_empty(), "{broken}");
            let line = found[0].span.line;
            assert!((6..=7).contains(&line), "{broken:?} is reported in line {line}");
        }
    }
}
