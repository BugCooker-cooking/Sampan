//! Which checked exceptions code can throw.

use crate::decl::TypeRef;
use crate::infer::Analysis;
use crate::syntax::{child_of_kind, children, text_of};
use tree_sitter::Node;

const UNCHECKED: [&str; 2] = ["java.lang.RuntimeException", "java.lang.Error"];

impl<'a> Analysis<'a> {
    /// Whether the compiler wants somebody to take care of an exception. Not
    /// for types that are not known.
    pub fn is_checked(&self, ty: &TypeRef) -> bool {
        let is = |name: &str| self.graph.as_super(ty, name).is_some();
        ty.variable().is_none() && is("java.lang.Throwable") && !UNCHECKED.iter().any(|u| is(u))
    }

    /// The checked exceptions that leave a part of the code, each one once.
    pub fn thrown_in(&self, node: Node<'a>) -> Vec<TypeRef> {
        let mut out = Vec::new();
        self.visit(node, &mut out);
        let mut seen = std::collections::HashSet::new();
        out.retain(|t: &TypeRef| seen.insert(t.name.clone()) && self.is_checked(t));
        out
    }

    /// Leaves out what is a subclass of something else in the list.
    pub fn widest(&self, types: &[TypeRef]) -> Vec<TypeRef> {
        let mut out: Vec<TypeRef> = Vec::new();
        for t in types {
            let is_covered =
                |o: &TypeRef| o.name != t.name && self.graph.is_subtype(t, &o.name) || out.contains(t);
            if !types.iter().any(is_covered) {
                out.push(t.clone());
            }
        }
        out
    }

    fn visit(&self, node: Node<'a>, out: &mut Vec<TypeRef>) {
        match node.kind() {
            // This code runs at another time.
            "lambda_expression" => return,
            "class_body" | "class_declaration" | "enum_declaration" | "record_declaration" => return,
            "method_invocation" | "object_creation_expression" | "explicit_constructor_invocation" => {
                // The arguments come first.
                for c in children(node) {
                    self.visit(c, out);
                }
                out.extend(self.thrown_by(node));
                return;
            }
            "throw_statement" => {
                if let Some(what) = children(node).find(|c| !c.is_extra()) {
                    match self.rethrown(what) {
                        Some(those) => out.extend(those),
                        None => out.push(self.infer(what)),
                    }
                }
            }
            "try_statement" | "try_with_resources_statement" => {
                for part in children(node) {
                    let mut inside = Vec::new();
                    self.visit(part, &mut inside);
                    if matches!(part.kind(), "block" | "resource_specification") {
                        inside.retain(|t| !self.is_caught(t, node));
                    }
                    out.extend(inside);
                }
                return;
            }
            "resource" => {
                let ty = node.child_by_field_name("type").map(|t| self.type_at(t));
                let ty = ty.or_else(|| Some(self.infer(children(node).next()?)));
                let close = ty.and_then(|t| {
                    let methods = self.graph.methods(&t, "close");
                    methods.into_iter().find(|m| m.member().params.is_empty())
                });
                if let Some(close) = close {
                    let thrown = &close.member().throws;
                    out.extend(thrown.iter().map(|t| self.graph.member_type(&close, t)));
                }
            }
            _ => {}
        }
        for c in children(node) {
            self.visit(c, out);
        }
    }

    /// Whether one of the `catch` clauses of a `try` takes an exception.
    fn is_caught(&self, thrown: &TypeRef, of_try: Node<'a>) -> bool {
        children(of_try)
            .filter(|c| c.kind() == "catch_clause")
            .flat_map(|c| self.caught_by(c))
            .any(|t| self.graph.is_subtype(thrown, &t.name))
    }

    /// The types a `catch` clause names.
    pub fn caught_by(&self, clause: Node<'a>) -> Vec<TypeRef> {
        child_of_kind(clause, "catch_formal_parameter")
            .and_then(|p| child_of_kind(p, "catch_type"))
            .into_iter()
            .flat_map(children)
            .map(|t| self.type_at(t))
            .collect()
    }

    /// `catch (Exception e) { throw e; }` only throws what can come out of the
    /// `try`.
    fn rethrown(&self, what: Node<'a>) -> Option<Vec<TypeRef>> {
        if what.kind() != "identifier" {
            return None;
        }
        let name = text_of(what, self.text);
        let mut current = what.parent();
        while let Some(n) = current {
            if n.kind() == "catch_clause" {
                let param = child_of_kind(n, "catch_formal_parameter")?.child_by_field_name("name")?;
                if text_of(param, self.text) == name {
                    let caught = self.caught_by(n);
                    let mut thrown = Vec::new();
                    for part in children(n.parent()?) {
                        if matches!(part.kind(), "block" | "resource_specification") {
                            self.visit(part, &mut thrown);
                        }
                    }
                    thrown.retain(|t| caught.iter().any(|c| self.graph.is_subtype(t, &c.name)));
                    return Some(thrown);
                }
            }
            current = n.parent();
        }
        None
    }

