//! A Gradle build: its settings, its projects, and what the scripts say about
//! each of them.

use crate::catalog::Catalog;
use crate::eval::{Ctx, Eval, Facts, Notation, Value, Wanted};
use crate::properties;
use crate::syntax::Stmt;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Builds that hold the plugins of a build can have such builds themselves.
const MOST_NESTING: usize = 2;

pub struct Build {
    pub root: PathBuf,
    pub settings_file: Option<PathBuf>,
    pub settings: Settings,
    /// The root project first, then each project after its parent.
    pub projects: Vec<Node>,
    pub catalogs: HashMap<String, Catalog>,
    /// Versions of plugins, wherever the build names them.
    pub plugin_versions: HashMap<String, String>,
    /// The user's `gradle.properties`, which win over those of the build.
    user_properties: HashMap<String, String>,
    gradle_home: PathBuf,
    nesting: usize,
    /// Plugins that the build writes as scripts, by their ids.
    scripts: Option<HashMap<String, PathBuf>>,
    /// Files and what is wrong with them.
    pub problems: Vec<(PathBuf, String)>,
}

#[derive(Debug, Default)]
pub struct Settings {
    pub name: Option<String>,
    pub includes: Vec<String>,
    pub dirs: HashMap<String, PathBuf>,
    pub build_files: HashMap<String, String>,
    pub plugin_builds: Vec<PathBuf>,
    pub included_builds: Vec<PathBuf>,
}

pub struct Node {
    /// `:` for the root project, `:a:b` below it.
    pub path: String,
    pub name: String,
    pub dir: PathBuf,
    pub build_file: Option<PathBuf>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub facts: Facts,
    /// The `gradle.properties` in the project's folder.
    pub properties: HashMap<String, String>,
    /// Closures from other scripts that configure this project.
    pub pending: Vec<Deferred>,
    pub evaluated: bool,
}

/// A closure that configures another project, with what it saw where it was written.
pub struct Deferred {
    pub body: Vec<Stmt>,
    pub locals: HashMap<String, Value>,
    pub script: PathBuf,
}

impl Node {
    fn new(path: String, name: String, dir: PathBuf, parent: Option<usize>) -> Node {
        Node {
            path,
            name,
            dir,
            build_file: None,
            parent,
            children: Vec::new(),
            facts: Facts::default(),
            properties: HashMap::new(),
            pending: Vec::new(),
            evaluated: false,
        }
    }
}

impl Build {
    /// Reads the build in `root`. `gradle_home` is the user's Gradle folder.
    pub fn read(root: &Path, gradle_home: &Path) -> Build {
        Build::nested(root, gradle_home, 0)
    }

    fn nested(root: &Path, gradle_home: &Path, nesting: usize) -> Build {
        let root = normalize(root);
        let name = root
            .file_name()
            .map_or_else(|| "root".to_owned(), |n| n.to_string_lossy().into_owned());
        let mut build = Build {
            settings_file: ["settings.gradle.kts", "settings.gradle"]
                .iter()
                .map(|n| root.join(n))
                .find(|p| p.is_file()),
            settings: Settings::default(),
            projects: vec![Node::new(":".into(), name, root.clone(), None)],
            catalogs: HashMap::new(),
            plugin_versions: HashMap::new(),
            user_properties: properties::read(&gradle_home.join("gradle.properties")),
            gradle_home: gradle_home.to_path_buf(),
            nesting,
            scripts: None,
            problems: Vec::new(),
            root,
        };
        build.projects[0].properties = properties::read(&build.root.join("gradle.properties"));
        if let Some(file) = build.settings_file.clone() {
            Eval::new(&mut build, 0).file(&file, &Ctx::Settings);
        }
        build.lay_out();
        build.plugin_builds();
        build.evaluate();
        build
    }

