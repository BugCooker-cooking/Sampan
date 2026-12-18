//! Dependency resolution by Maven's rules: the nearest declaration decides the
//! version, the widest path decides the scope.

use crate::model::{Coordinates, Declared, Effective, Exclusions, Key, ModelStore, Scope};
use crate::version;
use indexmap::IndexMap;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Dependency {
    pub coordinates: Coordinates,
    pub scope: Scope,
    /// Index of the dependency that brought this one in.
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub artifact: Artifact,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
#[ts(export)]
pub enum Artifact {
    File(#[ts(type = "string")] PathBuf),
    /// Another module of the same project.
    Module {
        id: usize,
        tests: bool,
    },
    /// Not in the local repository.
    Missing,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Resolution {
    pub dependencies: Vec<Dependency>,
    /// Positions of the direct dependencies in `dependencies`.
    pub direct: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClasspathKind {
    Compile,
    Runtime,
    Test,
}

impl ClasspathKind {
    fn includes(self, scope: Scope) -> bool {
        match self {
            ClasspathKind::Compile => matches!(scope, Scope::Compile | Scope::Provided | Scope::System),
            ClasspathKind::Runtime => matches!(scope, Scope::Compile | Scope::Runtime),
            ClasspathKind::Test => scope != Scope::Import,
        }
    }
}

impl Resolution {
    /// The jars and modules of a class path, in the order Maven uses.
    pub fn classpath(&self, kind: ClasspathKind) -> Vec<&Dependency> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.direct.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            let d = &self.dependencies[i];
            if d.coordinates.extension == "jar" && kind.includes(d.scope) {
                out.push(d);
            }
            stack.extend(d.children.iter().rev());
        }
        out
    }

    pub fn missing(&self) -> impl Iterator<Item = &Dependency> {
        self.dependencies
            .iter()
            .filter(|d| d.artifact == Artifact::Missing)
    }
}

struct Pending {
    declared: Declared,
    parent: Option<usize>,
    exclusions: Vec<Exclusions>,
}

type ConflictKey = (String, String, String, Option<String>);

fn conflict_key(c: &Coordinates) -> ConflictKey {
    (
        c.group_id.clone(),
        c.artifact_id.clone(),
        c.extension.clone(),
        c.classifier.clone(),
    )
}

/// How a conflict between two versions of a module is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflicts {
    /// Maven's rule: the declaration nearest to the project wins.
    Nearest,
    /// Gradle's rule: the newest version that anything asks for wins.
    Newest,
}

/// A module of the project that is known without a POM: a Gradle project.
#[derive(Debug, Clone)]
pub struct Local {
    pub id: usize,
    /// What it gives those that depend on it, with the scopes they get.
    pub dependencies: Vec<Declared>,
}

/// What to resolve for a module that has no effective POM.
pub struct Request<'a> {
    pub dependencies: &'a [Declared],
    /// Versions that win over what dependencies ask for.
    pub managed: &'a IndexMap<Key, Declared>,
    /// Lowest versions of modules, should they be used: Gradle's constraints.
    pub constraints: &'a HashMap<(String, String), String>,
    /// The project's modules by group and artifact.
    pub locals: &'a HashMap<(String, String), Local>,
    pub conflicts: Conflicts,
}

/// Newest wins is found by walking again with the versions the last walk asked
/// for, until nothing asks for more. Versions only go up, so this ends.
const MOST_PASSES: usize = 8;

/// `module_ids` maps the POM paths of the project's modules to their ids.
pub fn resolve(root: &Effective, store: &ModelStore, module_ids: &HashMap<PathBuf, usize>) -> Resolution {
    let walk = Walk {
        store,
        managed: &root.managed,
        module_ids,
        locals: &HashMap::new(),
        selected: None,
    };
    walk.run(&root.dependencies).0
}

