//! What is in the project: its files and everything its Java code declares.

use crate::files::{decode, is_excluded_dir};
use rayon::prelude::*;
use sampan_java::decl::{MemberKind, SourceUnit, TypeKind};
use sampan_java::types::{Origin, TypeEntry};
use sampan_java::{lombok, syntax};
use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::path::Path;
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

    /// Takes over what happened to these files and folders.
    pub fn refresh(&mut self, root: &Path, changed: &[impl AsRef<Path>]) {
        for path in changed.iter().map(AsRef::as_ref) {
            let gone: Vec<_> = self
                .files
                .keys()
                .filter(|p| p.starts_with(path))
                .cloned()
                .collect();
            for p in &gone {
                self.forget(p);
                self.files.remove(p);
            }
            let hidden = path
                .ancestors()
                .take_while(|p| *p != root)
                .any(|p| p.is_dir() && is_excluded_dir(p));
            if !hidden && path.exists() {
                // Also right for a single file, and it applies `.gitignore`.
                let found = find_files_below(root, path);
                self.add(&found);
            }
        }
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
        let has_main = |t: &TypeEntry| {
            t.decl.members.iter().any(|m| {
                let string_array =
                    |p: &sampan_java::decl::Param| p.ty.name.ends_with("String") && p.ty.dims == 1;
                m.name == "main"
                    && m.kind == MemberKind::Method
                    && m.is_static()
                    && m.params.len() == 1
                    && m.params.iter().all(string_array)
            })
        };
        let mut found: Vec<_> = self
            .types()
            .filter(|t| !matches!(t.decl.kind, TypeKind::Annotation) && has_main(t))
            .map(|t| (t, t.decl.annotation("SpringBootApplication").is_some()))
            .collect();
        found.sort_by(|(a, x), (b, y)| (!x, &a.decl.name).cmp(&(!y, &b.decl.name)));
        found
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

fn find_files(root: &Path) -> Vec<Arc<Path>> {
    find_files_below(root, root)
}

fn find_files_below(root: &Path, start: &Path) -> Vec<Arc<Path>> {
    let found = parking_lot::Mutex::new(Vec::new());
    let wanted = start.to_path_buf();
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .git_global(false)
        .filter_entry(move |e| {
            // Only the way to `start` and what lies below it is visited, but
            // the walk begins at the root because of the ignore files there.
            let related = e.path().starts_with(&wanted) || wanted.starts_with(e.path());
            related
                && !(e.depth() > 0 && e.file_type().is_some_and(|t| t.is_dir()) && is_excluded_dir(e.path()))
        })
        .build_parallel()
        .run(|| {
            Box::new(|entry| {
                if let Ok(entry) = entry
                    && entry.file_type().is_some_and(|t| t.is_file())
                    && entry.file_name() != ".DS_Store"
                {
                    found.lock().push(Arc::from(entry.into_path()));
                }
                ignore::WalkState::Continue
            })
        });
    found.into_inner()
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