    /// Creates the projects that the settings include.
    fn lay_out(&mut self) {
        if let Some(name) = self.settings.name.clone() {
            self.projects[0].name = name;
        }
        for path in std::mem::take(&mut self.settings.includes) {
            self.add(&path);
        }
        if let Some(dir) = self.settings.dirs.get(":") {
            self.projects[0].dir = dir.clone();
        }
        for i in 0..self.projects.len() {
            let node = &self.projects[i];
            let names = match self.settings.build_files.get(&node.path) {
                Some(name) => vec![name.clone()],
                None => vec!["build.gradle.kts".to_owned(), "build.gradle".to_owned()],
            };
            let build_file = names.iter().map(|n| node.dir.join(n)).find(|p| p.is_file());
            if !node.dir.is_dir() {
                let file = self.settings_file.clone().unwrap_or_else(|| self.root.clone());
                let message = format!("project {} has no folder {}", node.path, node.dir.display());
                self.problems.push((file, message));
            }
            let properties = match i {
                0 => None,
                _ => Some(properties::read(&node.dir.join("gradle.properties"))),
            };
            let node = &mut self.projects[i];
            node.build_file = build_file;
            if let Some(properties) = properties {
                node.properties = properties;
            }
        }
        let default = self.root.join("gradle/libs.versions.toml");
        if !self.catalogs.contains_key("libs") && default.is_file() {
            self.load_catalog("libs", &default);
        }
    }

    fn add(&mut self, path: &str) -> usize {
        if let Some(known) = self.projects.iter().position(|p| p.path == path) {
            return known;
        }
        let (above, name) = path.rsplit_once(':').unwrap_or(("", path));
        let parent = self.add(if above.is_empty() { ":" } else { above });
        let dir = match self.settings.dirs.get(path) {
            Some(dir) => dir.clone(),
            None => self.projects[parent].dir.join(name),
        };
        self.projects.push(Node::new(
            path.to_owned(),
            name.to_owned(),
            normalize(&dir),
            Some(parent),
        ));
        let index = self.projects.len() - 1;
        self.projects[parent].children.push(index);
        index
    }

    /// Parents first, so that what they say about their children comes first.
    fn evaluate(&mut self) {
        let mut order = vec![0];
        let mut next = 0;
        while next < order.len() {
            let children = self.projects[order[next]].children.clone();
            order.extend(children);
            next += 1;
        }
        for i in order {
            let pending = std::mem::take(&mut self.projects[i].pending);
            let file = self.projects[i].build_file.clone();
            let mut eval = Eval::new(self, i);
            for closure in &pending {
                eval.deferred(i, closure);
            }
            if let Some(file) = file {
                eval.file(&file, &Ctx::Project);
            }
            self.projects[i].evaluated = true;
        }
    }

    /// The builds that hold plugins say which versions of them the project gets.
    fn plugin_builds(&mut self) {
        if self.nesting >= MOST_NESTING {
            return;
        }
        let mut builds = vec![self.root.join("buildSrc")];
        builds.extend(self.settings.plugin_builds.iter().cloned());
        for dir in builds.into_iter().filter(|d| d.is_dir()) {
            let inner = Build::nested(&dir, &self.gradle_home, self.nesting + 1);
            for node in &inner.projects {
                for declaration in &node.facts.declarations {
                    if let Notation::Module(wanted) = &declaration.notation {
                        self.plugin_from_artifact(wanted);
                    }
                }
            }
        }
    }

    /// Plugins come in artifacts, and some artifacts are known to hold one.
    pub fn plugin_from_artifact(&mut self, wanted: &Wanted) {
        let Some(version) = &wanted.version else {
            return;
        };
        let id = match (wanted.group.as_str(), wanted.name.as_str()) {
            ("org.springframework.boot", "spring-boot-gradle-plugin") => {
                "org.springframework.boot".to_owned()
            }
            ("io.spring.gradle", "dependency-management-plugin") => {
                "io.spring.dependency-management".to_owned()
            }
            (group, name) if name.strip_suffix(".gradle.plugin") == Some(group) => group.to_owned(),
            _ => return,
        };
        self.plugin_versions.entry(id).or_insert_with(|| version.clone());
    }