pub fn resolve_request(store: &ModelStore, request: &Request) -> Resolution {
    let no_modules = HashMap::new();
    let mut selected = request.constraints.clone();
    for _ in 0..MOST_PASSES {
        let walk = Walk {
            store,
            managed: request.managed,
            module_ids: &no_modules,
            locals: request.locals,
            selected: (request.conflicts == Conflicts::Newest).then_some(&selected),
        };
        let (resolution, asked) = walk.run(request.dependencies);
        let mut changed = false;
        for (module, version) in asked {
            let newer = selected
                .get(&module)
                .is_none_or(|known| version::compare(&version, known).is_gt());
            if newer {
                selected.insert(module, version);
                changed = true;
            }
        }
        if !changed || request.conflicts == Conflicts::Nearest {
            return resolution;
        }
    }
    let walk = Walk {
        store,
        managed: request.managed,
        module_ids: &no_modules,
        locals: request.locals,
        selected: Some(&selected),
    };
    walk.run(request.dependencies).0
}

struct Walk<'a> {
    store: &'a ModelStore,
    managed: &'a IndexMap<Key, Declared>,
    /// Maven modules by the paths of their POMs.
    module_ids: &'a HashMap<PathBuf, usize>,
    locals: &'a HashMap<(String, String), Local>,
    /// With newest wins: the version chosen for each module so far.
    selected: Option<&'a HashMap<(String, String), String>>,
}

impl Walk<'_> {
    /// The version to use, and with newest wins what was asked for.
    fn version(&self, declared: &Declared, asked: &mut HashMap<(String, String), String>) -> String {
        let mut wanted = declared.version.clone().unwrap_or_default();
        if version::is_dynamic(&wanted) {
            let newest = self
                .store
                .repository
                .newest_in(&declared.group_id, &declared.artifact_id, &wanted);
            wanted = newest.unwrap_or(wanted);
        }
        let Some(selected) = self.selected else {
            return wanted;
        };
        // A version that is managed is forced.
        if wanted.is_empty() || version::is_dynamic(&wanted) || self.managed.contains_key(&declared.key()) {
            return wanted;
        }
        let module = (declared.group_id.clone(), declared.artifact_id.clone());
        let known = asked
            .get(&module)
            .is_some_and(|v| version::compare(v, &wanted).is_ge());
        if !known {
            asked.insert(module.clone(), wanted.clone());
        }
        match selected.get(&module) {
            Some(chosen) if version::compare(chosen, &wanted).is_gt() => chosen.clone(),
            _ => wanted,
        }
    }

    fn run(&self, dependencies: &[Declared]) -> (Resolution, HashMap<(String, String), String>) {
        let mut result = Resolution::default();
        let mut asked = HashMap::new();
        let mut chosen: HashMap<ConflictKey, usize> = HashMap::new();
        // Every path that leads to a chosen dependency, for the scopes.
        let mut edges: Vec<(Option<usize>, usize, Scope)> = Vec::new();
        let mut queue: VecDeque<Pending> = dependencies
            .iter()
            .map(|d| Pending {
                declared: d.clone(),
                parent: None,
                exclusions: vec![d.exclusions.clone()],
            })
            .collect();

        // Breadth first, so the first declaration that is met is the nearest one.
        while let Some(Pending {
            mut declared,
            parent,
            mut exclusions,
        }) = queue.pop_front()
        {
            let scope = declared.scope.unwrap_or(Scope::Compile);
            let mut aliases = Vec::new();
            let mut model = None;
            let mut local = None;
            let mut coordinates;
            loop {
                let wanted = self.version(&declared, &mut asked);
                coordinates = declared.coordinates(&wanted);
                aliases.push(conflict_key(&coordinates));
                if chosen.contains_key(&aliases[aliases.len() - 1])
                    || scope == Scope::System
                    || declared.system_path.is_some()
                {
                    break;
                }
                local = self
                    .locals
                    .get(&(declared.group_id.clone(), declared.artifact_id.clone()));
                if local.is_some() {
                    break;
                }
                model = self
                    .store
                    .find(&declared.group_id, &declared.artifact_id, &wanted)
                    .and_then(|path| self.store.effective(&path).ok());
                // An artifact can announce that it has moved to other coordinates.
                let Some(moved) = model
                    .as_ref()
                    .and_then(|m| m.lineage.layers[0].relocation.as_ref())
                else {
                    break;
                };
                let lineage = &model.as_ref().expect("a relocation comes from a model").lineage;
                let part = |new: &Option<String>, old: &str| {
                    new.as_ref().map_or(old.to_owned(), |t| lineage.expand(t))
                };
                let next = Declared {
                    group_id: part(&moved.group_id, &declared.group_id),
                    artifact_id: part(&moved.artifact_id, &declared.artifact_id),
                    version: Some(part(&moved.version, &wanted)),
                    ..declared.clone()
                };
                if aliases.len() > 5 || next.coordinates(&wanted) == coordinates {
                    break;
                }
                // The new coordinates are managed even for a direct dependency.
                declared = manage(next, self.managed, &mut exclusions);
            }

            let known = aliases.iter().find_map(|key| chosen.get(key).copied());
            let index = known.unwrap_or(result.dependencies.len());
            for key in aliases {
                chosen.entry(key).or_insert(index);
            }
            edges.push((parent, index, scope));
            if known.is_some() {
                continue;
            }

            let tests = coordinates.classifier.as_deref() == Some("tests");
            let module = model.as_ref().and_then(|m| self.module_ids.get(m.lineage.path()));
            let artifact = match (module.or(local.map(|l| &l.id)), &declared.system_path) {
                (Some(&id), _) => Artifact::Module { id, tests },
                (None, Some(path)) => {
                    let path = PathBuf::from(path);
                    if path.is_file() {
                        Artifact::File(path)
                    } else {
                        Artifact::Missing
                    }
                }
                _ => self
                    .store
                    .repository
                    .existing(&coordinates)
                    .map_or(Artifact::Missing, Artifact::File),
            };
            result.dependencies.push(Dependency {
                coordinates,
                scope,
                parent,
                children: Vec::new(),
                artifact,
            });
            match parent {
                Some(p) => result.dependencies[p].children.push(index),
                None => result.direct.push(index),
            }

            // What a module of the project gives is what it declares for others,
            // and that includes what only their compiler gets.
            let (next, from_project): (&[Declared], bool) = match local {
                Some(local) => (&local.dependencies, true),
                None => (model.as_ref().map_or(&[], |m| &m.dependencies), false),
            };
            for d in next {
                let excluded = exclusions
                    .iter()
                    .flat_map(|e| e.iter())
                    .any(|(g, a)| (g == "*" || *g == d.group_id) && (a == "*" || *a == d.artifact_id));
                let inherited = match d.scope {
                    Some(Scope::Test | Scope::System) => false,
                    Some(Scope::Provided) => from_project,
                    _ => true,
                };
                if d.optional || excluded || !inherited {
                    continue;
                }
                let mut exclusions = exclusions.clone();
                exclusions.push(d.exclusions.clone());
                let declared = manage(d.clone(), self.managed, &mut exclusions);
                queue.push_back(Pending {
                    declared,
                    parent: Some(index),
                    exclusions,
                });
            }
        }
        widen_scopes(&mut result, &edges);
        (result, asked)
    }
}

