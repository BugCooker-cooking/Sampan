//! What is in the project: its files and everything its Java code declares.

use crate::files::{Nature, decode, is_excluded_dir};
use rayon::prelude::*;
use sampan_java::decl::{Flags, Member, MemberKind, SourceUnit, TypeDecl, TypeKind, TypeRef};
use sampan_java::types::{Origin, TypeEntry};
use sampan_java::{lombok, syntax};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct Index {
    files: HashMap<Arc<Path>, Option<Arc<SourceUnit>>>,
    /// Two modules may declare a type with the same name.
    types: HashMap<String, Vec<TypeEntry>>,
    /// The packages with code, and how many files each of them has.
    packages: BTreeMap<String, usize>,
}

impl Index {
    /// Reads a whole project. Honours `.gitignore`.
    pub fn scan(root: &Path) -> Self {
        let mut index = Index::default();
        index.add(&find_files(root));
        index
    }

    fn add(&mut self, paths: &[Arc<Path>]) {
        let read: Vec<_> = paths.par_iter().map(|p| (p.clone(), read_java(p))).collect();
        self.take(read);
    }

    /// How it would be if these Java files had other names and texts.
    pub fn with(&self, files: Vec<(Arc<Path>, Arc<Path>, String)>) -> Self {
        let mut index = self.clone();
        for (old, ..) in &files {
            index.forget(old);
            index.files.remove(old);
        }
        let read = files
            .into_par_iter()
            .map(|(_, new, text)| (new, Some(Arc::new(read_unit(&text)))));
        index.take(read.collect());
        index
    }

    /// Overlay an already parsed editor buffer on a request-local index.
    pub(crate) fn with_editor(index: &mut Arc<Self>, path: &Path, unit: &Arc<SourceUnit>) {
        if index.unit(path) != Some(unit) {
            Arc::make_mut(index).take(vec![(Arc::from(path), Some(unit.clone()))]);
        }
    }

    fn take(&mut self, read: Vec<(Arc<Path>, Option<Arc<SourceUnit>>)>) {
        for (path, unit) in read {
            self.forget(&path);
            for decl in unit.iter().flat_map(|u| &u.types) {
                let origin = Origin::Source {
                    path: path.clone(),
                    unit: unit.clone().expect("it has types"),
                };
                let entry = TypeEntry {
                    decl: Arc::new(decl.clone()),
                    origin,
                };
                self.types.entry(decl.name.clone()).or_default().push(entry);
            }
            if let Some(unit) = &unit {
                *self.packages.entry(unit.package.clone()).or_default() += 1;
            }
            self.files.insert(path, unit);
        }
    }

    fn forget(&mut self, path: &Path) {
        let Some(Some(unit)) = self.files.remove(path) else {
            return;
        };
        for decl in &unit.types {
            if let Some(entries) = self.types.get_mut(&decl.name) {
                entries.retain(|e| source_path(e) != Some(path));
                if entries.is_empty() {
                    self.types.remove(&decl.name);
                }
            }
        }
        if let Some(count) = self.packages.get_mut(&unit.package) {
            *count -= 1;
            if *count == 0 {
                self.packages.remove(&unit.package);
            }
        }
    }

    /// Refresh a batch in one walk, including ignore rules from parent
    /// directories. Return its visible files for other watcher consumers.
    pub fn refresh(&mut self, root: &Path, changed: &[impl AsRef<Path>]) -> Vec<Arc<Path>> {
        let wanted: BTreeSet<PathBuf> = changed
            .iter()
            .map(|p| change_scope(p.as_ref()).to_owned())
            .collect();
        if wanted.is_empty() {
            return vec![];
        }
        if wanted.iter().all(|p| self.files.contains_key(p.as_path())) {
            for path in &wanted {
                self.forget(path);
            }
        } else {
            // A folder may now have disappeared along with all its files.
            let gone: Vec<_> = self
                .files
                .keys()
                .filter(|p| p.ancestors().any(|a| wanted.contains(a)))
                .cloned()
                .collect();
            for p in gone {
                self.forget(&p);
            }
        }
        let found = find_files_below(root, wanted);
        self.add(&found);
        found
    }

    pub fn files(&self) -> impl Iterator<Item = &Arc<Path>> {
        self.files.keys()
    }

