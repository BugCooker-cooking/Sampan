//! Which classes and methods are tests.
//!
//! Annotations are followed the way the JUnit Platform does it: whatever leads
//! to `@Testable` marks a test. This covers `@ParameterizedTest`, annotations
//! of one's own, and engines nobody here has heard of.

use crate::index::binary_name;
use crate::nav::Document;
use sampan_java::decl::{Flags, Member, MemberKind, TypeKind, TypeRef};
use sampan_java::types::{Graph, Origin, TypeEntry, Types};
use serde::Serialize;
use ts_rs::TS;

/// What it takes to run a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// An engine for the JUnit Platform, like that of JUnit 5.
    Platform,
    /// JUnit 4, which runs the tests for JUnit 3 as well.
    Classic,
    TestNg,
}

/// A test class or a test method in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestMark {
    /// The line of the name, counted from 0.
    pub line: u32,
    /// The lines of the whole declaration.
    pub from: u32,
    pub to: u32,
    /// The simple name.
    pub name: String,
    /// The binary name of the class.
    pub class_name: String,
    /// Empty for a class.
    pub method: String,
    /// The simple names of the parameter types, separated by commas.
    pub params: String,
}

pub struct Finder<'a> {
    graph: Graph<'a>,
}

const NESTED: &str = "org.junit.jupiter.api.Nested";

impl<'a> Finder<'a> {
    pub fn new(types: &'a dyn Types) -> Self {
        Finder {
            graph: Graph { types },
        }
    }

    /// The type an annotation stands for, as written on this type or on one of
    /// its members.
    fn annotation(&self, name: &str, on: &TypeEntry) -> Option<TypeEntry> {
        match &on.origin {
            Origin::Source { unit, .. } => self.graph.resolve_name(name, unit, &on.decl.name),
            Origin::Library { .. } => self.graph.types.find(name),
        }
    }

    fn meaning(&self, name: &str, on: &TypeEntry, depth: u32) -> Option<Style> {
        let found = self.annotation(name, on)?;
        match found.decl.name.as_str() {
            "org.junit.platform.commons.annotation.Testable" => Some(Style::Platform),
            "org.junit.Test" => Some(Style::Classic),
            "org.testng.annotations.Test" => Some(Style::TestNg),
            // Some of these are annotated with each other.
            name if depth > 6 || name.starts_with("java.lang.") => None,
            _ => {
                let mut above = found.decl.annotations.iter();
                above.find_map(|a| self.meaning(&a.name, &found, depth + 1))
            }
        }
    }

    /// Whether this is a test by itself. Not only methods can be: ArchUnit
    /// has rules in fields.
    fn member(&self, m: &Member, owner: &TypeEntry) -> Option<Style> {
        if m.flags.contains(Flags::GENERATED) || m.kind == MemberKind::Constructor {
            return None;
        }
        let declared = m.annotations.iter().find_map(|a| self.meaning(&a.name, owner, 0));
        declared.or_else(|| {
            let is_named = m.kind == MemberKind::Method
                && m.name.starts_with("test")
                && m.params.is_empty()
                && m.ty.name == "void"
                && m.flags.contains(Flags::PUBLIC);
            let owner = TypeRef::new(owner.decl.name.clone());
            (is_named && self.graph.is_subtype(&owner, "junit.framework.TestCase")).then_some(Style::Classic)
        })
    }

    /// Whether there are tests in a class, in what it inherits or in the
    /// classes inside of it.
    pub fn class(&self, entry: &TypeEntry) -> Option<Style> {
        if matches!(entry.decl.kind, TypeKind::Annotation | TypeKind::Enum) {
            return None;
        }
        let annotations = || entry.decl.annotations.iter();
        let members = |owner: &TypeEntry| owner.decl.members.iter().find_map(|m| self.member(m, owner));
        annotations()
            .find_map(|a| self.meaning(&a.name, entry, 0))
            .or_else(|| {
                let start = TypeRef::new(entry.decl.name.clone());
                self.graph.walk(&start, |_, above| members(above))
            })
            .or_else(|| {
                let unit = entry.unit()?;
                let inside = unit.types.iter().filter(|t| {
                    let rest = t.name.strip_prefix(&entry.decl.name);
                    rest.and_then(|r| r.strip_prefix('.'))
                        .is_some_and(|r| !r.contains('.'))
                });
                inside
                    .filter_map(|t| self.graph.types.find(&t.name))
                    .filter(|t| self.is_nested(t))
                    .find_map(|t| self.class(&t))
            })
            .or_else(|| {
                // Suites and other ways to find tests somewhere else.
                let runs_with = |a: &sampan_java::decl::Annotation| {
                    self.annotation(&a.name, entry)
                        .is_some_and(|t| t.decl.name == "org.junit.runner.RunWith")
                };
                (annotations().any(runs_with) && !is_abstract(entry)).then_some(Style::Classic)
            })
    }

