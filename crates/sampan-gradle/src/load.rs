//! Turns Gradle builds into the modules that the rest of Sampan works with.

use crate::build::{Build, Node};
use crate::eval::{Declaration, Notation, Wanted};
use indexmap::IndexMap;
use rayon::prelude::*;
use sampan_maven::{
    Artifact, ClasspathKind, Compiler, Conflicts, Coordinates, Declared, Exclusions, GradleProject,
    ImportProblem, JavaLevel, Key, Local, ModelStore, Module, ProblemKind, Reactor, Request, Resource, Scope,
    Testing, compare_versions, resolve_request,
};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How deep below the opened folder builds are looked for.
const MOST_DEPTH: usize = 4;

const SPRING_BOOT: &str = "org.springframework.boot";
const DEPENDENCY_MANAGEMENT: &str = "io.spring.dependency-management";

/// Plugins that make a project one with Java classes.
const JAVA_PLUGINS: [&str; 9] = [
    "java",
    "java-library",
    "application",
    "war",
    "groovy",
    "scala",
    "java-gradle-plugin",
    "java-test-fixtures",
    "org.jetbrains.kotlin.jvm",
];

/// The folder that holds Gradle's caches: `GRADLE_USER_HOME`, or `.gradle`
/// in the user's home.
pub fn user_home(home: &Path, configured: Option<&OsStr>) -> PathBuf {
    match configured {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home.join(".gradle"),
    }
}

fn is_build(dir: &Path) -> (bool, bool) {
    let has = |names: [&str; 2]| names.iter().any(|n| dir.join(n).is_file());
    (
        has(["settings.gradle", "settings.gradle.kts"]),
        has(["build.gradle", "build.gradle.kts"]),
    )
}

/// The folders of the Gradle builds in `dir`, outermost first. A folder with
/// a settings script is a build with all that is below it; a build script
/// without settings is a build of its own.
pub fn find_roots(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let (settings, build) = is_build(dir);
        if settings || build {
            out.push(dir.to_path_buf());
            // What is below a settings script belongs to its build.
            if settings {
                return;
            }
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
                || matches!(
                    &*name,
                    "src" | "target" | "node_modules" | "build" | "dist" | "out" | "buildSrc" | "gradle"
                );
            if !skipped && path.is_dir() && !path.is_symlink() {
                walk(&path, depth - 1, out);
            }
        }
    }
    let mut roots = Vec::new();
    walk(dir, MOST_DEPTH, &mut roots);
    // A build script below another build is a project of that build, unless
    // that build is only a script itself.
    let mut kept: Vec<PathBuf> = Vec::new();
    for root in roots {
        let inside = kept.iter().any(|k| root.starts_with(k) && is_build(k).0);
        if !inside {
            kept.push(root);
        }
    }
    kept
}

/// A project of one of the builds, and where it is in the list of modules.
struct Project<'b> {
    build: &'b Build,
    node: &'b Node,
    group: String,
    version: String,
}

