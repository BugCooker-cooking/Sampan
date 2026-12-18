//! The way from a class to its tests and back.

use super::parts;
use super::runner::Framework;
use crate::compile::Part;
use crate::error::{ErrorCode, HostError, Result};
use crate::files::{self, NewEntry};
use crate::index::source_path;
use crate::nav::Location;
use crate::project::{Project, Snapshot};
use sampan_java::decl::{Flags, MemberKind, SourceUnit, TypeDecl};
use sampan_java::syntax;
use sampan_java::types::TypeEntry;
use sampan_maven::Module;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use ts_rs::TS;

/// What belongs to a class: its tests, or what it tests.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Counterpart {
    /// Whether the file itself belongs to the tests.
    pub is_test: bool,
    pub found: Vec<Location>,
    /// What a new test could look like.
    pub proposal: Option<TestProposal>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestProposal {
    pub class_name: String,
    /// The folder it belongs to. It does not have to exist.
    pub folder: String,
    /// Like `JUnit 5`, or empty if the module has nothing to test with.
    pub framework: String,
    /// The methods that could be tested.
    pub methods: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewTest {
    /// The file with the class that is going to be tested.
    pub path: String,
    pub class_name: String,
    pub methods: Vec<String>,
    /// Whether there is something to do before each test.
    pub set_up: bool,
}

/// What a class tests if it is named like most tests are.
fn subject(name: &str) -> Option<&str> {
    const ENDS: [&str; 5] = ["ITCase", "TestCase", "Tests", "Test", "IT"];
    let found = ENDS.iter().find_map(|end| name.strip_suffix(end));
    found
        .or_else(|| name.strip_prefix("Test"))
        .filter(|rest| !rest.is_empty())
}

/// A name without its last word, so `PriceRounding` becomes `Price`.
fn shorter(name: &str) -> Option<&str> {
    let at = name.rfind(char::is_uppercase)?;
    (at > 0).then(|| &name[..at])
}

/// The first class in a file that has its name, or else the first one at all.
fn main_type<'u>(unit: &'u SourceUnit, path: &Path) -> Option<&'u TypeDecl> {
    let stem = path.file_stem()?.to_str()?;
    let named = unit.types.iter().find(|t| t.simple_name() == stem);
    named.or_else(|| unit.types.first())
}

/// The classes of a project that can be tested, and those that test.
struct Pairs<'s> {
    snapshot: &'s Snapshot,
    /// Those that can be tested, by their simple name.
    named: HashMap<&'s str, Vec<&'s TypeEntry>>,
    tests: Vec<&'s TypeEntry>,
}

impl<'s> Pairs<'s> {
    fn new(snapshot: &'s Snapshot) -> Self {
        let mut pairs = Pairs {
            snapshot,
            named: HashMap::new(),
            tests: Vec::new(),
        };
        for entry in snapshot.index.types() {
            let Some(unit) = entry.unit() else { continue };
            let is_top = entry.decl.name.rsplit_once('.').map_or("", |(p, _)| p) == unit.package;
            let Some(path) = source_path(entry).filter(|_| is_top) else {
                continue;
            };
            let Some(module) = snapshot.reactor.module_of(path) else {
                continue;
            };
            match Part::of(module, path) {
                Part::Main => pairs
                    .named
                    .entry(entry.decl.simple_name())
                    .or_default()
                    .push(entry),
                Part::Tests => pairs.tests.push(entry),
            }
        }
        pairs
    }

    /// What a test is for. Usually this is one class.
    fn subjects(&self, test: &TypeEntry) -> Vec<&'s TypeEntry> {
        let Some(name) = subject(test.decl.simple_name()) else {
            return Vec::new();
        };
        let package = test.unit().map_or("", |u| u.package.as_str());
        let near = |name: &str| -> Vec<&'s TypeEntry> {
            let all = self.named.get(name).into_iter().flatten().copied();
            all.filter(|e| e.unit().is_some_and(|u| u.package == package))
                .collect()
        };
        let exact = near(name);
        if !exact.is_empty() {
            return exact;
        }
        if let Some(elsewhere) = self.named.get(name) {
            return elsewhere.clone();
        }
        // `PriceRoundingTest` is about `Price`, unless there is something closer.
        let words = std::iter::successors(shorter(name), |n| shorter(n));
        words
            .map(near)
            .find(|found| !found.is_empty())
            .unwrap_or_default()
    }

    fn tests_of(&self, path: &Path) -> Vec<&'s TypeEntry> {
        let is_for_it = |t: &&&TypeEntry| {
            let subjects = self.subjects(t);
            subjects.iter().any(|s| source_path(s) == Some(path))
        };
        let mut found: Vec<&TypeEntry> = self.tests.iter().filter(is_for_it).copied().collect();
        // The one with the shortest name is the most general.
        found.sort_by_key(|t| (t.decl.simple_name().len(), t.decl.name.clone()));
        found
    }

    fn of(&self, path: &Path, part: Part) -> Vec<&'s TypeEntry> {
        match part {
            Part::Main => self.tests_of(path),
            Part::Tests => {
                let unit = self.snapshot.index.unit(path);
                let decl = unit.and_then(|u| main_type(u, path));
                let entries = decl.map_or(&[][..], |d| self.snapshot.index.named(&d.name));
                let this = entries.iter().find(|e| source_path(e) == Some(path));
                this.map(|t| self.subjects(t)).unwrap_or_default()
            }
        }
    }
}