    /// Those of `thrown` that nobody around `node` catches or declares. Also
    /// says which declaration could: none if it is in a lambda or initializer.
    pub fn unhandled(&self, mut thrown: Vec<TypeRef>, node: Node<'a>) -> (Vec<TypeRef>, Option<Node<'a>>) {
        let mut inner = node;
        while let Some(n) = inner.parent() {
            match n.kind() {
                "try_statement" | "try_with_resources_statement"
                    if matches!(inner.kind(), "block" | "resource_specification") =>
                {
                    thrown.retain(|t| !self.is_caught(t, n));
                }
                "lambda_expression" => {
                    let method = self
                        .functional_type(n)
                        .and_then(|t| self.graph.functional_method(&t));
                    // Without knowing what it implements nothing can be said.
                    let Some(method) = method else {
                        return (Vec::new(), None);
                    };
                    let declared: Vec<_> = method.member().throws.iter().collect();
                    let declared: Vec<_> = declared
                        .iter()
                        .map(|t| self.graph.member_type(&method, t))
                        .collect();
                    let is_open = declared.iter().any(|t| t.variable().is_some() || t.is_unknown());
                    thrown
                        .retain(|t| !is_open && !declared.iter().any(|d| self.graph.is_subtype(t, &d.name)));
                    return (thrown, None);
                }
                "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => {
                    let declared: Vec<_> = child_of_kind(n, "throws")
                        .into_iter()
                        .flat_map(children)
                        .map(|t| self.type_at(t))
                        .collect();
                    thrown.retain(|t| !declared.iter().any(|d| self.graph.is_subtype(t, &d.name)));
                    return (
                        thrown,
                        Some(n).filter(|n| n.kind() != "compact_constructor_declaration"),
                    );
                }
                "class_body" | "interface_body" | "enum_body" => return (thrown, None),
                _ => {}
            }
            inner = n;
        }
        (thrown, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::{parse, read_tree};
    use crate::types::{Origin, TypeEntry, Types};
    use std::path::Path;
    use std::sync::Arc;

    struct World(Arc<crate::decl::SourceUnit>);

    impl Types for World {
        fn find(&self, canonical: &str) -> Option<TypeEntry> {
            let decl = self.0.types.iter().find(|t| t.name == canonical)?;
            let origin = Origin::Source {
                path: Arc::from(Path::new("A.java")),
                unit: self.0.clone(),
            };
            Some(TypeEntry {
                decl: Arc::new(decl.clone()),
                origin,
            })
        }
    }

    /// A little `java.lang` in the package `java.lang`, so that it is found.
    const LANG: &str = "package java.lang;
        class Object {} class String {} class Throwable {} class Error extends Throwable {}
        class Exception extends Throwable {} class RuntimeException extends Exception {}
        class IOException extends Exception {} class FileMissing extends IOException {}
        interface AutoCloseable { void close() throws Exception; }
        class File implements AutoCloseable { File() throws FileMissing {} String read() throws IOException { return null; } public void close() throws IOException {} }
        interface Job { void run(); } interface Risky { void run() throws Exception; }
        class Maybe<T> { <X extends Throwable> T orThrow(Source<X> s) throws X { return null; } }
        interface Source<T> { T get(); }
        class A { Maybe<String> maybe; void job(Job j) {} void risky(Risky r) {} void test() { CODE } }";

    fn thrown(code: &str) -> String {
        let text = LANG.replace("CODE", code);
        let tree = parse(&text);
        assert!(!tree.root_node().has_error(), "{code}");
        let unit = Arc::new(read_tree(&text, &tree));
        let world = World(unit.clone());
        let analysis = Analysis::new(&world, &text, &tree, &unit);
        let at = text.find("void test()").unwrap();
        let method = tree.root_node().descendant_for_byte_range(at, at + 8).unwrap();
        let body = method.child_by_field_name("body").expect("a method");
        let names = analysis.thrown_in(body);
        names.iter().map(TypeRef::display).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn exceptions_of_calls_and_statements() {
        assert_eq!(
            thrown("File f = new File(); f.read();"),
            "FileMissing IOException"
        );
        assert_eq!(thrown("throw new RuntimeException();"), "");
        assert_eq!(thrown("throw new Exception();"), "Exception");
        assert_eq!(thrown("job(() -> new File());"), "");
    }

    #[test]
    fn what_is_caught_does_not_get_out() {
        assert_eq!(thrown("try { new File(); } catch (IOException e) {}"), "");
        assert_eq!(
            thrown("try { new File().read(); } catch (FileMissing e) {}"),
            "IOException"
        );
        assert_eq!(
            thrown("try { new File(); } catch (IOException e) { throw new Exception(); }"),
            "Exception"
        );
        assert_eq!(
            thrown("try { new File(); } catch (Exception e) { throw e; }"),
            "FileMissing"
        );
    }

    #[test]
    fn closing_resources_can_fail_too() {
        assert_eq!(thrown("try (File f = null) {}"), "IOException");
        assert_eq!(
            thrown("try (File f = new File()) {} catch (FileMissing e) {}"),
            "IOException"
        );
    }

    #[test]
    fn an_exception_that_is_a_parameter() {
        assert_eq!(thrown("maybe.orThrow(() -> new IOException());"), "IOException");
        assert_eq!(thrown("maybe.orThrow(() -> new RuntimeException());"), "");
    }
}