/// Reads the builds in `roots` and resolves their dependencies from Gradle's
/// cache and the local Maven repository. Module ids start at `first_id`.
pub fn load(roots: &[PathBuf], store: &ModelStore, gradle_home: &Path, first_id: usize) -> Reactor {
    let mut builds: Vec<Build> = roots.par_iter().map(|r| Build::read(r, gradle_home)).collect();
    // Builds that are included take part like the projects of the build.
    let mut known: HashSet<PathBuf> = builds.iter().map(|b| b.root.clone()).collect();
    let included: Vec<PathBuf> = builds
        .iter()
        .flat_map(|b| b.settings.included_builds.clone())
        .filter(|dir| dir.is_dir() && known.insert(dir.clone()))
        .collect();
    let included: Vec<Build> = included.par_iter().map(|r| Build::read(r, gradle_home)).collect();
    builds.extend(included);

    let mut projects: Vec<Project> = Vec::new();
    for build in &builds {
        for (index, node) in build.projects.iter().enumerate() {
            projects.push(Project {
                build,
                node,
                group: build.group(index),
                version: build.version(index),
            });
        }
    }
    let order = build_order(&projects);
    let ids: HashMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(id, &p)| (p, first_id + id))
        .collect();
    let by_path = |build: &Build, path: &str| {
        projects
            .iter()
            .position(|p| std::ptr::eq(p.build, build) && p.node.path == path)
    };

    // What each project gives those that depend on it.
    let locals: HashMap<(String, String), Local> = projects
        .par_iter()
        .enumerate()
        .map(|(i, p)| {
            let Management {
                managed, constraints, ..
            } = management(p, &projects, store);
            let dependencies = p
                .node
                .facts
                .declarations
                .iter()
                .filter_map(|d| Some((d, published(&d.configuration)?)))
                .flat_map(|(d, scope)| declared(p, d, scope, &projects, &managed, &constraints))
                .collect();
            let local = Local {
                id: ids[&i],
                dependencies,
            };
            ((p.group.clone(), p.node.name.clone()), local)
        })
        .collect();

    let loaded: Vec<(Module, Vec<ImportProblem>)> = order
        .par_iter()
        .map(|&i| {
            let p = &projects[i];
            let aggregator = p
                .node
                .parent
                .and_then(|parent| by_path(p.build, &p.build.projects[parent].path))
                .map(|parent| ids[&parent]);
            module(p, ids[&i], aggregator, &projects, &locals, store)
        })
        .collect();

    let mut problems: Vec<ImportProblem> = builds
        .iter()
        .flat_map(|b| &b.problems)
        .map(|(file, message)| ImportProblem::other(file, message.clone()))
        .collect();
    let mut modules = Vec::new();
    for (module, found) in loaded {
        modules.push(module);
        problems.extend(found);
    }
    Reactor {
        modules,
        problems,
        profiles: Vec::new(),
    }
}

/// Projects after the projects they depend on, and otherwise in the order of
/// their builds.
fn build_order(projects: &[Project]) -> Vec<usize> {
    let by_coordinates: HashMap<(&str, &str), usize> = projects
        .iter()
        .enumerate()
        .map(|(i, p)| ((p.group.as_str(), p.node.name.as_str()), i))
        .collect();
    let needs = |i: usize| -> Vec<usize> {
        let p = &projects[i];
        p.node
            .facts
            .declarations
            .iter()
            .filter_map(|d| match &d.notation {
                Notation::Project(path) | Notation::ProjectPlatform(path) => projects
                    .iter()
                    .position(|q| std::ptr::eq(q.build, p.build) && q.node.path == *path),
                Notation::Module(w) => by_coordinates.get(&(w.group.as_str(), w.name.as_str())).copied(),
                _ => None,
            })
            .filter(|&j| j != i)
            .collect()
    };
    let mut order = Vec::new();
    let mut state = vec![0u8; projects.len()];
    for start in 0..projects.len() {
        // Depth first without recursion: 1 is being visited, 2 is done.
        let mut stack = vec![(start, false)];
        while let Some((i, expanded)) = stack.pop() {
            if expanded {
                state[i] = 2;
                order.push(i);
                continue;
            }
            if state[i] != 0 {
                continue;
            }
            state[i] = 1;
            stack.push((i, true));
            for j in needs(i).into_iter().rev() {
                if state[j] == 0 {
                    stack.push((j, false));
                }
            }
        }
    }
    order
}