/// How tests are written with the dependencies of a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialect {
    JUnit5,
    JUnit4,
    JUnit3,
}

impl Dialect {
    fn of(m: &Module) -> Option<Self> {
        let parts = parts(m);
        let has_jupiter = parts.iter().any(|c| c.artifact_id == "junit-jupiter-api");
        Some(match Framework::choose(&parts, &[])? {
            Framework::Platform if has_jupiter => Dialect::JUnit5,
            Framework::JUnit3 => Dialect::JUnit3,
            _ => Dialect::JUnit4,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Dialect::JUnit5 => "JUnit 5",
            Dialect::JUnit4 => "JUnit 4",
            Dialect::JUnit3 => "JUnit 3",
        }
    }

    /// A new test class, and where somebody would go on writing.
    fn write(self, package: &str, new: &NewTest) -> (String, usize) {
        let mut text = String::new();
        if !package.is_empty() {
            text += &format!("package {package};\n\n");
        }
        let (test, before, assertions) = match self {
            Dialect::JUnit5 => (
                "org.junit.jupiter.api.Test",
                "org.junit.jupiter.api.BeforeEach",
                "org.junit.jupiter.api.Assertions",
            ),
            Dialect::JUnit4 => ("org.junit.Test", "org.junit.Before", "org.junit.Assert"),
            Dialect::JUnit3 => ("", "", ""),
        };
        if self == Dialect::JUnit3 {
            text += "import junit.framework.TestCase;\n\n";
        } else {
            if new.set_up {
                text += &format!("import {before};\n");
            }
            text += &format!("import {test};\n\nimport static {assertions}.*;\n\n");
        }
        let visible = if self == Dialect::JUnit5 { "" } else { "public " };
        let extends = if self == Dialect::JUnit3 {
            " extends TestCase"
        } else {
            ""
        };
        text += &format!("{visible}class {}{extends} {{\n", new.class_name);

        let mut cursor = None;
        let mut method = |annotation: &str, visible: &str, name: &str| {
            text += "\n";
            if self != Dialect::JUnit3 {
                text += &format!("    @{annotation}\n");
            }
            text += &format!("    {visible}void {name}() {{\n        ");
            cursor.get_or_insert(text.len());
            text += "\n    }\n";
        };
        if new.set_up {
            let name = before.rsplit('.').next().unwrap_or_default();
            let visible = if self == Dialect::JUnit3 {
                "protected "
            } else {
                visible
            };
            method(name, visible, "setUp");
        }
        for name in &new.methods {
            let name = match self {
                Dialect::JUnit3 => {
                    let (first, rest) = name.split_at(name.chars().next().map_or(0, char::len_utf8));
                    format!("test{}{rest}", first.to_uppercase())
                }
                _ => name.clone(),
            };
            method("Test", visible, &name);
        }
        let cursor = cursor.unwrap_or_else(|| {
            text += "\n    ";
            let at = text.len();
            text.push('\n');
            at
        });
        text += "}\n";
        (text, cursor)
    }
}

impl Project {
    pub fn counterpart(&self, path: &Path) -> Result<Counterpart> {
        let snapshot = self.snapshot();
        let nothing = || HostError::invalid("the file does not belong to a Maven module");
        let module = snapshot.reactor.module_of(path).ok_or_else(nothing)?;
        let part = Part::of(module, path);
        let pairs = Pairs::new(&snapshot);
        let found = pairs.of(path, part);
        Ok(Counterpart {
            is_test: part == Part::Tests,
            found: found.into_iter().map(|e| self.locate_type(e)).collect(),
            proposal: match part {
                Part::Main => propose(&snapshot, module, path),
                Part::Tests => None,
            },
        })
    }