    pub fn java_files(&self) -> impl Iterator<Item = (&Arc<Path>, &Arc<SourceUnit>)> {
        self.files.iter().filter_map(|(p, u)| Some((p, u.as_ref()?)))
    }

    pub fn unit(&self, path: &Path) -> Option<&Arc<SourceUnit>> {
        self.files.get(path)?.as_ref()
    }

    pub fn types(&self) -> impl Iterator<Item = &TypeEntry> {
        self.types.values().flatten()
    }

    pub fn named(&self, canonical: &str) -> &[TypeEntry] {
        self.types.get(canonical).map_or(&[], Vec::as_slice)
    }

    /// Whether the project has code in this package or in one below it.
    pub fn has_package(&self, package: &str) -> bool {
        self.packages
            .range::<str, _>((Bound::Included(package), Bound::Unbounded))
            .map(|(name, _)| name)
            .take_while(|name| name.starts_with(package))
            .any(|name| name.len() == package.len() || name[package.len()..].starts_with('.'))
    }

    /// The packages with code, in order.
    pub fn packages(&self) -> impl Iterator<Item = &str> {
        self.packages.keys().map(String::as_str)
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Classes that can be started: those with a `main` method.
    pub fn main_types(&self) -> Vec<(&TypeEntry, bool)> {
        let mut found: Vec<_> = self
            .types()
            .filter(|t| has_main(&t.decl))
            .map(|t| (t, t.decl.annotation("SpringBootApplication").is_some()))
            .collect();
        found.sort_by(|(a, x), (b, y)| (!x, &a.decl.name).cmp(&(!y, &b.decl.name)));
        found
    }
}

/// Use the same overload for discovery and the button next to its declaration.
pub(crate) fn main_method(decl: &TypeDecl) -> Option<&Member> {
    if decl.kind == TypeKind::Annotation {
        return None;
    }
    decl.members.iter().find(|m| {
        m.name == "main"
            && m.kind == MemberKind::Method
            && m.flags.contains(Flags::PUBLIC | Flags::STATIC)
            && m.ty.name == "void"
            && matches!(&m.params[..], [p] if p.ty.dims == 1 && matches!(p.ty.name.as_str(), "String" | "java.lang.String"))
    })
}

pub fn has_main(decl: &TypeDecl) -> bool {
    main_method(decl).is_some()
}

/// It only chooses a picture, so the names in the file are enough to go by.
pub fn nature_of(decl: &TypeDecl) -> Option<Nature> {
    let is_test = |m: &Member| {
        m.annotations.iter().any(|a| {
            matches!(a.simple_name(), "TestFactory" | "TestTemplate") || a.simple_name().ends_with("Test")
        })
    };
    let is_thrown = |above: &TypeRef| {
        ["Exception", "Error", "Throwable"]
            .iter()
            .any(|end| above.name.ends_with(end))
    };
    match () {
        _ if has_main(decl) => Some(Nature::Runnable),
        _ if decl.kind != TypeKind::Class => None,
        _ if decl.members.iter().any(is_test) => Some(Nature::Test),
        _ if decl.superclass.as_ref().is_some_and(is_thrown) => Some(Nature::Exception),
        _ if decl.flags.contains(Flags::ABSTRACT) => Some(Nature::Abstract),
        _ => None,
    }
}

pub fn source_path(entry: &TypeEntry) -> Option<&Path> {
    match &entry.origin {
        Origin::Source { path, .. } => Some(path),
        Origin::Library { .. } => None,
    }
}

/// `com.acme.Outer$Inner`, the form the JVM uses.
pub fn binary_name(package: &str, canonical: &str) -> String {
    let nested = canonical
        .strip_prefix(package)
        .unwrap_or(canonical)
        .trim_start_matches('.')
        .replace('.', "$");
    if package.is_empty() {
        nested
    } else {
        format!("{package}.{nested}")
    }
}

/// The declarations in Java source, including those Lombok will add.
pub fn read_unit(text: &str) -> SourceUnit {
    let mut unit = syntax::read(text);
    lombok::expand(&mut unit);
    unit
}

fn read_java(path: &Path) -> Option<Arc<SourceUnit>> {
    if path.extension()? != "java" {
        return None;
    }
    let (text, _) = decode(std::fs::read(path).ok()?)?;
    Some(Arc::new(read_unit(&text)))
}

pub(crate) fn find_files(root: &Path) -> Vec<Arc<Path>> {
    find_files_below(root, BTreeSet::from([root.to_owned()]))
}

/// A changed ignore file can hide or reveal its entire directory tree.
pub(crate) fn change_scope(path: &Path) -> &Path {
    match path.file_name().and_then(|n| n.to_str()) {
        Some(".gitignore" | ".ignore") => path.parent().unwrap_or(path),
        _ => path,
    }
}

pub(crate) fn visible_file(root: &Path, file: &Path) -> bool {
    find_files_below(root, BTreeSet::from([file.to_owned()]))
        .iter()
        .any(|p| p.as_ref() == file)
}

pub(crate) fn find_files_below(root: &Path, wanted: BTreeSet<PathBuf>) -> Vec<Arc<Path>> {
    let all = wanted.contains(root);
    let ancestors: BTreeSet<_> = wanted
        .iter()
        .flat_map(|p| p.ancestors().skip(1))
        .filter(|p| p.starts_with(root))
        .map(Path::to_path_buf)
        .collect();
    // Stream the names. Repeated parallel walks keep their work queues
    // around between watcher batches. File reads and parsing use Rayon.
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .git_global(false)
        .filter_entry(move |e| {
            let related =
                all || ancestors.contains(e.path()) || e.path().ancestors().any(|p| wanted.contains(p));
            related
                && !(e.depth() > 0 && e.file_type().is_some_and(|t| t.is_dir()) && is_excluded_dir(e.path()))
        })
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()) && e.file_name() != ".DS_Store")
        .map(|e| Arc::from(e.into_path()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(index: &Index) -> Vec<String> {
        let mut names: Vec<_> = index.types().map(|t| t.decl.name.clone()).collect();
        names.sort();
        names
    }

    #[test]
    fn follows_changes_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let write = |p: &str, text: &str| {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        };
        write("pom.xml", "");
        write(".gitignore", "secret/\n");
        write("secret/Hidden.java", "class Hidden {}");
        write("target/classes/Out.java", "class Out {}");
        write("node_modules/x/X.java", "class X {}");
        let a = write("src/A.java", "package p; class A { static class Inner {} }");
        write("src/old/B.java", "package p; class B {}");

        write("src/Deep.java", "package q.r.s;");
        write("src/Close.java", "package q.rest;");

        let mut index = Index::scan(root);
        assert_eq!(names(&index), ["p.A", "p.A.Inner", "p.B"]);
        assert!(["p", "q", "q.r", "q.r.s"].iter().all(|p| index.has_package(p)));
        assert!(
            !["r", "q.re", "q.r.s.t", "p.A"]
                .iter()
                .any(|p| index.has_package(p))
        );

        write("src/A.java", "package p; class Renamed {}");
        std::fs::remove_dir_all(root.join("src/old")).unwrap();
        let c = write("src/fresh/C.java", "package p; class C {}");
        let ignored = write("secret/More.java", "class More {}");
        let built = write("target/classes/Other.java", "class Other {}");
        index.refresh(
            root,
            &[
                a,
                root.join("src/old"),
                c.parent().unwrap().to_path_buf(),
                ignored,
                built,
            ],
        );
        assert_eq!(names(&index), ["p.C", "p.Renamed"]);
        std::fs::remove_file(root.join("src/Deep.java")).unwrap();
        index.refresh(root, &[root.join("src/Deep.java")]);
        assert!(index.has_package("p") && !index.has_package("q.r") && index.has_package("q.rest"));
        assert!(index.files().all(|p| p.exists()));
    }

    #[test]
    fn finds_what_can_be_started() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("App.java"),
            "@SpringBootApplication public class App { public static void main(String... args) {} }",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("AAA.java"),
            "class AAA { public static void main(String[] a) {} static void main() {} }",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("No.java"),
            "class No { void main(String[] a) {} }",
        )
        .unwrap();
        let index = Index::scan(tmp.path());
        let found: Vec<_> = index
            .main_types()
            .iter()
            .map(|(t, spring)| (t.decl.name.clone(), *spring))
            .collect();
        assert_eq!(found, [("App".to_owned(), true), ("AAA".to_owned(), false)]);
    }
}