/// The scope that a configuration gives to the project's own class paths.
fn scope(configuration: &str, extends: &[(String, String)]) -> Option<Scope> {
    let known = match configuration {
        "api" | "implementation" | "compile" => Some(Scope::Compile),
        "compileOnly" | "compileOnlyApi" | "providedCompile" => Some(Scope::Provided),
        "runtimeOnly" | "runtime" | "providedRuntime" | "developmentOnly" | "testAndDevelopmentOnly" => {
            Some(Scope::Runtime)
        }
        "testImplementation"
        | "testCompile"
        | "testRuntimeOnly"
        | "testRuntime"
        | "testCompileOnly"
        | "testFixturesApi"
        | "testFixturesImplementation"
        | "testFixturesCompileOnly"
        | "testFixturesRuntimeOnly" => Some(Scope::Test),
        other
            if ["TestImplementation", "TestRuntimeOnly", "TestCompileOnly"]
                .iter()
                .any(|s| other.ends_with(s)) =>
        {
            Some(Scope::Test)
        }
        _ => None,
    };
    known.or_else(|| {
        // A configuration of the build's own that a known one takes in.
        extends
            .iter()
            .filter(|(into, from)| from == configuration && into != configuration)
            .find_map(|(into, _)| match into.as_str() {
                "api" | "implementation" | "compile" => Some(Scope::Compile),
                "compileOnly" => Some(Scope::Provided),
                "runtimeOnly" => Some(Scope::Runtime),
                into if into.starts_with("test") => Some(Scope::Test),
                _ => None,
            })
    })
}

/// The scope that a configuration gives to the projects that depend on this one.
fn published(configuration: &str) -> Option<Scope> {
    match configuration {
        "api" | "compile" => Some(Scope::Compile),
        "implementation" | "runtimeOnly" | "runtime" => Some(Scope::Runtime),
        "compileOnlyApi" => Some(Scope::Provided),
        _ => None,
    }
}

fn is_processor(configuration: &str) -> bool {
    matches!(configuration, "annotationProcessor" | "testAnnotationProcessor")
}

fn key(group: &str, name: &str, kind: &str, classifier: Option<&str>) -> Key {
    (
        group.to_owned(),
        name.to_owned(),
        kind.to_owned(),
        classifier.map(str::to_owned),
    )
}

type Problems = Vec<(ProblemKind, String)>;

/// What a project says about the versions of modules.
#[derive(Default)]
struct Management {
    /// Versions that are forced.
    managed: IndexMap<Key, Declared>,
    /// Versions that are only asked for if the module is used.
    constraints: HashMap<(String, String), String>,
    /// What could not be found.
    problems: Problems,
}