    /// Writes a new test class. Returns where to go on.
    pub fn create_test(&self, new: &NewTest) -> Result<Location> {
        if !syntax::is_name(&new.class_name) || !new.methods.iter().all(|m| syntax::is_name(m)) {
            return Err(HostError::invalid(format!("not a name: {}", new.class_name)));
        }
        let snapshot = self.snapshot();
        let tested = Path::new(&new.path);
        let nothing = || HostError::not_found(&new.path);
        let module = snapshot.reactor.module_of(tested).ok_or_else(nothing)?;
        let proposal = propose(&snapshot, module, tested).ok_or_else(nothing)?;
        let dialect = Dialect::of(module).ok_or_else(|| {
            let module = &module.coordinates.artifact_id;
            HostError::new(ErrorCode::NoTestFramework, format!("{module}: JUnit"))
        })?;
        let package = snapshot.index.unit(tested).map_or("", |u| u.package.as_str());
        let (text, cursor) = dialect.write(package, new);
        let path = Path::new(&proposal.folder).join(format!("{}.java", new.class_name));
        let path = files::resolve(&self.root, &path.to_string_lossy())?;
        files::create(&path, NewEntry::File, &text)?;
        let before = &text[..cursor];
        let line = before.matches('\n').count() as u32;
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .encode_utf16()
            .count() as u32;
        Ok(Location {
            path: path.to_string_lossy().into_owned(),
            library_type: None,
            span: sampan_java::decl::Span {
                line,
                column,
                end_column: column,
                offset: cursor as u32,
            },
            title: new.class_name.clone(),
            container: package.to_owned(),
        })
    }
}

fn propose(snapshot: &Snapshot, module: &Module, path: &Path) -> Option<TestProposal> {
    let unit = snapshot.index.unit(path)?;
    let decl = main_type(unit, path)?;
    let mut folder = module.test_sources.first()?.clone();
    folder.extend(unit.package.split('.').filter(|p| !p.is_empty()));
    let mut methods: Vec<String> = Vec::new();
    for m in &decl.members {
        let is_hidden = m.flags.intersects(Flags::PRIVATE | Flags::GENERATED);
        if m.kind == MemberKind::Method && !is_hidden && !methods.contains(&m.name) {
            methods.push(m.name.clone());
        }
    }
    Some(TestProposal {
        class_name: format!("{}Test", decl.simple_name()),
        folder: folder.to_string_lossy().into_owned(),
        framework: Dialect::of(module).map_or("", Dialect::name).to_owned(),
        methods,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_tests() {
        assert_eq!(subject("PriceTest"), Some("Price"));
        assert_eq!(subject("PriceTests"), Some("Price"));
        assert_eq!(subject("PriceIT"), Some("Price"));
        assert_eq!(subject("PriceTestCase"), Some("Price"));
        assert_eq!(subject("TestPrice"), Some("Price"));
        assert_eq!(subject("Test"), None);
        assert_eq!(subject("Helper"), None);
        assert_eq!(shorter("PriceRounding"), Some("Price"));
        assert_eq!(shorter("Price"), None);
        assert_eq!(shorter("价格"), None);
    }

    fn new_test(methods: &[&str], set_up: bool) -> NewTest {
        NewTest {
            path: String::new(),
            class_name: "PriceTest".into(),
            methods: methods.iter().map(|m| m.to_string()).collect(),
            set_up,
        }
    }

    /// With `|` where the cursor is.
    fn written(dialect: Dialect, package: &str, new: &NewTest) -> String {
        let (mut text, cursor) = dialect.write(package, new);
        text.insert(cursor, '|');
        text
    }

    #[test]
    fn a_new_test_for_each_version() {
        assert_eq!(
            written(Dialect::JUnit5, "shop", &new_test(&["cents", "add"], false)),
            "package shop;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.*;

class PriceTest {

    @Test
    void cents() {
        |
    }

    @Test
    void add() {
        
    }
}
"
        );
        assert_eq!(
            written(Dialect::JUnit4, "", &new_test(&[], true)),
            "import org.junit.Before;
import org.junit.Test;

import static org.junit.Assert.*;

public class PriceTest {

    @Before
    public void setUp() {
        |
    }
}
"
        );
        assert_eq!(
            written(Dialect::JUnit3, "shop", &new_test(&["cents"], false)),
            "package shop;

import junit.framework.TestCase;

public class PriceTest extends TestCase {

    public void testCents() {
        |
    }
}
"
        );
        let empty = written(Dialect::JUnit5, "", &new_test(&[], false));
        assert!(empty.ends_with("class PriceTest {\n\n    |\n}\n"), "{empty}");
    }
}