/// Dependency management of the project overrides what its dependencies ask for.
fn manage(
    mut declared: Declared,
    managed: &IndexMap<Key, Declared>,
    exclusions: &mut Vec<Exclusions>,
) -> Declared {
    if let Some(m) = managed.get(&declared.key()) {
        declared.version = m.version.clone().or(declared.version);
        declared.scope = m.scope.or(declared.scope);
        exclusions.push(m.exclusions.clone());
    }
    declared
}

/// A dependency that is reachable on several paths gets the widest scope any of
/// them gives it. A direct dependency keeps the scope it was declared with.
fn widen_scopes(result: &mut Resolution, edges: &[(Option<usize>, usize, Scope)]) {
    let mut scopes: Vec<Option<Scope>> = vec![None; result.dependencies.len()];
    for &i in &result.direct {
        scopes[i] = Some(result.dependencies[i].scope);
    }
    loop {
        let mut changed = false;
        for &(parent, child, declared) in edges {
            let Some(Some(parent)) = parent.map(|p| scopes[p]) else {
                continue;
            };
            if result.dependencies[child].parent.is_none() {
                continue;
            }
            let derived = match (parent, declared) {
                (_, Scope::System | Scope::Test) | (Scope::Compile, _) => declared,
                (Scope::Test | Scope::Runtime, _) => parent,
                _ => Scope::Provided,
            };
            // The variants are ordered from wide to narrow.
            let widest = scopes[child].map_or(derived, |s| s.min(derived));
            if scopes[child] != Some(widest) {
                scopes[child] = Some(widest);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (d, scope) in result.dependencies.iter_mut().zip(scopes) {
        d.scope = scope.unwrap_or(d.scope);
    }
}