fn management(p: &Project, projects: &[Project], store: &ModelStore) -> Management {
    let facts = &p.node.facts;
    let mut managed: IndexMap<Key, Declared> = IndexMap::new();
    let mut constraints: HashMap<(String, String), String> = HashMap::new();
    let mut problems = Vec::new();
    let bom = |wanted: &Wanted, problems: &mut Problems| -> Vec<Declared> {
        let Some(version) = &wanted.version else {
            problems.push((
                ProblemKind::NoVersion,
                format!("{}:{}", wanted.group, wanted.name),
            ));
            return Vec::new();
        };
        let found = store
            .find(&wanted.group, &wanted.name, version)
            .and_then(|path| store.effective(&path).ok());
        match found {
            Some(effective) => {
                problems.extend(
                    effective
                        .missing
                        .iter()
                        .map(|c| (ProblemKind::Missing, c.to_string())),
                );
                effective.managed.values().cloned().collect()
            }
            None => {
                let coordinates = format!("{}:{}:{version}", wanted.group, wanted.name);
                problems.push((ProblemKind::Missing, coordinates));
                Vec::new()
            }
        }
    };
    let constrain =
        |constraints: &mut HashMap<(String, String), String>, group: &str, name: &str, version: &str| {
            let slot = constraints
                .entry((group.to_owned(), name.to_owned()))
                .or_default();
            if slot.is_empty() || compare_versions(version, slot).is_gt() {
                *slot = version.to_owned();
            }
        };

    // The dependency management plugin works like Maven: later BOMs win, and
    // Spring Boot's plugin imports its own BOM first.
    if facts.has(DEPENDENCY_MANAGEMENT) {
        if facts.has(SPRING_BOOT) {
            match p.build.plugin_versions.get(SPRING_BOOT) {
                Some(version) => {
                    let boot = Wanted::parse(&format!(
                        "org.springframework.boot:spring-boot-dependencies:{version}"
                    ));
                    for d in boot.iter().flat_map(|b| bom(b, &mut problems)) {
                        managed.insert(d.key(), d);
                    }
                }
                None => problems.push((ProblemKind::NoBootVersion, String::new())),
            }
        }
        for wanted in &facts.boms {
            for d in bom(wanted, &mut problems) {
                managed.insert(d.key(), d);
            }
        }
    }
    for wanted in &facts.managed {
        let d = plain(wanted, None);
        managed.insert(d.key(), d);
    }
    // The plugin lets versions that the build script writes win.
    if facts.has(DEPENDENCY_MANAGEMENT) {
        for d in &facts.declarations {
            if let Notation::Module(w) = &d.notation
                && w.version.is_some()
            {
                let d = plain(w, None);
                managed.insert(d.key(), d);
            }
        }
    }
    for d in &facts.declarations {
        match &d.notation {
            Notation::Platform(wanted, true) => {
                for d in bom(wanted, &mut problems) {
                    managed.insert(d.key(), d);
                }
            }
            Notation::Platform(wanted, false) => {
                for d in bom(wanted, &mut problems) {
                    if let Some(version) = &d.version {
                        constrain(&mut constraints, &d.group_id, &d.artifact_id, version);
                    }
                }
            }
            Notation::ProjectPlatform(path) => {
                let platform = projects
                    .iter()
                    .find(|q| std::ptr::eq(q.build, p.build) && q.node.path == *path);
                if let Some(q) = platform {
                    let mut wanted: Vec<Wanted> = q.node.facts.constraints.clone();
                    for d in &q.node.facts.declarations {
                        match &d.notation {
                            Notation::Platform(w, _) => {
                                for d in bom(w, &mut problems) {
                                    if let Some(version) = &d.version {
                                        constrain(&mut constraints, &d.group_id, &d.artifact_id, version);
                                    }
                                }
                            }
                            Notation::Module(w) => wanted.push(w.clone()),
                            _ => {}
                        }
                    }
                    for w in wanted {
                        if let Some(version) = &w.version {
                            constrain(&mut constraints, &w.group, &w.name, version);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for w in &facts.constraints {
        if let Some(version) = &w.version {
            constrain(&mut constraints, &w.group, &w.name, version);
        }
    }
    problems.sort();
    problems.dedup();
    Management {
        managed,
        constraints,
        problems,
    }
}

/// A module as Maven declares it.
fn plain(wanted: &Wanted, scope: Option<Scope>) -> Declared {
    Declared {
        group_id: wanted.group.clone(),
        artifact_id: wanted.name.clone(),
        version: wanted.version.clone(),
        kind: wanted.extension.clone().unwrap_or_else(|| "jar".into()),
        classifier: wanted.classifier.clone(),
        scope,
        optional: false,
        system_path: None,
        exclusions: Arc::from(Vec::new()),
    }
}

/// The dependencies that one declaration stands for.
fn declared(
    p: &Project,
    d: &Declaration,
    scope: Scope,
    projects: &[Project],
    managed: &IndexMap<Key, Declared>,
    constraints: &HashMap<(String, String), String>,
) -> Vec<Declared> {
    let mut exclusions: Vec<(String, String)> = d.exclusions.clone();
    exclusions.extend(p.node.facts.exclusions.iter().cloned());
    if !d.transitive {
        exclusions.push(("*".into(), "*".into()));
    }
    let exclusions: Exclusions = Arc::from(exclusions);
    let excluded = |group: &str, name: &str| {
        p.node
            .facts
            .exclusions
            .iter()
            .any(|(g, m)| (g == "*" || g == group) && (m == "*" || m == name))
    };
    match &d.notation {
        Notation::Module(w) => {
            if excluded(&w.group, &w.name) {
                return Vec::new();
            }
            let mut out = plain(w, Some(scope));
            let kind = out.kind.clone();
            out.version = managed
                .get(&key(&w.group, &w.name, &kind, w.classifier.as_deref()))
                .and_then(|m| m.version.clone())
                .or_else(|| w.version.clone())
                .or_else(|| constraints.get(&(w.group.clone(), w.name.clone())).cloned());
            out.exclusions = exclusions;
            vec![out]
        }
        Notation::Project(path) => {
            let Some(q) = projects
                .iter()
                .find(|q| std::ptr::eq(q.build, p.build) && q.node.path == *path)
            else {
                return Vec::new();
            };
            vec![Declared {
                group_id: q.group.clone(),
                artifact_id: q.node.name.clone(),
                version: Some(q.version.clone()),
                kind: "jar".into(),
                classifier: None,
                scope: Some(scope),
                optional: false,
                system_path: None,
                exclusions,
            }]
        }
        Notation::Files(files) => files
            .iter()
            .map(|file| Declared {
                group_id: String::new(),
                artifact_id: file
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                version: Some(String::new()),
                kind: "jar".into(),
                classifier: None,
                scope: Some(scope),
                optional: false,
                system_path: Some(file.to_string_lossy().into_owned()),
                exclusions: Arc::from(Vec::new()),
            })
            .collect(),
        Notation::Platform(..) | Notation::ProjectPlatform(_) => Vec::new(),
    }
}

/// The tasks that are worth a row in the Gradle panel.
fn tasks(facts: &crate::eval::Facts, is_java: bool) -> Vec<String> {
    let mut out = vec!["clean", "build", "assemble", "check"];
    if is_java {
        out.extend(["classes", "testClasses", "test", "jar", "javadoc"]);
    }
    if facts.has("application") {
        out.push("run");
    }
    if facts.has(SPRING_BOOT) {
        out.extend(["bootRun", "bootJar"]);
    }
    if facts.has("war") {
        out.push("war");
    }
    out.push("dependencies");
    out.into_iter().map(str::to_owned).collect()
}

fn level(text: &Option<String>) -> Option<u32> {
    let text = text.as_deref()?.trim();
    let text = text
        .strip_prefix("1.")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(text);
    text.split(['.', '_']).next()?.parse().ok()
}

fn module(
    p: &Project,
    id: usize,
    aggregator: Option<usize>,
    projects: &[Project],
    locals: &HashMap<(String, String), Local>,
    store: &ModelStore,
) -> (Module, Vec<ImportProblem>) {
    let node = p.node;
    let facts = &node.facts;
    let file = node
        .build_file
        .clone()
        .or_else(|| {
            (node.parent.is_none())
                .then(|| p.build.settings_file.clone())
                .flatten()
        })
        .unwrap_or_else(|| node.dir.clone());
    let mut problems: Vec<ImportProblem> = Vec::new();
    let mut report =
        |kind: ProblemKind, subject: String| problems.push(ImportProblem::new(&file, kind, subject));

    // Only projects with Java classes have dependencies that Sampan uses.
    let is_java = JAVA_PLUGINS.iter().any(|plugin| facts.has(plugin));
    if facts
        .plugins
        .iter()
        .any(|plugin| plugin.starts_with("com.android."))
    {
        report(ProblemKind::Android, String::new());
    }
    let Management {
        managed,
        constraints,
        problems: missing,
    } = if is_java {
        management(p, projects, store)
    } else {
        Management::default()
    };
    for (kind, subject) in missing {
        report(kind, subject);
    }
    if is_java && facts.unreadable > 0 {
        report(ProblemKind::Unreadable, facts.unreadable.to_string());
    }
    let declarations = |processors: bool| -> Vec<Declared> {
        facts
            .declarations
            .iter()
            .filter(|d| is_processor(&d.configuration) == processors)
            .filter_map(|d| {
                let scope = if processors {
                    Scope::Compile
                } else {
                    scope(&d.configuration, &facts.extends)?
                };
                Some(declared(p, d, scope, projects, &managed, &constraints))
            })
            .flatten()
            .collect()
    };
    let resolve = |dependencies: &[Declared]| {
        let request = Request {
            dependencies,
            managed: &managed,
            constraints: &constraints,
            locals,
            conflicts: Conflicts::Newest,
        };
        resolve_request(store, &request)
    };
    let dependencies = if is_java { declarations(false) } else { Vec::new() };
    let resolution = resolve(&dependencies);
    let processors = if is_java { declarations(true) } else { Vec::new() };
    let processor_path: Vec<PathBuf> = if processors.is_empty() {
        Vec::new()
    } else {
        let resolved = resolve(&processors);
        resolved
            .classpath(ClasspathKind::Runtime)
            .into_iter()
            .filter_map(|d| match &d.artifact {
                Artifact::File(path) => Some(path.clone()),
                _ => None,
            })
            .collect()
    };

    let packaging = if facts.has("war") {
        "war"
    } else if is_java {
        "jar"
    } else {
        "pom"
    };
    let dir = &node.dir;
    let resources = |dirs: Vec<PathBuf>| -> Vec<Resource> {
        dirs.into_iter()
            .map(|dir| Resource {
                dir,
                target_path: None,
                filtering: false,
                includes: Vec::new(),
                excludes: Vec::new(),
                at_delimiters_only: false,
            })
            .collect()
    };
    let (sources, mut test_sources, main_resources, test_resources) = if is_java {
        (
            facts.main_java.resolve(dir.join("src/main/java")),
            facts.test_java.resolve(dir.join("src/test/java")),
            resources(facts.main_resources.resolve(dir.join("src/main/resources"))),
            resources(facts.test_resources.resolve(dir.join("src/test/resources"))),
        )
    } else {
        Default::default()
    };
    if facts.has("java-test-fixtures") {
        test_sources.push(dir.join("src/testFixtures/java"));
    }

    // A toolchain decides the level when nothing else does.
    let toolchain = level(&facts.toolchain);
    let java = JavaLevel {
        source: level(&facts.source).or(toolchain),
        target: level(&facts.target).or(toolchain),
        release: level(&facts.release),
    };
    let test_java = JavaLevel {
        release: level(&facts.test_release).or(java.release),
        ..java
    };
    let mut args: Vec<String> = facts.compiler_args.clone();
    let parameters = args.iter().any(|a| a == "-parameters") || facts.has(SPRING_BOOT);
    args.retain(|a| a != "-parameters");
    // Gradle does not look for annotation processors on the class path.
    if processors.is_empty() && !args.iter().any(|a| a.starts_with("-proc:")) {
        args.push("-proc:none".into());
    }
    let testing = Testing {
        arg_line: facts
            .jvm_args
            .iter()
            .map(|a| {
                if a.contains(' ') {
                    format!("\"{a}\"")
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
        system_properties: facts.system_properties.clone(),
        environment: facts.environment.clone(),
    };
    let module = Module {
        id,
        aggregator,
        coordinates: Coordinates {
            group_id: p.group.clone(),
            artifact_id: node.name.clone(),
            version: p.version.clone(),
            extension: if packaging == "pom" { "pom" } else { "jar" }.into(),
            classifier: None,
        },
        name: node.name.clone(),
        packaging: packaging.into(),
        dir: dir.clone(),
        pom: file,
        sources,
        test_sources,
        resources: main_resources,
        test_resources,
        java,
        test_java,
        resolution,
        compiler: Compiler {
            encoding: facts.encoding.clone().unwrap_or_else(|| "UTF-8".into()),
            parameters,
            args,
            processor_path,
        },
        testing,
        properties: HashMap::new(),
        gradle: Some(GradleProject {
            root: p.build.root.clone(),
            path: node.path.clone(),
            tasks: tasks(facts, is_java),
        }),
    };
    (module, problems)
}
