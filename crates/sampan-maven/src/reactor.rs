//! The modules of a project and everything the IDE needs to build them.

use crate::model::{Coordinates, Declared, Lineage, ModelStore, normalize};
use crate::pom::{RawBuild, RawResource};
use crate::resolve::{Artifact, ClasspathKind, Dependency, Resolution, resolve};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use ts_rs::TS;

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Reactor {
    /// In build order: a module comes after the modules it depends on.
    pub modules: Vec<Module>,
    pub problems: Vec<ImportProblem>,
    /// The profiles that the POMs of the project declare, in their order.
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Profile {
    pub id: String,
    /// Whether it is on, for any reason, in one of the POMs.
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Module {
    pub id: usize,
    /// The aggregator that lists this module.
    pub aggregator: Option<usize>,
    pub coordinates: Coordinates,
    pub name: String,
    pub packaging: String,
    #[ts(type = "string")]
    pub dir: PathBuf,
    #[ts(type = "string")]
    pub pom: PathBuf,
    #[ts(type = "string[]")]
    pub sources: Vec<PathBuf>,
    #[ts(type = "string[]")]
    pub test_sources: Vec<PathBuf>,
    pub resources: Vec<Resource>,
    pub test_resources: Vec<Resource>,
    pub java: JavaLevel,
    /// The level of the tests, which is usually the same.
    pub test_java: JavaLevel,
    pub resolution: Resolution,
    #[serde(skip)]
    pub compiler: Compiler,
    #[serde(skip)]
    pub testing: Testing,
    /// Resolved `${…}` and `@…@` values for filtered resources.
    #[serde(skip)]
    pub properties: HashMap<String, String>,
    /// The Gradle project this module is, if it comes from a Gradle build.
    #[serde(skip)]
    #[ts(skip)]
    pub gradle: Option<GradleProject>,
}

/// Where a module of a Gradle build is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradleProject {
    /// The folder of the build, which holds `gradlew`.
    pub root: PathBuf,
    /// `:` for the root project, `:a:b` below it.
    pub path: String,
    /// The usual tasks that the project's plugins give it.
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JavaLevel {
    pub source: Option<u32>,
    pub target: Option<u32>,
    pub release: Option<u32>,
}

impl JavaLevel {
    /// The Java release this module is written for.
    pub fn version(self) -> Option<u32> {
        self.release.or(self.target).or(self.source)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Compiler {
    pub encoding: String,
    pub parameters: bool,
    pub args: Vec<String>,
    /// Jars from `annotationProcessorPaths`. Empty means that processors are
    /// looked up on the class path.
    pub processor_path: Vec<PathBuf>,
}

/// How tests are run, according to the configuration of surefire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Testing {
    /// Arguments for the JVM, without those that only Maven could fill in.
    pub arg_line: String,
    pub system_properties: Vec<(String, String)>,
    pub environment: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Resource {
    #[ts(type = "string")]
    pub dir: PathBuf,
    pub target_path: Option<String>,
    pub filtering: bool,
    pub includes: Vec<String>,
    pub excludes: Vec<String>,
    /// `@name@` only, as Spring Boot's parent configures it.
    pub at_delimiters_only: bool,
}

/// Something in a build file that could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportProblem {
    /// The build file.
    #[ts(type = "string")]
    pub pom: PathBuf,
    pub kind: ProblemKind,
    /// What it is about: coordinates, a name or a number.
    pub subject: String,
    /// The problem in English.
    pub message: String,
}

/// What kind of problem, so that it can be told in the language of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ProblemKind {
    /// Only the message says what it is, for one the error of a parser.
    Other,
    /// The subject is not in the local repository.
    Missing,
    /// The subject is a module that is listed but does not exist.
    NoModule,
    /// The subject is declared without a version.
    NoVersion,
    /// The subject is how many dependencies a script computes.
    Unreadable,
    /// The version of the Spring Boot plugin is not known.
    NoBootVersion,
    /// An Android project, which is not built.
    Android,
}

impl ImportProblem {
    pub fn new(pom: impl Into<PathBuf>, kind: ProblemKind, subject: impl Into<String>) -> ImportProblem {
        let subject = subject.into();
        let message = match kind {
            ProblemKind::Other => subject.clone(),
            ProblemKind::Missing => format!("{subject} is not in the local repository"),
            ProblemKind::NoModule => format!("module `{subject}` does not exist"),
            ProblemKind::NoVersion => format!("{subject} has no version"),
            ProblemKind::Unreadable => {
                format!(
                    "{subject} dependencies are computed by the script and could not be read without running it"
                )
            }
            ProblemKind::NoBootVersion => "the version of the Spring Boot plugin is not known".into(),
            ProblemKind::Android => "Android projects are not built".into(),
        };
        ImportProblem {
            pom: pom.into(),
            kind,
            subject,
            message,
        }
    }

    /// A problem that only its message describes.
    pub fn other(pom: impl Into<PathBuf>, message: impl Into<String>) -> ImportProblem {
        ImportProblem::new(pom, ProblemKind::Other, message)
    }
}

impl Reactor {
    /// Loads the projects whose top-level POMs are `roots`.
    pub fn load(roots: &[PathBuf], store: &mut ModelStore) -> Reactor {
        let mut problems = Vec::new();
        let found = collect(roots, store, &mut problems);

        let names = found
            .iter()
            .filter_map(|(pom, _)| {
                let l = store.lineage(pom).ok()?;
                Some(((l.group_id.clone(), l.artifact_id.clone()), pom.clone()))
            })
            .collect();
        store.set_reactor(names);

        let mut profiles: Vec<Profile> = Vec::new();
        for raw in found.iter().filter_map(|(pom, _)| store.raw(pom).ok()) {
            for p in &raw.profiles {
                let active = raw.active_profiles.contains(&p.id);
                match profiles.iter_mut().find(|known| known.id == p.id) {
                    Some(known) => known.active |= active,
                    None => profiles.push(Profile {
                        id: p.id.clone(),
                        active,
                    }),
                }
            }
        }

        let order = build_order(&found, store);
        let ids: HashMap<PathBuf, usize> = order
            .iter()
            .enumerate()
            .map(|(id, &i)| (found[i].0.clone(), id))
            .collect();
        let loaded: Vec<(Option<Module>, Vec<ImportProblem>)> = order
            .par_iter()
            .map(|&i| {
                let (pom, aggregator) = &found[i];
                let aggregator = aggregator.as_ref().and_then(|a| ids.get(a)).copied();
                load_module(ids[pom], pom, aggregator, store, &ids)
            })
            .collect();

        let mut modules = Vec::new();
        for (module, found) in loaded {
            modules.extend(module);
            problems.extend(found);
        }
        Reactor {
            modules,
            problems,
            profiles,
        }
    }

    /// The module a file belongs to: the one with the deepest directory.
    pub fn module_of(&self, path: &Path) -> Option<&Module> {
        self.modules
            .iter()
            .filter(|m| path.starts_with(&m.dir))
            .max_by_key(|m| m.dir.components().count())
    }

    /// Everything on a module's class path. Sibling modules are listed with the
    /// jars; the caller decides where their classes are.
    pub fn classpath(&self, module: usize, kind: ClasspathKind) -> Vec<&Dependency> {
        self.modules[module].resolution.classpath(kind)
    }

    /// The artifacts that have to be downloaded before the project can build.
    /// What has to be downloaded: dependencies, and also parents and BOMs.
    pub fn missing(&self) -> BTreeSet<String> {
        let problems = self
            .problems
            .iter()
            .filter(|p| p.kind == ProblemKind::Missing)
            .map(|p| p.subject.clone());
        self.modules
            .iter()
            .flat_map(|m| m.resolution.missing())
            .map(|d| d.coordinates.to_string())
            .chain(problems)
            .collect()
    }
}

type Found = Vec<(PathBuf, Option<PathBuf>)>;

fn collect(roots: &[PathBuf], store: &ModelStore, problems: &mut Vec<ImportProblem>) -> Found {
    let mut found: Found = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<(PathBuf, Option<PathBuf>)> =
        roots.iter().rev().map(|r| (normalize(r), None)).collect();
    while let Some((pom, aggregator)) = stack.pop() {
        if !seen.insert(pom.clone()) {
            continue;
        }
        let raw = match store.raw(&pom) {
            Ok(raw) => raw,
            Err(e) => {
                problems.push(ImportProblem::other(aggregator.unwrap_or(pom), e.to_string()));
                continue;
            }
        };
        let dir = pom.parent().unwrap_or(Path::new("")).to_path_buf();
        for module in raw.base.modules.iter().rev() {
            let mut path = normalize(&dir.join(module.replace('\\', "/")));
            if !path.is_file() {
                path = path.join("pom.xml");
            }
            if path.is_file() {
                stack.push((path, Some(pom.clone())));
            } else {
                problems.push(ImportProblem::new(&pom, ProblemKind::NoModule, module));
            }
        }
        found.push((pom, aggregator));
    }
    found
}

/// Sorts modules so that dependencies come first and keeps the declared order
/// otherwise. Cycles, which Maven rejects, are broken silently here.
fn build_order(found: &Found, store: &ModelStore) -> Vec<usize> {
    let by_path: HashMap<&Path, usize> = found
        .iter()
        .enumerate()
        .map(|(i, (p, _))| (p.as_path(), i))
        .collect();
    let needs: Vec<Vec<usize>> = found
        .iter()
        .map(|(pom, _)| {
            let Ok(model) = store.effective(pom) else {
                return Vec::new();
            };
            let parents = model.lineage.layers.iter().skip(1).map(|l| l.path.clone());
            let siblings = model
                .dependencies
                .iter()
                .filter_map(|d| store.module(&d.group_id, &d.artifact_id).cloned());
            parents
                .chain(siblings)
                .filter_map(|p| by_path.get(p.as_path()).copied())
                .collect()
        })
        .collect();

    fn visit(i: usize, needs: &[Vec<usize>], done: &mut [bool], order: &mut Vec<usize>) {
        if std::mem::replace(&mut done[i], true) {
            return;
        }
        for &n in &needs[i] {
            visit(n, needs, done, order);
        }
        order.push(i);
    }
    let (mut done, mut order) = (vec![false; found.len()], Vec::new());
    for i in 0..found.len() {
        visit(i, &needs, &mut done, &mut order);
    }
    order
}

fn load_module(
    id: usize,
    pom: &Path,
    aggregator: Option<usize>,
    store: &ModelStore,
    ids: &HashMap<PathBuf, usize>,
) -> (Option<Module>, Vec<ImportProblem>) {
    let model = match store.effective(pom) {
        Ok(model) => model,
        Err(e) => {
            return (None, vec![ImportProblem::other(pom, e.to_string())]);
        }
    };
    let l = &model.lineage;
    let problems = model
        .missing
        .iter()
        .map(|c| ImportProblem::new(pom, ProblemKind::Missing, c.to_string()))
        .collect();

    let dir = l.dir().to_path_buf();
    let path = |text: &str| normalize(&dir.join(l.expand(text).replace('\\', "/")));
    let layers = || l.layers.iter().map(|p| &p.base.build);
    let source = layers()
        .find_map(|b| b.source_directory.as_deref())
        .unwrap_or("src/main/java");
    let test_source = layers()
        .find_map(|b| b.test_source_directory.as_deref())
        .unwrap_or("src/test/java");
    let packaging = l.layers[0]
        .packaging
        .as_ref()
        .map_or("jar".to_owned(), |p| l.expand(p));

    let resolution = resolve(&model, store, ids);
    let module = Module {
        id,
        aggregator,
        name: l.layers[0]
            .name
            .as_ref()
            .map_or_else(|| l.artifact_id.clone(), |n| l.expand(n)),
        coordinates: Coordinates {
            group_id: l.group_id.clone(),
            artifact_id: l.artifact_id.clone(),
            version: l.version.clone(),
            extension: if packaging == "pom" {
                "pom".into()
            } else {
                "jar".into()
            },
            classifier: None,
        },
        packaging,
        sources: std::iter::once(path(source))
            .chain(added_sources(l, "add-source"))
            .collect(),
        test_sources: std::iter::once(path(test_source))
            .chain(added_sources(l, "add-test-source"))
            .collect(),
        resources: resources(l, &path, |b| b.resources.as_deref(), "src/main/resources"),
        test_resources: resources(l, &path, |b| b.test_resources.as_deref(), "src/test/resources"),
        java: java_level(l, ["source", "target", "release"]),
        test_java: java_level(l, ["testSource", "testTarget", "testRelease"]),
        compiler: compiler(l, store),
        testing: testing(l, store, &resolution),
        properties: filter_properties(l),
        resolution,
        pom: pom.to_path_buf(),
        dir,
        gradle: None,
    };
    (Some(module), problems)
}

/// Source directories registered with the build helper plugin.
fn added_sources(l: &Lineage, goal: &str) -> Vec<PathBuf> {
    l.layers
        .iter()
        .flat_map(|p| &p.base.build.plugins)
        .filter(|p| p.artifact_id == "build-helper-maven-plugin")
        .flat_map(|p| &p.executions)
        .filter(|(goals, _)| goals.iter().any(|g| g == goal))
        .filter_map(|(_, config)| config.as_ref()?.get("sources"))
        .flat_map(|s| &s.children)
        .map(|s| normalize(&l.dir().join(l.expand(&s.text))))
        .collect()
}

fn resources(
    l: &Lineage,
    path: &dyn Fn(&str) -> PathBuf,
    of: impl Fn(&RawBuild) -> Option<&[RawResource]>,
    usual: &str,
) -> Vec<Resource> {
    let default = [RawResource {
        directory: usual.into(),
        ..Default::default()
    }];
    // A module that declares resources replaces the inherited ones.
    let declared = l
        .layers
        .iter()
        .find_map(|p| of(&p.base.build))
        .unwrap_or(&default);
    let at_only = l
        .plugin_value("maven-resources-plugin", "useDefaultDelimiters")
        .as_deref()
        == Some("false");
    declared
        .iter()
        .map(|r| Resource {
            dir: path(&r.directory),
            target_path: r.target_path.as_ref().map(|t| l.expand(t)),
            filtering: r.filtering.as_ref().is_some_and(|f| l.expand(f) == "true"),
            includes: r.includes.iter().map(|p| l.expand(p)).collect(),
            excludes: r.excludes.iter().map(|p| l.expand(p)).collect(),
            at_delimiters_only: at_only,
        })
        .collect()
}

fn java_level(l: &Lineage, [source, target, release]: [&str; 3]) -> JavaLevel {
    let level = |name: &str| {
        let value = l
            .plugin_value("maven-compiler-plugin", name)
            .filter(|v| !v.contains("${"))
            .or_else(|| l.property(&format!("maven.compiler.{name}")))?;
        value.trim().trim_start_matches("1.").parse().ok()
    };
    JavaLevel {
        source: level(source),
        target: level(target),
        release: level(release),
    }
}

fn testing(l: &Lineage, store: &ModelStore, resolution: &Resolution) -> Testing {
    const PLUGIN: &str = "maven-surefire-plugin";
    let configs = l.plugin_configs(PLUGIN);
    let first = |name: &str| configs.iter().find_map(|c| c.get(name));
    // `${group:artifact:jar}` is how the path of an agent is written since the
    // dependency plugin can set such properties.
    let file_of = |name: &str| {
        let parts: Vec<&str> = name.split(':').collect();
        let [group, artifact, "jar", rest @ ..] = &parts[..] else {
            return None;
        };
        let wanted = resolution.dependencies.iter().find(|d| {
            let c = &d.coordinates;
            c.group_id == *group
                && c.artifact_id == *artifact
                && c.classifier.as_deref() == rest.first().copied()
        });
        match &wanted?.artifact {
            Artifact::File(path) => Some(path.display().to_string()),
            _ => None,
        }
    };
    let late = |name: &str| match name {
        "settings.localRepository" => Some(store.repository.root.display().to_string()),
        _ => file_of(name).or_else(|| l.property(name)),
    };
    let given = first("argLine").map(|c| c.text.clone());
    let arg_line = given.or_else(|| l.property("argLine")).unwrap_or_default();
    let listed = |name: &str| -> Vec<(String, String)> {
        let entries = first(name).into_iter().flat_map(|c| &c.children);
        entries
            .map(|c| (c.name.clone(), l.expand(&c.text)))
            .filter(|(_, value)| !value.contains("${"))
            .collect()
    };
    Testing {
        arg_line: fill_in(&l.expand(&arg_line), &late),
        system_properties: listed("systemPropertyVariables"),
        environment: listed("environmentVariables"),
    }
}

/// Replaces what is left of `${name}` and `@{name}`, and drops the arguments
/// where that is not possible.
fn fill_in(line: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut rest = line;
    let mut argument = String::new();
    let mut is_known = true;
    let mut quote = None;
    loop {
        let placeholder = ["${", "@{"]
            .iter()
            .find_map(|open| rest.strip_prefix(open)?.split_once('}'));
        if let Some((name, after)) = placeholder {
            match value(name) {
                Some(value) => argument.push_str(&value),
                // Alone, it only stands for more arguments.
                None => is_known = false,
            }
            rest = after;
            continue;
        }
        let next = rest.chars().next();
        if next.is_none_or(|c| c.is_whitespace() && quote.is_none()) {
            let argument = std::mem::take(&mut argument);
            if std::mem::replace(&mut is_known, true) && !argument.is_empty() {
                out.push(argument);
            }
        }
        let Some(c) = next else { break };
        if quote.is_some() || !c.is_whitespace() {
            argument.push(c);
        }
        quote = match (c, quote) {
            ('"' | '\'', None) => Some(c),
            (c, Some(q)) if c == q => None,
            _ => quote,
        };
        rest = &rest[c.len_utf8()..];
    }
    out.join(" ")
}

fn compiler(l: &Lineage, store: &ModelStore) -> Compiler {
    const PLUGIN: &str = "maven-compiler-plugin";
    let encoding = l
        .plugin_value(PLUGIN, "encoding")
        .or_else(|| l.property("project.build.sourceEncoding"))
        .filter(|e| !e.contains("${"))
        .unwrap_or_else(|| "UTF-8".into());
    let parameters = l
        .plugin_value(PLUGIN, "parameters")
        .or_else(|| l.property("maven.compiler.parameters"))
        .is_some_and(|v| v == "true");
    let configs = l.plugin_configs(PLUGIN);
    let mut args: Vec<String> = configs
        .iter()
        .find_map(|c| c.get("compilerArgs"))
        .map(|c| c.children.iter().map(|a| l.expand(&a.text)).collect())
        .unwrap_or_default();
    args.extend(
        l.plugin_value(PLUGIN, "compilerArgument")
            .iter()
            .flat_map(|a| a.split_whitespace())
            .map(str::to_owned),
    );

    let processor_path = configs
        .iter()
        .find_map(|c| c.get("annotationProcessorPaths"))
        .map(|paths| {
            let declared: Vec<Declared> = paths
                .children
                .iter()
                .map(|p| {
                    let part = |name: &str| p.get(name).map(|c| l.expand(&c.text)).filter(|t| !t.is_empty());
                    Declared {
                        group_id: part("groupId").unwrap_or_default(),
                        artifact_id: part("artifactId").unwrap_or_default(),
                        version: part("version"),
                        kind: "jar".into(),
                        classifier: part("classifier"),
                        scope: None,
                        optional: false,
                        system_path: None,
                        exclusions: [].into(),
                    }
                })
                .collect();
            processor_jars(declared, l, store)
        })
        .unwrap_or_default();
    Compiler {
        encoding,
        parameters,
        args,
        processor_path,
    }
}

/// Processors have dependencies of their own, so they are resolved like a
/// project that depends on nothing else.
fn processor_jars(mut declared: Vec<Declared>, l: &Lineage, store: &ModelStore) -> Vec<PathBuf> {
    let Ok(model) = store.effective(l.path()) else {
        return Vec::new();
    };
    for d in &mut declared {
        // Since plugin version 3.12 the version may come from management.
        if d.version.is_none() {
            d.version = model.managed.get(&d.key()).and_then(|m| m.version.clone());
        }
    }
    let alone = crate::model::Effective {
        lineage: model.lineage.clone(),
        dependencies: declared,
        managed: Default::default(),
        missing: Vec::new(),
    };
    resolve(&alone, store, &HashMap::new())
        .classpath(ClasspathKind::Runtime)
        .into_iter()
        .filter_map(|d| match &d.artifact {
            Artifact::File(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

fn filter_properties(l: &Lineage) -> HashMap<String, String> {
    let names = [
        "groupId",
        "artifactId",
        "version",
        "name",
        "basedir",
        "build.directory",
        "build.finalName",
    ];
    let project = names
        .iter()
        .filter_map(|n| Some((format!("project.{n}"), l.property(&format!("project.{n}"))?)));
    let own = l.layers.iter().rev().flat_map(|p| p.base.properties.keys());
    own.filter_map(|name| Some((name.clone(), l.property(name)?)))
        .chain(project)
        .collect()
}

/// Finds the top-level POMs in a folder. Several independent projects may lie
/// side by side.
pub fn find_root_poms(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let pom = dir.join("pom.xml");
        if pom.is_file() {
            out.push(pom);
        }
        if depth == 0 {
            return;
        }
        let mut below: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        below.sort();
        for path in below {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let skipped = name.starts_with('.')
                || matches!(&*name, "src" | "target" | "node_modules" | "build" | "dist");
            if !skipped && path.is_dir() && !path.is_symlink() {
                walk(&path, depth - 1, out);
            }
        }
    }
    let mut poms = Vec::new();
    walk(dir, 4, &mut poms);
    poms.sort_by_key(|p| p.components().count());
    poms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_only_maven_knows_is_left_out() {
        let value = |name: &str| (name == "agent").then(|| "/a b/agent.jar".to_owned());
        assert_eq!(
            fill_in(
                r#"@{argLine} -Xmx1g "-javaagent:${agent}=x y"  -Dtmp=${unknown}/x -ea"#,
                &value
            ),
            r#"-Xmx1g "-javaagent:/a b/agent.jar=x y" -ea"#
        );
        assert_eq!(fill_in("", &value), "");
    }
}