    fn is_nested(&self, entry: &TypeEntry) -> bool {
        let is_it = |name: &str| {
            self.annotation(name, entry)
                .is_some_and(|t| t.decl.name == NESTED)
        };
        entry.decl.annotations.iter().any(|a| is_it(&a.name))
    }

    /// Whether a framework can make an instance of this class: it is not an
    /// inner class, except for those that are made for this.
    fn can_be_made(&self, entry: &TypeEntry, package: &str) -> bool {
        let is_top = entry.decl.name.rsplit_once('.').map_or("", |(p, _)| p) == package;
        is_top || entry.decl.flags.contains(Flags::STATIC) || self.is_nested(entry)
    }
}

/// Such a class has no tests to run, but the classes that extend it do.
pub fn is_abstract(entry: &TypeEntry) -> bool {
    entry.decl.flags.contains(Flags::ABSTRACT) || entry.decl.is_interface()
}

/// The tests in a file, from top to bottom.
pub fn marks(document: &Document) -> Vec<TestMark> {
    let mut found = Vec::new();
    each_mark(document, |_, mark| found.push(mark));
    found.sort_by_key(|m| m.line);
    found
}

/// Keep the exact name offset when matching a test with its declaration.
pub(crate) fn each_mark(document: &Document, mut emit: impl FnMut(u32, TestMark)) {
    let finder = Finder::new(&document.view);
    let package = &document.unit.package;
    let lines = |offset: u32, kinds: &[&str]| {
        let offset = offset as usize;
        let mut node = document
            .tree
            .root_node()
            .descendant_for_byte_range(offset, offset)?;
        while !kinds.contains(&node.kind()) {
            node = node.parent()?;
        }
        Some((node.start_position().row as u32, node.end_position().row as u32))
    };
    for decl in &document.unit.types {
        let Some(entry) = document.view.find(&decl.name) else {
            continue;
        };
        if !finder.can_be_made(&entry, package) || finder.class(&entry).is_none() {
            continue;
        }
        let class_name = binary_name(package, &decl.name);
        let kinds = ["class_declaration", "record_declaration", "interface_declaration"];
        let (from, to) = lines(decl.span.offset, &kinds).unwrap_or((decl.span.line, decl.span.line));
        emit(
            decl.span.offset,
            TestMark {
                line: decl.span.line,
                from,
                to,
                name: decl.simple_name().to_owned(),
                class_name: class_name.clone(),
                method: String::new(),
                params: String::new(),
            },
        );
        for m in decl.members.iter().filter(|m| m.kind == MemberKind::Method) {
            if finder.member(m, &entry).is_none() {
                continue;
            }
            let (from, to) =
                lines(m.span.offset, &["method_declaration"]).unwrap_or((m.span.line, m.span.line));
            let params = m.params.iter().map(|p| {
                let erased = TypeRef {
                    args: Vec::new(),
                    ..p.ty.clone()
                };
                erased.display()
            });
            emit(
                m.span.offset,
                TestMark {
                    line: m.span.line,
                    from,
                    to,
                    name: m.name.clone(),
                    class_name: class_name.clone(),
                    method: m.name.clone(),
                    params: params.collect::<Vec<_>>().join(","),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use crate::project::Snapshot;
    use std::path::Path;
    use std::sync::Arc;

    const JUNIT: [(&str, &str); 8] = [
        (
            "Testable.java",
            "package org.junit.platform.commons.annotation; public @interface Testable {}",
        ),
        (
            "jupiter/Test.java",
            "package org.junit.jupiter.api; import org.junit.platform.commons.annotation.Testable; @Testable public @interface Test {}",
        ),
        (
            "TestTemplate.java",
            "package org.junit.jupiter.api; import org.junit.platform.commons.annotation.Testable; @Testable public @interface TestTemplate {}",
        ),
        (
            "ParameterizedTest.java",
            "package org.junit.jupiter.params; import org.junit.jupiter.api.TestTemplate; @TestTemplate public @interface ParameterizedTest {}",
        ),
        (
            "Nested.java",
            "package org.junit.jupiter.api; public @interface Nested {}",
        ),
        ("Test.java", "package org.junit; public @interface Test {}"),
        (
            "RunWith.java",
            "package org.junit.runner; public @interface RunWith { Class<?> value(); }",
        ),
        (
            "TestCase.java",
            "package junit.framework; public abstract class TestCase {}",
        ),
    ];

    /// `class` or `class.method` with the line and the parameters.
    fn marks_of(more: &[(&str, &str)], text: &str) -> Vec<String> {
        let tmp = tempfile::tempdir().unwrap();
        for (name, text) in JUNIT.iter().chain(more) {
            let path = tmp.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let snapshot = Snapshot {
            index: Arc::new(Index::scan(tmp.path())),
            ..Default::default()
        };
        let document = Document::new(&snapshot, Path::new("/T.java"), text.to_owned(), true);
        let show = |m: TestMark| match m.method.as_str() {
            "" => format!("{} {}-{}", m.class_name, m.from, m.to),
            method => format!("{}.{method}({}) {}", m.class_name, m.params, m.line),
        };
        marks(&document).into_iter().map(show).collect()
    }

    #[test]
    fn annotations_are_followed_to_their_meaning() {
        let own = (
            "Slow.java",
            "package p; import org.junit.jupiter.api.Test; @Test public @interface Slow {}",
        );
        let text = "package p;
import org.junit.jupiter.api.*;
import org.junit.jupiter.params.ParameterizedTest;
class PriceTest {
    @Test
    void adds() {
    }
    @ParameterizedTest void rounds(java.util.List<String> all, int[] cents) {}
    @Slow void sums() {}
    @BeforeEach void prepare() {}
    @org.junit.jupiter.api.Test void qualified() {}
    @Nested class Empty {}
    @Nested class Discounts { @Test void apply() {} }
    class Inner { @Test void never() {} }
    static class Helper { void adds() {} }
}
class Unrelated { @Override public String toString() { return null; } }
";
        assert_eq!(
            marks_of(&[own], text),
            [
                "p.PriceTest 3-15",
                "p.PriceTest.adds() 5",
                "p.PriceTest.rounds(List,int[]) 7",
                "p.PriceTest.sums() 8",
                "p.PriceTest.qualified() 10",
                "p.PriceTest$Discounts 12-12",
                "p.PriceTest$Discounts.apply() 12",
            ]
        );
    }

    #[test]
    fn older_kinds_of_tests() {
        let classic = "import org.junit.Test; public class OldTest { @Test public void works() {} }";
        assert_eq!(marks_of(&[], classic), ["OldTest 0-0", "OldTest.works() 0"]);
        let ancient = "public class AncientTest extends junit.framework.TestCase { public void testIt() {} public void test(int x) {} void testNot() {} }";
        assert_eq!(
            marks_of(&[], ancient),
            ["AncientTest 0-0", "AncientTest.testIt() 0"]
        );
        let suite = "import org.junit.runner.RunWith; @RunWith(Suite.class) public class AllTests {}";
        assert_eq!(marks_of(&[], suite), ["AllTests 0-0"]);
        let unknown = "import org.testng.annotations.Test; class A { @Test void x() {} }";
        assert!(
            marks_of(&[], unknown).is_empty(),
            "nobody knows what this annotation is"
        );
    }

    #[test]
    fn tests_can_be_inherited() {
        let base = (
            "Base.java",
            "package p; import org.junit.jupiter.api.Test; abstract class Base { @Test void common() {} }",
        );
        assert_eq!(
            marks_of(&[base], "package p; class ConcreteTest extends Base {}"),
            ["p.ConcreteTest 0-0"]
        );
        let contract = (
            "Contract.java",
            "package p; import org.junit.jupiter.api.Test; interface Contract { @Test default void holds() {} }",
        );
        assert_eq!(
            marks_of(&[contract], "package p; class ImplTest implements Contract {}"),
            ["p.ImplTest 0-0"]
        );
    }
}