    /// The script of a plugin that the build writes itself.
    pub fn plugin_script(&mut self, id: &str) -> Option<PathBuf> {
        if self.scripts.is_none() {
            self.scripts = Some(self.find_scripts());
        }
        self.scripts.as_ref()?.get(id).cloned()
    }

    fn find_scripts(&self) -> HashMap<String, PathBuf> {
        let mut builds = vec![self.root.join("buildSrc")];
        builds.extend(self.settings.plugin_builds.iter().cloned());
        builds.extend(self.settings.included_builds.iter().cloned());
        let mut projects = Vec::new();
        for build in builds.into_iter().filter(|b| b.is_dir()) {
            let below = std::fs::read_dir(&build).into_iter().flatten().flatten();
            let below: Vec<PathBuf> = below.map(|e| e.path()).filter(|p| p.is_dir()).collect();
            projects.push(build);
            projects.extend(below);
        }
        let mut found = HashMap::new();
        for project in projects {
            for language in ["groovy", "kotlin"] {
                let top = project.join("src/main").join(language);
                let mut stack = vec![(top.clone(), 0)];
                while let Some((dir, depth)) = stack.pop() {
                    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                        let path = entry.path();
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if path.is_dir() && depth < 8 {
                            stack.push((path, depth + 1));
                            continue;
                        }
                        let Some(stem) = name
                            .strip_suffix(".gradle.kts")
                            .or_else(|| name.strip_suffix(".gradle"))
                        else {
                            continue;
                        };
                        found.entry(stem.to_owned()).or_insert_with(|| path.clone());
                        // Kotlin scripts in a package have its name in front.
                        let package: Vec<String> = dir
                            .strip_prefix(&top)
                            .into_iter()
                            .flat_map(|p| p.components())
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect();
                        if !package.is_empty() {
                            found.insert(format!("{}.{stem}", package.join(".")), path.clone());
                        }
                    }
                }
            }
        }
        found
    }

    pub fn load_catalog(&mut self, name: &str, file: &Path) {
        let read = std::fs::read(file)
            .map_err(|e| e.to_string())
            .and_then(|bytes| Catalog::read(&String::from_utf8_lossy(&bytes)));
        match read {
            Ok(catalog) => {
                let into = self.catalogs.entry(name.to_owned()).or_default();
                into.versions.extend(catalog.versions);
                into.libraries.extend(catalog.libraries);
                into.bundles.extend(catalog.bundles);
                into.plugins.extend(catalog.plugins);
            }
            Err(message) => self.problems.push((file.to_path_buf(), message)),
        }
    }

    /// A property from `gradle.properties`: the user's first, then those of
    /// the project and the projects above it.
    pub fn gradle_property(&self, index: usize, name: &str) -> Option<String> {
        if let Some(value) = self.user_properties.get(name) {
            return Some(value.clone());
        }
        let mut at = Some(index);
        while let Some(i) = at {
            if let Some(value) = self.projects[i].properties.get(name) {
                return Some(value.clone());
            }
            at = self.projects[i].parent;
        }
        None
    }

    /// The group of a project. Gradle makes one up from the path if none is set.
    pub fn group(&self, index: usize) -> String {
        if let Some(group) = &self.projects[index].facts.group {
            return group.clone();
        }
        if let Some(group) = self.gradle_property(index, "group") {
            return group;
        }
        let node = &self.projects[index];
        match node.parent {
            None => String::new(),
            Some(parent) => {
                let above = self.projects[parent]
                    .path
                    .trim_start_matches(':')
                    .replace(':', ".");
                let root = &self.projects[0].name;
                if above.is_empty() {
                    root.clone()
                } else {
                    format!("{root}.{above}")
                }
            }
        }
    }

    pub fn version(&self, index: usize) -> String {
        let own = self.projects[index].facts.version.clone();
        own.or_else(|| self.gradle_property(index, "version"))
            .unwrap_or_else(|| "unspecified".into())
    }
}

/// Resolves `..` without touching the file system.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}
