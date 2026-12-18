//! Runs what build scripts say about their projects: plugins, dependencies,
//! Java versions, source folders, compiler and test settings, and the values
//! these are made of. Everything else is skipped, and a value that cannot be
//! known without running the script stays unknown.

use crate::build::{Build, Deferred};
use crate::catalog::{Entry, alias};
use crate::syntax::{Arg, Expr, Part, Stmt, parse};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Scripts that apply scripts that apply scripts end somewhere.
const MOST_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
    /// A project, by its path such as `:core`.
    Project(String),
    /// Several projects, such as `subprojects`.
    Projects(Vec<String>),
    /// The extra properties of a project.
    Extra(String),
    Configurations,
    Configuration(String),
    /// `versionCatalogs`.
    Catalogs,
    /// An accessor into a version catalog, such as `libs.boot.web`.
    Catalog(String, Vec<String>),
    /// A type-safe project accessor, such as `projects.core`.
    Typed(Vec<String>),
    Platform(Box<Value>, bool),
    Files(Vec<PathBuf>),
    Pair(Box<Value>, Box<Value>),
    /// A class that scripts refer to, such as `JavaVersion`.
    Class(&'static str),
    Providers,
    Null,
    Unknown,
}

/// A dependency on a module in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub group: String,
    pub name: String,
    pub version: Option<String>,
    pub classifier: Option<String>,
    pub extension: Option<String>,
}

impl Wanted {
    /// `group:name[:version[:classifier]][@extension]`
    pub fn parse(text: &str) -> Option<Wanted> {
        let (text, extension) = match text.split_once('@') {
            Some((text, extension)) => (text, Some(extension.to_owned())),
            None => (text, None),
        };
        let mut parts = text.split(':').map(str::trim);
        let group = parts.next()?.to_owned();
        let name = parts.next()?.to_owned();
        let part = |p: Option<&str>| p.filter(|p| !p.is_empty()).map(str::to_owned);
        let version = part(parts.next());
        let classifier = part(parts.next());
        if group.is_empty() || name.is_empty() || parts.next().is_some() || text.contains(char::is_whitespace)
        {
            return None;
        }
        Some(Wanted {
            group,
            name,
            version,
            classifier,
            extension,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notation {
    Module(Wanted),
    Project(String),
    Files(Vec<PathBuf>),
    /// `platform(…)`, and whether it is enforced.
    Platform(Wanted, bool),
    /// `platform(project(…))`: a project with the `java-platform` plugin.
    ProjectPlatform(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub configuration: String,
    pub notation: Notation,
    /// Groups and modules, `*` for any.
    pub exclusions: Vec<(String, String)>,
    pub transitive: bool,
}

/// Source folders: the usual one unless they are replaced, and those added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dirs {
    pub replaced: Option<Vec<PathBuf>>,
    pub added: Vec<PathBuf>,
}

impl Dirs {
    pub fn resolve(&self, usual: PathBuf) -> Vec<PathBuf> {
        let mut out = self.replaced.clone().unwrap_or_else(|| vec![usual]);
        for dir in &self.added {
            if !out.contains(dir) {
                out.push(dir.clone());
            }
        }
        out
    }
}

/// What the scripts say about one project.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub plugins: Vec<String>,
    pub group: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub extra: HashMap<String, Value>,
    pub declarations: Vec<Declaration>,
    /// From `constraints { … }`.
    pub constraints: Vec<Wanted>,
    /// BOMs that the dependency management plugin imports, in order.
    pub boms: Vec<Wanted>,
    /// Versions that the dependency management plugin sets, or that are forced.
    pub managed: Vec<Wanted>,
    pub exclusions: Vec<(String, String)>,
    /// Configurations that take the dependencies of others.
    pub extends: Vec<(String, String)>,
    pub source: Option<String>,
    pub target: Option<String>,
    pub release: Option<String>,
    pub test_release: Option<String>,
    pub toolchain: Option<String>,
    pub encoding: Option<String>,
    pub compiler_args: Vec<String>,
    pub main_java: Dirs,
    pub test_java: Dirs,
    pub main_resources: Dirs,
    pub test_resources: Dirs,
    pub jvm_args: Vec<String>,
    pub system_properties: Vec<(String, String)>,
    pub environment: Vec<(String, String)>,
    /// Dependencies that could not be read.
    pub unreadable: usize,
}

impl Facts {
    pub fn has(&self, plugin: &str) -> bool {
        self.plugins.iter().any(|p| p == plugin)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Main,
    Test,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Java,
    Resources,
}

/// What a block configures.
#[derive(Debug, Clone, PartialEq)]
pub enum Ctx {
    Project,
    Settings,
    /// `plugins { … }`. In `pluginManagement` only versions are taken.
    Plugins {
        manage: bool,
    },
    Apply,
    Dependencies,
    /// The declarations that a closure after them configures.
    Dependency(usize, usize),
    DependencyVersion(usize, usize),
    Constraints,
    Classpath,
    Buildscript,
    Java,
    Toolchain,
    Kotlin,
    Compile(Which),
    CompileOptions(Which),
    Test,
    Tasks,
    SourceSets,
    SourceSet(Option<Which>),
    SourceDirs(Which, Kind),
    Configurations,
    /// A configuration, `*` for all of them.
    Configuration(String),
    ResolutionStrategy,
    DependencyManagement,
    BomImports,
    ManagedDependencies,
    DependencySet {
        group: String,
        version: Option<String>,
    },
    Extra,
    /// Projects that a closure configures, such as `subprojects.each`.
    Projects(Vec<usize>),
    PluginManagement,
    ResolutionManagement,
    VersionCatalogs,
    CatalogBuilder(String),
    /// A property of what the inner context configures, for `.set(…)` and the like.
    Property(Box<Ctx>, String),
}

/// One link in a chain such as `tasks.withType(JavaCompile).configureEach`.
#[derive(Debug, Clone, Copy)]
pub enum Step<'e> {
    Name(&'e str),
    Call(&'e str, &'e [Arg]),
    Index(&'e Expr),
}

/// The chain that an expression is made of, from its start.
fn steps(expr: &Expr) -> Option<Vec<Step<'_>>> {
    Some(match expr {
        Expr::Name(name) => vec![Step::Name(name)],
        Expr::Member(of, name) => {
            let mut out = steps(of)?;
            out.push(Step::Name(name));
            out
        }
        Expr::Call(callee, args, None) => match callee.as_ref() {
            Expr::Name(name) => vec![Step::Call(name, args)],
            Expr::Member(of, name) => {
                let mut out = steps(of)?;
                out.push(Step::Call(name, args));
                out
            }
            _ => return None,
        },
        Expr::Index(of, key) => {
            let mut out = steps(of)?;
            out.push(Step::Index(key));
            out
        }
        _ => return None,
    })
}

/// `[compileJava, compileTestJava]*.options*.encoding`: each item with the rest of the chain.
fn spread(expr: &Expr) -> Option<Vec<Vec<Step<'_>>>> {
    match expr {
        Expr::List(items) => Some(items.iter().filter_map(steps).collect()),
        Expr::Member(of, name) => {
            let mut out = spread(of)?;
            for chain in &mut out {
                chain.push(Step::Name(name));
            }
            Some(out)
        }
        _ => None,
    }
}

/// `withType<JavaCompile>` to `withType` and `JavaCompile`.
fn split_type(name: &str) -> (&str, Option<&str>) {
    match name.split_once('<') {
        Some((base, rest)) => (base, Some(rest.trim_end_matches('>'))),
        None => (name, None),
    }
}

/// The simple name of a class that is written as a value, such as `JavaCompile`.
fn class_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Name(name) => Some(name),
        Expr::Member(_, name) => Some(name),
        Expr::Binary(of, "as", _) => class_name(of),
        _ => None,
    }
}

fn task(name: &str) -> Option<Ctx> {
    Some(match name {
        "compileJava" => Ctx::Compile(Which::Main),
        "compileTestJava" => Ctx::Compile(Which::Test),
        "JavaCompile" => Ctx::Compile(Which::All),
        "test" | "Test" => Ctx::Test,
        _ => return None,
    })
}

fn source_set(name: &str) -> Option<Which> {
    match name {
        "main" => Some(Which::Main),
        "test" => Some(Which::Test),
        _ => None,
    }
}

/// Kotlin's accessors turn `my-lib` and `my_lib` into `myLib`.
pub fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '-' || c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Plugins that come with Gradle: there is no script to look for.
fn is_core(id: &str) -> bool {
    const CORE: [&str; 24] = [
        "java",
        "java-library",
        "java-platform",
        "java-test-fixtures",
        "java-gradle-plugin",
        "application",
        "war",
        "ear",
        "groovy",
        "scala",
        "antlr",
        "base",
        "distribution",
        "idea",
        "eclipse",
        "maven-publish",
        "ivy-publish",
        "signing",
        "jacoco",
        "checkstyle",
        "pmd",
        "codenarc",
        "version-catalog",
        "jvm-test-suite",
    ];
    CORE.contains(&id) || id.starts_with("org.gradle.") || id.starts_with("org.jetbrains.kotlin")
}

fn plugin_id(id: &str) -> String {
    let id = id.trim();
    id.strip_prefix("org.gradle.")
        .filter(|rest| is_core(rest))
        .unwrap_or(id)
        .to_owned()
}

pub struct Eval<'b> {
    pub build: &'b mut Build,
    pub current: usize,
    pub locals: HashMap<String, Value>,
    /// The script being read, for `apply from`.
    pub script: PathBuf,
    depth: usize,
    /// Plugins whose scripts are being read, so that none applies itself.
    applying: Vec<String>,
}

impl<'b> Eval<'b> {
    pub fn new(build: &'b mut Build, current: usize) -> Self {
        Eval {
            build,
            current,
            locals: HashMap::new(),
            script: PathBuf::new(),
            depth: 0,
            applying: Vec::new(),
        }
    }

    fn facts(&mut self) -> &mut Facts {
        &mut self.build.projects[self.current].facts
    }

    fn path(&self) -> &str {
        &self.build.projects[self.current].path
    }

    /// Reads a script and runs it with its own local variables.
    pub fn file(&mut self, path: &Path, ctx: &Ctx) {
        if self.depth >= MOST_DEPTH {
            return;
        }
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let groovy = !path.to_string_lossy().ends_with(".kts");
        let body = parse(&String::from_utf8_lossy(&bytes), groovy);
        let locals = std::mem::take(&mut self.locals);
        let script = std::mem::replace(&mut self.script, path.to_path_buf());
        self.depth += 1;
        self.run(&body, ctx);
        self.depth -= 1;
        self.locals = locals;
        self.script = script;
    }

    /// Runs a closure that another script left for this project.
    pub fn deferred(&mut self, target: usize, closure: &Deferred) {
        let current = std::mem::replace(&mut self.current, target);
        let mut locals = closure.locals.clone();
        locals.insert("it".into(), Value::Project(self.path().to_owned()));
        let locals = std::mem::replace(&mut self.locals, locals);
        let script = std::mem::replace(&mut self.script, closure.script.clone());
        self.run(&closure.body, &Ctx::Project);
        self.current = current;
        self.locals = locals;
        self.script = script;
    }

    pub fn run(&mut self, body: &[Stmt], ctx: &Ctx) {
        for stmt in body {
            self.statement(ctx, stmt);
        }
    }

    fn statement(&mut self, ctx: &Ctx, stmt: &Stmt) {
        match stmt {
            Stmt::Let(name, value) => {
                let value = self.value(value);
                self.locals.insert(name.clone(), value);
            }
            Stmt::Delegate(name, Some(value)) => {
                let value = self.value(value);
                self.facts().extra.insert(name.clone(), value.clone());
                self.locals.insert(name.clone(), value);
            }
            Stmt::Delegate(name, None) => {
                let value = self.property(self.current, name).unwrap_or(Value::Unknown);
                self.locals.insert(name.clone(), value);
            }
            Stmt::Assign(target, op, value) => self.assign(ctx, target, op, value),
            Stmt::Expr(expr) => self.expression(ctx, expr),
        }
    }

    fn expression(&mut self, ctx: &Ctx, expr: &Expr) {
        match ctx {
            Ctx::Plugins { manage } => return self.plugin(expr, *manage),
            Ctx::CatalogBuilder(name) => return self.catalog_entry(&name.clone(), expr),
            _ => {}
        }
        let Expr::Call(callee, args, closure) = expr else {
            return;
        };
        let closure = closure.as_deref();
        // Kotlin's `"implementation"("…")` for configurations it does not know.
        if let Expr::Text(_) = callee.as_ref()
            && matches!(ctx, Ctx::Dependencies)
        {
            let name = self.value(callee);
            if let Some(name) = self.text(&name) {
                self.declare(&name, args, closure);
            }
            return;
        }
        let Some(chain) = steps(callee) else {
            return;
        };
        let Some((Step::Name(last), before)) = chain.split_last() else {
            return;
        };
        if let Some(inner) = self.walk(ctx, before) {
            self.call(&inner, last, args, closure);
        }
    }

    /// Follows a chain from a context. A chain can start with the project itself.
    fn walk(&mut self, ctx: &Ctx, chain: &[Step]) -> Option<Ctx> {
        let mut ctx = ctx.clone();
        let mut chain = chain;
        if let Some((Step::Name(head), rest)) = chain.split_first()
            && self.is_own(head)
        {
            ctx = Ctx::Project;
            chain = rest;
        }
        for step in chain {
            ctx = self.descend(&ctx, step)?;
        }
        Some(ctx)
    }

    /// Whether a name stands for the project being configured.
    fn is_own(&self, name: &str) -> bool {
        match self.locals.get(name) {
            Some(Value::Project(path)) => path == self.path(),
            Some(_) => false,
            None => name == "project" || (name == "rootProject" && self.current == 0),
        }
    }

    fn descend(&mut self, ctx: &Ctx, step: &Step) -> Option<Ctx> {
        let (name, args) = match *step {
            Step::Name(name) => (name, None),
            Step::Call(name, args) => (name, Some(args)),
            Step::Index(key) => return self.descend_index(ctx, key),
        };
        let (name, kind) = split_type(name);
        let first = args.and_then(|a| a.first());
        let first_text = first.and_then(|a| {
            let value = self.value(&a.value);
            self.text(&value)
        });
        let class = kind.or_else(|| first.and_then(|a| class_name(&a.value)));
        use Ctx::*;
        Some(match (ctx, name) {
            (Project | Buildscript, "ext" | "extra") => Extra,
            (Project, "java") => Java,
            (Project, "kotlin") => Kotlin,
            (Project, "dependencies") => Dependencies,
            (Project, "plugins" | "pluginManager") => Plugins { manage: false },
            (Project, "apply") => Apply,
            (Project, "buildscript") => Buildscript,
            (Buildscript, "dependencies") => Classpath,
            (Project, "sourceSets") => SourceSets,
            (Project, "configurations") => Configurations,
            (Project, "tasks") => Tasks,
            (Project, "dependencyManagement") => DependencyManagement,
            (Project, "test" | "compileJava" | "compileTestJava") => task(name)?,
            (Project, "configure") if class == Some("JavaPluginExtension") => Java,
            (Project, "subprojects") => Projects(self.below(self.current)),
            (Project, "allprojects") => {
                let mut all = vec![self.current];
                all.extend(self.below(self.current));
                Projects(all)
            }
            (Projects(list), "each" | "forEach" | "configureEach" | "all") => Projects(list.clone()),
            (Tasks, "withType" | "configureEach" | "matching") => match class {
                Some(class) => task(class)?,
                None => Tasks,
            },
            (Tasks, "named" | "getByName" | "getAt" | "register") if name != "register" => {
                task(&first_text?)?
            }
            (Tasks, other) => task(other)?,
            (Compile(which), "options") => CompileOptions(*which),
            (Java | Kotlin, "toolchain" | "jvmToolchain") => Toolchain,
            (SourceSets, "main" | "test") => SourceSet(source_set(name)),
            (SourceSets, "named" | "getByName" | "getAt" | "maybeCreate" | "create" | "register") => {
                SourceSet(source_set(&first_text?))
            }
            (SourceSets, _) => SourceSet(None),
            (SourceSet(Some(which)), "java") => SourceDirs(*which, Kind::Java),
            (SourceSet(Some(which)), "resources") => SourceDirs(*which, Kind::Resources),
            (Configurations, "all" | "configureEach") => Configuration("*".into()),
            (Configurations, "named" | "getByName" | "getAt") => Configuration(first_text?),
            (Configurations, other) if args.is_none() => Configuration(other.into()),
            (Configuration(_), "resolutionStrategy") => ResolutionStrategy,
            (Dependency(from, to), "version") => DependencyVersion(*from, *to),
            (DependencyManagement, "imports") => BomImports,
            (DependencyManagement, "dependencies") => ManagedDependencies,
            (Settings, "pluginManagement") => PluginManagement,
            (Settings, "dependencyResolutionManagement") => ResolutionManagement,
            (PluginManagement, "plugins") => Plugins { manage: true },
            (ResolutionManagement, "versionCatalogs") => VersionCatalogs,
            (VersionCatalogs, "create" | "register" | "maybeCreate") => CatalogBuilder(first_text?),
            (VersionCatalogs, other) if args.is_none() => CatalogBuilder(other.into()),
            (ManagedDependencies, "dependencySet") => {
                let map = self.named(args?);
                DependencySet {
                    group: map.get("group")?.clone(),
                    version: map.get("version").cloned(),
                }
            }
            // What hands back what it was called on.
            (
                Compile(_) | Test | Configuration(_) | SourceSet(_),
                "configure" | "configureEach" | "get" | "all",
            ) => ctx.clone(),
            (Extra, other) => Property(Box::new(Extra), other.into()),
            (Property(_, _), _)
            | (Projects(_), _)
            | (Settings, _)
            | (Dependencies, _)
            | (Plugins { .. }, _) => {
                return None;
            }
            (_, other) if args.is_none() => Property(Box::new(ctx.clone()), other.into()),
            _ => return None,
        })
    }

    fn descend_index(&mut self, ctx: &Ctx, key: &Expr) -> Option<Ctx> {
        let key = self.value(key);
        let key = self.text(&key)?;
        Some(match ctx {
            Ctx::SourceSets => Ctx::SourceSet(source_set(&key)),
            Ctx::Configurations => Ctx::Configuration(key),
            Ctx::Tasks => task(&key)?,
            Ctx::Extra => Ctx::Property(Box::new(Ctx::Extra), key),
            _ => return None,
        })
    }

    /// Projects below one, the deepest last.
    fn below(&self, index: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![index];
        while let Some(i) = stack.pop() {
            for &child in self.build.projects[i].children.iter().rev() {
                out.push(child);
                stack.push(child);
            }
        }
        out
    }

    fn call(&mut self, ctx: &Ctx, name: &str, args: &[Arg], closure: Option<&[Stmt]>) {
        if *ctx == Ctx::Project {
            match (name, closure) {
                ("allprojects", Some(body)) => {
                    let mut all = vec![self.current];
                    all.extend(self.below(self.current));
                    return self.configure(all, body);
                }
                ("subprojects", Some(body)) => return self.configure(self.below(self.current), body),
                ("project" | "configure", Some(body)) => {
                    let targets: Vec<usize> = args
                        .iter()
                        .flat_map(|a| {
                            let value = self.value(&a.value);
                            self.targets(&value)
                        })
                        .collect();
                    return self.configure(targets, body);
                }
                ("afterEvaluate", Some(body)) => return self.run(body, ctx),
                ("apply", None) => return self.apply(args),
                _ => {}
            }
        }
        match ctx {
            Ctx::Projects(targets) if closure.is_some() => {
                return self.configure(targets.clone(), closure.unwrap_or_default());
            }
            Ctx::Dependencies => return self.dependency(name, args, closure),
            Ctx::Constraints => {
                for wanted in self.wanted(args) {
                    self.facts().constraints.push(wanted);
                }
                return;
            }
            Ctx::Plugins { manage: false } if matches!(name, "apply" | "id") => {
                for arg in args {
                    let value = self.value(&arg.value);
                    if let Some(id) = self.text(&value) {
                        self.apply_plugin(&id);
                    }
                }
                return;
            }
            Ctx::Plugins { .. } if matches!(name, "withId" | "withPlugin" | "withType") => {
                let id = args.first().and_then(|a| match class_name(&a.value) {
                    Some("JavaPlugin") => Some("java".to_owned()),
                    Some("JavaLibraryPlugin") => Some("java-library".to_owned()),
                    _ => {
                        let value = self.value(&a.value);
                        self.text(&value)
                    }
                });
                if let (Some(id), Some(body)) = (id, closure)
                    && self.build.projects[self.current].facts.has(&plugin_id(&id))
                {
                    self.run(body, &Ctx::Project);
                }
                return;
            }
            _ => {}
        }
        if let Some(body) = closure {
            let step = if args.is_empty() {
                Step::Name(name)
            } else {
                Step::Call(name, args)
            };
            if let Some(inner) = self.descend(ctx, &step) {
                self.run(body, &inner);
            }
            return;
        }
        self.action(ctx, name, args);
    }

    /// What a call without a closure does.
    fn action(&mut self, ctx: &Ctx, name: &str, args: &[Arg]) {
        let values: Vec<Value> = args.iter().map(|a| self.value(&a.value)).collect();
        let texts: Vec<String> = values.iter().flat_map(|v| self.texts(v)).collect();
        let (name, _) = split_type(name);
        match (ctx, name) {
            (Ctx::Apply, "plugin") => {
                for id in &texts {
                    self.apply_plugin(id);
                }
            }
            (Ctx::Apply, "from") => {
                for location in &texts {
                    self.apply_from(location);
                }
            }
            (Ctx::Dependency(from, to), "exclude") => {
                let exclusion = self.exclusion(args);
                for d in &mut self.facts().declarations[*from..*to] {
                    d.exclusions.extend(exclusion.clone());
                }
            }
            (Ctx::DependencyVersion(from, to), "strictly" | "require" | "prefer") => {
                let Some(version) = texts.first() else { return };
                let version = crate::catalog::gradle_range(version);
                for d in &mut self.facts().declarations[*from..*to] {
                    if let Notation::Module(m) | Notation::Platform(m, _) = &mut d.notation
                        && (name != "prefer" || m.version.is_none())
                    {
                        m.version = Some(version.clone());
                    }
                }
            }
            (Ctx::Configuration(_), "exclude") => {
                let exclusion = self.exclusion(args);
                self.facts().exclusions.extend(exclusion);
            }
            (Ctx::Configuration(configuration), "extendsFrom" | "setExtendsFrom") => {
                for arg in args {
                    if let Some(from) = configuration_name(&arg.value) {
                        let pair = (configuration.clone(), from.to_owned());
                        self.facts().extends.push(pair);
                    }
                }
            }
            (Ctx::ResolutionStrategy, "force") => {
                for wanted in texts.iter().filter_map(|t| Wanted::parse(t)) {
                    self.facts().managed.push(wanted);
                }
            }
            (Ctx::Test, "jvmArgs") => self.facts().jvm_args.extend(texts),
            (Ctx::Test, "systemProperty") => {
                if let [key, value, ..] = &texts[..] {
                    self.facts().system_properties.push((key.clone(), value.clone()));
                }
            }
            (Ctx::Test, "systemProperties" | "environment") if values.len() == 1 => {
                let pairs = self.pairs(&values[0]);
                let facts = self.facts();
                let list = if name == "environment" {
                    &mut facts.environment
                } else {
                    &mut facts.system_properties
                };
                list.extend(pairs);
            }
            (Ctx::Test, "environment") => {
                if let [key, value, ..] = &texts[..] {
                    self.facts().environment.push((key.clone(), value.clone()));
                }
            }
            (Ctx::SourceDirs(which, kind), "srcDir" | "srcDirs") => {
                let dirs = texts.iter().map(|t| self.file_path(t)).collect();
                self.dirs(*which, *kind).added.extend::<Vec<_>>(dirs);
            }
            (Ctx::SourceDirs(which, kind), "setSrcDirs") => {
                let dirs = texts.iter().map(|t| self.file_path(t)).collect();
                self.dirs(*which, *kind).replaced = Some(dirs);
            }
            (Ctx::BomImports, "mavenBom") => {
                for wanted in texts.iter().filter_map(|t| Wanted::parse(t)) {
                    self.facts().boms.push(wanted);
                }
            }
            (Ctx::ManagedDependencies, "dependency") => {
                let found = match values.first() {
                    Some(Value::Map(_)) => self.wanted(args),
                    _ => texts.iter().filter_map(|t| Wanted::parse(t)).collect(),
                };
                self.facts().managed.extend(found);
            }
            (Ctx::DependencySet { group, version }, "entry") => {
                for name in texts {
                    let wanted = Wanted {
                        group: group.clone(),
                        name,
                        version: version.clone(),
                        classifier: None,
                        extension: None,
                    };
                    self.facts().managed.push(wanted);
                }
            }
            (Ctx::Extra, "set") => {
                if let (Some(key), Some(value)) = (texts.first(), values.get(1)) {
                    self.facts().extra.insert(key.clone(), value.clone());
                }
            }
            (Ctx::Property(inner, property), "set" | "convention" | "value") => {
                if let Some(value) = values.into_iter().next() {
                    self.set(inner, property, "=", value);
                }
            }
            (Ctx::Property(inner, property), "add" | "addAll") => {
                self.set(inner, property, "+=", Value::List(values));
            }
            (Ctx::Property(inner, property), "put") => {
                if let [key, value, ..] = &texts[..] {
                    let pair = Value::Map(vec![(key.clone(), Value::Text(value.clone()))]);
                    self.set(inner, property, "+=", pair);
                }
            }
            (Ctx::Kotlin, "jvmToolchain") => self.facts().toolchain = texts.into_iter().next(),
            (Ctx::Classpath, "classpath") => {
                for wanted in texts.iter().filter_map(|t| Wanted::parse(t)) {
                    self.build.plugin_from_artifact(&wanted);
                }
            }
            (Ctx::Settings, "include") => {
                for path in texts {
                    let path = if path.starts_with(':') {
                        path
                    } else {
                        format!(":{path}")
                    };
                    self.build.settings.includes.push(path);
                }
            }
            (Ctx::Settings, "includeFlat") => {
                for name in texts {
                    let path = format!(":{}", name.trim_start_matches(':'));
                    let dir = self.build.root.parent().unwrap_or(&self.build.root).join(&name);
                    self.build.settings.includes.push(path.clone());
                    self.build.settings.dirs.insert(path, dir);
                }
            }
            (Ctx::Settings, "includeBuild") => {
                for dir in texts {
                    let dir = self.file_path(&dir);
                    self.build.settings.included_builds.push(dir);
                }
            }
            (Ctx::PluginManagement, "includeBuild") => {
                for dir in texts {
                    let dir = self.file_path(&dir);
                    self.build.settings.plugin_builds.push(dir);
                }
            }
            _ => {}
        }
    }

    fn dirs(&mut self, which: Which, kind: Kind) -> &mut Dirs {
        let facts = self.facts();
        match (which, kind) {
            (Which::Test, Kind::Java) => &mut facts.test_java,
            (Which::Test, Kind::Resources) => &mut facts.test_resources,
            (_, Kind::Java) => &mut facts.main_java,
            (_, Kind::Resources) => &mut facts.main_resources,
        }
    }

    /// `exclude group: 'g', module: 'm'`
    fn exclusion(&mut self, args: &[Arg]) -> Vec<(String, String)> {
        let map = match args {
            [Arg { name: None, value }] => match self.value(value) {
                Value::Map(entries) => entries
                    .into_iter()
                    .filter_map(|(k, v)| Some((k, self.text(&v)?)))
                    .collect(),
                _ => HashMap::new(),
            },
            _ => self.named(args),
        };
        let group = map.get("group").cloned();
        let module = map.get("module").cloned();
        if group.is_none() && module.is_none() {
            return Vec::new();
        }
        vec![(
            group.unwrap_or_else(|| "*".into()),
            module.unwrap_or_else(|| "*".into()),
        )]
    }

    /// Named arguments whose values are texts.
    fn named(&mut self, args: &[Arg]) -> HashMap<String, String> {
        args.iter()
            .filter_map(|a| {
                let name = a.name.clone()?;
                let value = self.value(&a.value);
                Some((name, self.text(&value)?))
            })
            .collect()
    }

    fn pairs(&self, value: &Value) -> Vec<(String, String)> {
        match value {
            Value::Map(entries) => entries
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), self.text(v)?)))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Modules named by the arguments of a call.
    fn wanted(&mut self, args: &[Arg]) -> Vec<Wanted> {
        let value = self.arguments(args);
        self.notations(&value)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| match n {
                Notation::Module(m) | Notation::Platform(m, _) => Some(m),
                _ => None,
            })
            .collect()
    }

    /// The arguments as one value: a map for named ones, a list for several.
    fn arguments(&mut self, args: &[Arg]) -> Value {
        if args.iter().any(|a| a.name.is_some()) {
            let entries = args
                .iter()
                .map(|a| (a.name.clone().unwrap_or_default(), self.value(&a.value)))
                .collect();
            return Value::Map(entries);
        }
        match args {
            [one] => self.value(&one.value),
            _ => Value::List(args.iter().map(|a| self.value(&a.value)).collect()),
        }
    }

    fn dependency(&mut self, name: &str, args: &[Arg], closure: Option<&[Stmt]>) {
        match name {
            "constraints" => {
                if let Some(body) = closure {
                    self.run(body, &Ctx::Constraints);
                }
            }
            "add" => {
                let Some((configuration, rest)) = args.split_first() else {
                    return;
                };
                let configuration = self.value(&configuration.value);
                if let Some(configuration) = self.text(&configuration) {
                    self.declare(&configuration, rest, closure);
                }
            }
            "components" | "modules" | "attributesSchema" | "registerTransform" | "artifactTypes"
            | "platform" | "enforcedPlatform" | "project" | "files" | "fileTree" | "testFixtures"
            | "kotlin" | "gradleApi" | "localGroovy" | "module" | "create" => {}
            configuration => self.declare(configuration, args, closure),
        }
    }

    fn declare(&mut self, configuration: &str, args: &[Arg], closure: Option<&[Stmt]>) {
        if args.is_empty() {
            return;
        }
        let value = self.arguments(args);
        let Some(notations) = self.notations(&value) else {
            self.facts().unreadable += 1;
            return;
        };
        let facts = self.facts();
        let from = facts.declarations.len();
        for notation in notations {
            facts.declarations.push(Declaration {
                configuration: configuration.to_owned(),
                notation,
                exclusions: Vec::new(),
                transitive: true,
            });
        }
        let to = facts.declarations.len();
        if let Some(body) = closure {
            self.run(body, &Ctx::Dependency(from, to));
        }
    }

    /// What a value names as dependencies. `None` if that cannot be known.
    pub fn notations(&self, value: &Value) -> Option<Vec<Notation>> {
        Some(match value {
            Value::Text(text) => vec![Notation::Module(Wanted::parse(text)?)],
            Value::Map(entries) => {
                let get = |key: &str| {
                    let (_, value) = entries.iter().find(|(k, _)| k == key)?;
                    self.text(value)
                };
                if let Some(path) = get("path") {
                    return Some(vec![Notation::Project(self.absolute(&path))]);
                }
                vec![Notation::Module(Wanted {
                    group: get("group").unwrap_or_default(),
                    name: get("name")?,
                    version: get("version"),
                    classifier: get("classifier"),
                    extension: get("ext").or_else(|| get("extension")),
                })]
            }
            Value::Project(path) => vec![Notation::Project(path.clone())],
            Value::Typed(chain) => vec![Notation::Project(self.typed(chain)?)],
            Value::Catalog(name, path) => match self.build.catalogs.get(name)?.entry(path)? {
                Entry::Library(l) => vec![Notation::Module(Wanted {
                    group: l.group.clone(),
                    name: l.name.clone(),
                    version: l.version.clone(),
                    classifier: None,
                    extension: None,
                })],
                Entry::Bundle(libraries) => libraries
                    .into_iter()
                    .map(|l| {
                        Notation::Module(Wanted {
                            group: l.group.clone(),
                            name: l.name.clone(),
                            version: l.version.clone(),
                            classifier: None,
                            extension: None,
                        })
                    })
                    .collect(),
                _ => return None,
            },
            Value::List(items) => {
                let mut out = Vec::new();
                for item in items {
                    out.extend(self.notations(item)?);
                }
                out
            }
            Value::Platform(inner, enforced) => self
                .notations(inner)?
                .into_iter()
                .map(|n| match n {
                    Notation::Module(m) => Some(Notation::Platform(m, *enforced)),
                    Notation::Project(path) => Some(Notation::ProjectPlatform(path)),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?,
            Value::Files(paths) => vec![Notation::Files(paths.clone())],
            _ => return None,
        })
    }

    /// `projects.core.api` to `:core:api`.
    fn typed(&self, chain: &[String]) -> Option<String> {
        self.build
            .projects
            .iter()
            .find(|p| {
                let parts: Vec<String> = p.path.split(':').filter(|s| !s.is_empty()).map(camel).collect();
                parts == chain
            })
            .map(|p| p.path.clone())
    }

    /// A project path that may be relative to the current project.
    fn absolute(&self, path: &str) -> String {
        if path.starts_with(':') {
            return path.to_owned();
        }
        match self.path() {
            ":" => format!(":{path}"),
            own => format!("{own}:{path}"),
        }
    }

    fn targets(&self, value: &Value) -> Vec<usize> {
        let index = |path: &str| self.build.projects.iter().position(|p| p.path == path);
        match value {
            Value::Project(path) => index(path).into_iter().collect(),
            Value::Projects(paths) => paths.iter().filter_map(|p| index(p)).collect(),
            Value::List(items) => items.iter().flat_map(|v| self.targets(v)).collect(),
            _ => Vec::new(),
        }
    }

    /// Runs a closure for other projects, now if they are already configured.
    fn configure(&mut self, targets: Vec<usize>, body: &[Stmt]) {
        for target in targets {
            let closure = Deferred {
                body: body.to_vec(),
                locals: self.locals.clone(),
                script: self.script.clone(),
            };
            if target == self.current || self.build.projects[target].evaluated {
                self.deferred(target, &closure);
            } else {
                self.build.projects[target].pending.push(closure);
            }
        }
    }

    // ---- plugins ---------------------------------------------------------------------------

    fn plugin(&mut self, expr: &Expr, manage: bool) {
        let Some((id, version, apply)) = self.plugin_spec(expr) else {
            return;
        };
        let id = plugin_id(&id);
        if let Some(version) = version {
            self.build.plugin_versions.insert(id.clone(), version);
        }
        if apply && !manage {
            self.apply_plugin(&id);
        }
    }

    /// `id 'x' version 'v' apply false`, read from the outside in.
    fn plugin_spec(&mut self, expr: &Expr) -> Option<(String, Option<String>, bool)> {
        match expr {
            Expr::Name(name) => Some((name.clone(), None, true)),
            Expr::Call(callee, args, _) => {
                let first = args.first().map(|a| self.value(&a.value));
                let first = first.and_then(|v| match v {
                    Value::Catalog(..) => Some(v),
                    other => self.text(&other).map(Value::Text),
                });
                match callee.as_ref() {
                    Expr::Member(inner, name) if name == "version" => {
                        let (id, _, apply) = self.plugin_spec(inner)?;
                        Some((id, first.and_then(|v| self.text(&v)), apply))
                    }
                    Expr::Member(inner, name) if name == "apply" => {
                        let (id, version, _) = self.plugin_spec(inner)?;
                        let apply = first.and_then(|v| self.text(&v)).is_none_or(|v| v != "false");
                        Some((id, version, apply))
                    }
                    Expr::Name(name) if name == "id" => Some((self.text(&first?)?, None, true)),
                    Expr::Name(name) if name == "kotlin" => Some((
                        format!("org.jetbrains.kotlin.{}", self.text(&first?)?),
                        None,
                        true,
                    )),
                    Expr::Name(name) if name == "alias" => {
                        let Value::Catalog(catalog, path) = first? else {
                            return None;
                        };
                        match self.build.catalogs.get(&catalog)?.entry(&path)? {
                            Entry::Plugin(id, version) => {
                                Some((id.to_owned(), version.map(str::to_owned), true))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub fn apply_plugin(&mut self, id: &str) {
        let id = plugin_id(id);
        if self.build.projects[self.current].facts.has(&id) {
            return;
        }
        self.facts().plugins.push(id.clone());
        if is_core(&id) || self.applying.contains(&id) {
            return;
        }
        // A plugin of the build itself, written as a script.
        if let Some(script) = self.build.plugin_script(&id) {
            self.applying.push(id);
            self.file(&script, &Ctx::Project);
            self.applying.pop();
        }
    }

    fn apply(&mut self, args: &[Arg]) {
        for arg in args {
            match arg.name.as_deref() {
                Some("plugin") => {
                    let id = match class_name(&arg.value) {
                        Some("JavaPlugin") => Some("java".to_owned()),
                        Some("JavaLibraryPlugin") => Some("java-library".to_owned()),
                        Some("ApplicationPlugin") => Some("application".to_owned()),
                        Some("WarPlugin") => Some("war".to_owned()),
                        _ => {
                            let value = self.value(&arg.value);
                            self.text(&value)
                        }
                    };
                    if let Some(id) = id {
                        self.apply_plugin(&id);
                    }
                }
                Some("from") => {
                    let value = self.value(&arg.value);
                    if let Some(location) = self.text(&value) {
                        self.apply_from(&location);
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_from(&mut self, location: &str) {
        // A script from the internet is not fetched.
        if location.contains("://") && !location.starts_with("file:") {
            return;
        }
        let location = location.trim_start_matches("file:");
        let path = self.file_path(location);
        self.file(&path, &Ctx::Project);
    }

    // ---- assignments -----------------------------------------------------------------------

    fn assign(&mut self, ctx: &Ctx, target: &Expr, op: &'static str, value: &Expr) {
        if let Some(chains) = spread(target) {
            let value = self.value(value);
            for chain in chains {
                self.assign_chain(ctx, &chain, op, value.clone());
            }
            return;
        }
        let Some(chain) = steps(target) else {
            return;
        };
        if *ctx == Ctx::Settings && self.settings_assign(&chain, value) {
            return;
        }
        let value = self.value(value);
        // A variable of the script, or an entry of a map that one holds.
        if let Some((Step::Name(head), rest)) = chain.split_first()
            && !self.is_own(head)
            && let Some(known) = self.locals.get(*head).cloned()
        {
            match rest {
                [] => {
                    let value = combine(known, op, value);
                    self.locals.insert((*head).to_owned(), value);
                }
                [Step::Name(key)] => {
                    if let Value::Map(mut entries) = known {
                        entries.retain(|(k, _)| k != key);
                        entries.push(((*key).to_owned(), value));
                        self.locals.insert((*head).to_owned(), Value::Map(entries));
                    }
                }
                _ => {}
            }
            return;
        }
        self.assign_chain(ctx, &chain, op, value);
    }

    fn assign_chain(&mut self, ctx: &Ctx, chain: &[Step], op: &'static str, value: Value) {
        let Some((last, before)) = chain.split_last() else {
            return;
        };
        let Some(inner) = self.walk(ctx, before) else {
            return;
        };
        match last {
            Step::Name(name) => self.set(&inner, name, op, value),
            Step::Index(key) => {
                let key = self.value(key);
                let Some(key) = self.text(&key) else { return };
                match inner {
                    Ctx::Extra => {
                        self.facts().extra.insert(key, value);
                    }
                    Ctx::Property(of, property) => {
                        let pair = Value::Map(vec![(key, value)]);
                        self.set(&of, &property, "+=", pair);
                    }
                    _ => {}
                }
            }
            Step::Call(..) => {}
        }
    }

    /// `rootProject.name = 'x'` and `project(':x').projectDir = file('y')`.
    fn settings_assign(&mut self, chain: &[Step], value: &Expr) -> bool {
        let value = self.value(value);
        let Some(text) = self.text(&value) else {
            return false;
        };
        match chain {
            [Step::Name("rootProject"), Step::Name("name")] => self.build.settings.name = Some(text),
            [Step::Name("rootProject"), Step::Name("buildFileName")] => {
                self.build.settings.build_files.insert(":".into(), text);
            }
            [Step::Call("project", args), Step::Name(property)] => {
                let path = args.first().map(|a| self.value(&a.value));
                let Some(path) = path.and_then(|p| self.text(&p)) else {
                    return true;
                };
                let path = if path.starts_with(':') {
                    path
                } else {
                    format!(":{path}")
                };
                match *property {
                    "projectDir" => {
                        let dir = self.file_path(&text);
                        self.build.settings.dirs.insert(path, dir);
                    }
                    "buildFileName" => {
                        self.build.settings.build_files.insert(path, text);
                    }
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }

    fn set(&mut self, ctx: &Ctx, name: &str, op: &str, value: Value) {
        let text = self.text(&value);
        match (ctx, name) {
            (Ctx::Project, "group") => self.facts().group = text,
            (Ctx::Project, "version") => self.facts().version = text,
            (Ctx::Project, "description") => self.facts().description = text,
            (Ctx::Project | Ctx::Java, "sourceCompatibility") => self.facts().source = text,
            (Ctx::Project | Ctx::Java, "targetCompatibility") => self.facts().target = text,
            (Ctx::Project, "buildDir" | "archivesBaseName" | "defaultTasks" | "mainClassName" | "status") => {
            }
            // Groovy keeps what else a script assigns as a variable of the script.
            (Ctx::Project, other) => {
                let known = self.locals.remove(other).unwrap_or(Value::Unknown);
                self.locals.insert(other.to_owned(), combine(known, op, value));
            }
            (Ctx::Toolchain, "languageVersion") => self.facts().toolchain = text,
            (Ctx::Compile(which), "sourceCompatibility") if *which != Which::Test => {
                self.facts().source = text
            }
            (Ctx::Compile(which), "targetCompatibility") if *which != Which::Test => {
                self.facts().target = text
            }
            (Ctx::CompileOptions(_), "encoding") => self.facts().encoding = text,
            (Ctx::CompileOptions(which), "release") => {
                let facts = self.facts();
                if *which != Which::Test {
                    facts.release = text.clone();
                }
                if *which != Which::Main {
                    facts.test_release = text;
                }
            }
            (Ctx::CompileOptions(_), "compilerArgs") => {
                let args = self.texts(&value);
                let facts = self.facts();
                if op == "=" {
                    facts.compiler_args = args;
                } else {
                    facts.compiler_args.extend(args);
                }
            }
            (Ctx::Test, "jvmArgs") => {
                let args = self.texts(&value);
                let facts = self.facts();
                if op == "=" {
                    facts.jvm_args = args;
                } else {
                    facts.jvm_args.extend(args);
                }
            }
            (Ctx::Test, "maxHeapSize") => {
                if let Some(size) = text {
                    self.facts().jvm_args.push(format!("-Xmx{size}"));
                }
            }
            (Ctx::Test, "minHeapSize") => {
                if let Some(size) = text {
                    self.facts().jvm_args.push(format!("-Xms{size}"));
                }
            }
            (Ctx::Test, "systemProperties") => {
                let pairs = self.pairs(&value);
                self.facts().system_properties.extend(pairs);
            }
            (Ctx::Test, "environment") => {
                let pairs = self.pairs(&value);
                self.facts().environment.extend(pairs);
            }
            (Ctx::SourceDirs(which, kind), "srcDirs" | "srcDir") => {
                let dirs: Vec<PathBuf> = self.texts(&value).iter().map(|t| self.file_path(t)).collect();
                let target = self.dirs(*which, *kind);
                if op == "=" && name == "srcDirs" {
                    target.replaced = Some(dirs);
                } else {
                    target.added.extend(dirs);
                }
            }
            (Ctx::Extra, key) => {
                let known = self.facts().extra.remove(key).unwrap_or(Value::Unknown);
                let value = combine(known, op, value);
                self.facts().extra.insert(key.to_owned(), value);
            }
            (Ctx::Property(of, map), key) if **of == Ctx::Extra => {
                let facts = self.facts();
                if let Some(Value::Map(entries)) = facts.extra.get_mut(map) {
                    entries.retain(|(k, _)| k != key);
                    entries.push((key.to_owned(), value));
                }
            }
            (Ctx::Dependency(from, to), "transitive") => {
                let transitive = text.as_deref() != Some("false");
                for d in &mut self.facts().declarations[*from..*to] {
                    d.transitive = transitive;
                }
            }
            _ => {}
        }
    }

    // ---- values ----------------------------------------------------------------------------

    pub fn value(&mut self, expr: &Expr) -> Value {
        match expr {
            Expr::Text(parts) => {
                let mut out = String::new();
                for part in parts {
                    match part {
                        Part::Plain(text) => out.push_str(text),
                        Part::Code(code) => {
                            let value = self.value(code);
                            match self.text(&value) {
                                Some(text) => out.push_str(&text),
                                None => return Value::Unknown,
                            }
                        }
                    }
                }
                Value::Text(out)
            }
            Expr::Number(number) => {
                Value::Text(number.trim_end_matches(['L', 'l', 'f', 'F', 'd', 'D']).to_owned())
            }
            Expr::Name(name) => self.lookup(name),
            Expr::Member(of, name) => {
                let of = self.value(of);
                self.member(of, name)
            }
            Expr::Index(of, key) => {
                let of = self.value(of);
                let key = self.value(key);
                self.index(of, key)
            }
            Expr::Call(callee, args, _) => match callee.as_ref() {
                Expr::Name(name) => self.function(name, args),
                Expr::Member(of, name) => {
                    let receiver = self.value(of);
                    self.method(receiver, name, args)
                }
                _ => Value::Unknown,
            },
            Expr::List(items) => Value::List(items.iter().map(|i| self.value(i)).collect()),
            Expr::Map(entries) => {
                Value::Map(entries.iter().map(|(k, v)| (k.clone(), self.value(v))).collect())
            }
            Expr::Binary(left, op, right) => {
                let left = self.value(left);
                match *op {
                    "+" => {
                        let right = self.value(right);
                        combine(left, "+=", right)
                    }
                    "?:" if matches!(left, Value::Null | Value::Unknown) => self.value(right),
                    "?:" | "as" => left,
                    "to" => Value::Pair(Box::new(left), Box::new(self.value(right))),
                    _ => Value::Unknown,
                }
            }
            Expr::Closure(_) | Expr::Other => Value::Unknown,
        }
    }

    /// A value as text, if it is one.
    pub fn text(&self, value: &Value) -> Option<String> {
        match value {
            Value::Text(text) => Some(text.clone()),
            Value::Catalog(name, path) => match self.build.catalogs.get(name)?.entry(path)? {
                Entry::Version(version) => Some(version.to_owned()),
                Entry::Library(l) => Some(match &l.version {
                    Some(version) => format!("{}:{}:{version}", l.group, l.name),
                    None => format!("{}:{}", l.group, l.name),
                }),
                _ => None,
            },
            _ => None,
        }
    }

    /// The texts in a value that may be a list.
    fn texts(&self, value: &Value) -> Vec<String> {
        match value {
            Value::List(items) => items.iter().flat_map(|v| self.texts(v)).collect(),
            Value::Files(paths) => paths.iter().map(|p| p.display().to_string()).collect(),
            other => self.text(other).into_iter().collect(),
        }
    }

    fn lookup(&self, name: &str) -> Value {
        if let Some(value) = self.locals.get(name) {
            return value.clone();
        }
        if let Some(value) = self.extra(self.current, name) {
            return value;
        }
        let node = &self.build.projects[self.current];
        match name {
            "project" => Value::Project(node.path.clone()),
            "rootProject" => Value::Project(":".into()),
            "parent" => node.parent.map_or(Value::Null, |p| {
                Value::Project(self.build.projects[p].path.clone())
            }),
            "subprojects" => Value::Projects(
                self.below(self.current)
                    .into_iter()
                    .map(|i| self.build.projects[i].path.clone())
                    .collect(),
            ),
            "allprojects" => {
                let mut all = vec![node.path.clone()];
                all.extend(
                    self.below(self.current)
                        .into_iter()
                        .map(|i| self.build.projects[i].path.clone()),
                );
                Value::Projects(all)
            }
            "ext" | "extra" => Value::Extra(node.path.clone()),
            "configurations" => Value::Configurations,
            "versionCatalogs" => Value::Catalogs,
            "projects" => Value::Typed(Vec::new()),
            "providers" => Value::Providers,
            "JavaVersion" => Value::Class("JavaVersion"),
            "JavaLanguageVersion" => Value::Class("JavaLanguageVersion"),
            "true" | "false" => Value::Text(name.to_owned()),
            "null" => Value::Null,
            "rootDir" | "settingsDir" => Value::Text(self.build.root.display().to_string()),
            "projectDir" => Value::Text(node.dir.display().to_string()),
            "buildDir" => Value::Text(node.dir.join("build").display().to_string()),
            "name" | "group" | "version" | "description" | "path" => self.field(self.current, name),
            "sourceCompatibility" => node.facts.source.clone().map_or(Value::Unknown, Value::Text),
            "targetCompatibility" => node.facts.target.clone().map_or(Value::Unknown, Value::Text),
            _ => {
                if let Some(value) = self.build.gradle_property(self.current, name) {
                    return Value::Text(value);
                }
                if self.build.catalogs.contains_key(name) {
                    return Value::Catalog(name.to_owned(), Vec::new());
                }
                Value::Unknown
            }
        }
    }

    /// An extra property of a project or of a project above it.
    fn extra(&self, index: usize, name: &str) -> Option<Value> {
        let mut at = Some(index);
        while let Some(i) = at {
            let node = &self.build.projects[i];
            if let Some(value) = node.facts.extra.get(name) {
                return Some(value.clone());
            }
            at = node.parent;
        }
        None
    }

    /// What `property('x')` finds.
    fn property(&self, index: usize, name: &str) -> Option<Value> {
        if let Some(value) = self.extra(index, name) {
            return Some(value);
        }
        if let Some(value) = self.build.gradle_property(index, name) {
            return Some(Value::Text(value));
        }
        match name {
            "name" | "group" | "version" | "description" | "path" => Some(self.field(index, name)),
            _ => None,
        }
    }

    fn field(&self, index: usize, name: &str) -> Value {
        let node = &self.build.projects[index];
        match name {
            "name" => Value::Text(node.name.clone()),
            "path" => Value::Text(node.path.clone()),
            "group" => Value::Text(self.build.group(index)),
            "version" => Value::Text(self.build.version(index)),
            "description" => node.facts.description.clone().map_or(Value::Null, Value::Text),
            _ => Value::Unknown,
        }
    }

    fn project_index(&self, path: &str) -> Option<usize> {
        self.build.projects.iter().position(|p| p.path == path)
    }

    fn member(&self, of: Value, name: &str) -> Value {
        // `SpringBootPlugin.BOM_COORDINATES`, however the class is written.
        if name == "BOM_COORDINATES" {
            return self
                .build
                .plugin_versions
                .get("org.springframework.boot")
                .map_or(Value::Unknown, |v| {
                    Value::Text(format!("org.springframework.boot:spring-boot-dependencies:{v}"))
                });
        }
        match of {
            Value::Project(path) => {
                let Some(index) = self.project_index(&path) else {
                    return Value::Unknown;
                };
                let node = &self.build.projects[index];
                match name {
                    "ext" | "extra" => Value::Extra(path),
                    "name" | "group" | "version" | "description" | "path" => self.field(index, name),
                    "projectDir" => Value::Text(node.dir.display().to_string()),
                    "rootDir" => Value::Text(self.build.root.display().to_string()),
                    "rootProject" => Value::Project(":".into()),
                    "configurations" => Value::Configurations,
                    "parent" => node.parent.map_or(Value::Null, |p| {
                        Value::Project(self.build.projects[p].path.clone())
                    }),
                    other if self.build.catalogs.contains_key(other) => {
                        Value::Catalog(other.to_owned(), Vec::new())
                    }
                    other => self.extra(index, other).unwrap_or(Value::Unknown),
                }
            }
            Value::Extra(path) => self
                .project_index(&path)
                .and_then(|i| self.extra(i, name))
                .unwrap_or(Value::Unknown),
            Value::Map(entries) => entries
                .into_iter()
                .find(|(k, _)| k == name)
                .map_or(Value::Unknown, |(_, v)| v),
            Value::Catalog(catalog, mut path) => {
                if !matches!(name, "requiredVersion" | "preferredVersion" | "strictVersion") {
                    path.push(name.to_owned());
                }
                Value::Catalog(catalog, path)
            }
            Value::Typed(mut chain) => {
                if name != "dependencyProject" {
                    chain.push(name.to_owned());
                }
                Value::Typed(chain)
            }
            Value::Configurations => Value::Configuration(name.to_owned()),
            Value::Class("JavaVersion") => match name.strip_prefix("VERSION_") {
                Some(version) if version.starts_with(|c: char| c.is_ascii_digit()) => {
                    Value::Text(version.replace('_', "."))
                }
                _ => Value::Unknown,
            },
            Value::Text(text) if name == "toString" => Value::Text(text),
            _ => Value::Unknown,
        }
    }

    fn index(&self, of: Value, key: Value) -> Value {
        let Some(key) = self.text(&key) else {
            return Value::Unknown;
        };
        match of {
            Value::Extra(path) | Value::Project(path) => self
                .project_index(&path)
                .and_then(|i| self.extra(i, &key))
                .unwrap_or(Value::Unknown),
            Value::Map(entries) => entries
                .into_iter()
                .find(|(k, _)| *k == key)
                .map_or(Value::Unknown, |(_, v)| v),
            Value::Configurations => Value::Configuration(key),
            Value::List(items) => key
                .parse::<usize>()
                .ok()
                .and_then(|i| items.into_iter().nth(i))
                .unwrap_or(Value::Unknown),
            _ => Value::Unknown,
        }
    }

    fn function(&mut self, name: &str, args: &[Arg]) -> Value {
        let (name, _) = split_type(name);
        let values: Vec<Value> = args.iter().map(|a| self.value(&a.value)).collect();
        let first = values.first().and_then(|v| self.text(v));
        match name {
            "project" => {
                let path = match self.arguments(args) {
                    Value::Map(entries) => entries
                        .into_iter()
                        .find(|(k, _)| k == "path")
                        .and_then(|(_, v)| self.text(&v)),
                    other => self.text(&other),
                };
                path.map_or(Value::Unknown, |p| Value::Project(self.absolute(&p)))
            }
            "property" => first
                .and_then(|n| self.property(self.current, &n))
                .unwrap_or(Value::Unknown),
            "findProperty" => first
                .and_then(|n| self.property(self.current, &n))
                .unwrap_or(Value::Null),
            "hasProperty" => {
                let has = first.is_some_and(|n| self.property(self.current, &n).is_some());
                Value::Text(has.to_string())
            }
            "platform" | "enforcedPlatform" => match values.into_iter().next() {
                Some(inner) => Value::Platform(Box::new(inner), name == "enforcedPlatform"),
                None => Value::Unknown,
            },
            "testFixtures" => values.into_iter().next().unwrap_or(Value::Unknown),
            "files" => Value::Files(
                values
                    .iter()
                    .flat_map(|v| self.texts(v))
                    .map(|t| self.file_path(&t))
                    .collect(),
            ),
            "file" | "File" => {
                let parts: Vec<String> = values.iter().filter_map(|v| self.text(v)).collect();
                if parts.len() != values.len() || parts.is_empty() {
                    return Value::Unknown;
                }
                let joined = parts[1..]
                    .iter()
                    .fold(self.file_path(&parts[0]), |p, part| p.join(part));
                Value::Text(joined.display().to_string())
            }
            "fileTree" => self.file_tree(args),
            "listOf" | "mutableListOf" | "setOf" | "mutableSetOf" | "arrayOf" | "arrayListOf"
            | "linkedSetOf" | "hashSetOf" => Value::List(values),
            "mapOf" | "mutableMapOf" | "hashMapOf" | "linkedMapOf" => Value::Map(
                values
                    .into_iter()
                    .filter_map(|v| match v {
                        Value::Pair(k, v) => Some((self.text(&k)?, *v)),
                        _ => None,
                    })
                    .collect(),
            ),
            "kotlin" => match &values[..] {
                [module] => self.text(module).map_or(Value::Unknown, |m| {
                    Value::Text(format!("org.jetbrains.kotlin:kotlin-{m}"))
                }),
                [module, version] => match (self.text(module), self.text(version)) {
                    (Some(m), Some(v)) => Value::Text(format!("org.jetbrains.kotlin:kotlin-{m}:{v}")),
                    _ => Value::Unknown,
                },
                _ => Value::Unknown,
            },
            _ => Value::Unknown,
        }
    }

    fn method(&mut self, receiver: Value, name: &str, args: &[Arg]) -> Value {
        let (name, _) = split_type(name);
        let values: Vec<Value> = args.iter().map(|a| self.value(&a.value)).collect();
        let first = values.first().and_then(|v| self.text(v));
        match (receiver, name) {
            (Value::Extra(path), "get" | "getAt") if values.len() == 1 => self.index(
                Value::Extra(path),
                values.into_iter().next().unwrap_or(Value::Unknown),
            ),
            (Value::Map(entries), "get" | "getAt" | "getValue") if values.len() == 1 => self.index(
                Value::Map(entries),
                values.into_iter().next().unwrap_or(Value::Unknown),
            ),
            (Value::Extra(path), "has") => {
                let has = first.is_some_and(|n| {
                    self.project_index(&path)
                        .and_then(|i| self.extra(i, &n))
                        .is_some()
                });
                Value::Text(has.to_string())
            }
            (
                value,
                "get" | "getOrNull" | "orNull" | "toString" | "trim" | "toInteger" | "toInt" | "toLong",
            ) if values.is_empty() => value,
            (Value::Null | Value::Unknown, "getOrElse" | "orElse") => {
                values.into_iter().next().unwrap_or(Value::Unknown)
            }
            (value, "getOrElse" | "orElse") => value,
            (Value::Project(path), "property" | "findProperty") => {
                let found = self
                    .project_index(&path)
                    .zip(first)
                    .and_then(|(i, n)| self.property(i, &n));
                found.unwrap_or(if name == "findProperty" {
                    Value::Null
                } else {
                    Value::Unknown
                })
            }
            (Value::Project(path), "project") => match first {
                Some(sub) if sub.starts_with(':') => Value::Project(sub),
                Some(sub) if path == ":" => Value::Project(format!(":{sub}")),
                Some(sub) => Value::Project(format!("{path}:{sub}")),
                None => Value::Unknown,
            },
            (Value::Catalogs, "named" | "find" | "getByName") => match first {
                Some(catalog) => Value::Catalog(catalog, Vec::new()),
                None => Value::Unknown,
            },
            (Value::Catalog(catalog, _), "findLibrary" | "findVersion" | "findBundle" | "findPlugin") => {
                let Some(found) = first else {
                    return Value::Unknown;
                };
                let mut path: Vec<String> = match name {
                    "findVersion" => vec!["versions".into()],
                    "findBundle" => vec!["bundles".into()],
                    "findPlugin" => vec!["plugins".into()],
                    _ => Vec::new(),
                };
                path.extend(alias(&found).split('.').map(str::to_owned));
                Value::Catalog(catalog, path)
            }
            (Value::Providers, "gradleProperty") => first
                .and_then(|n| self.build.gradle_property(self.current, &n))
                .map_or(Value::Null, Value::Text),
            (Value::Class("JavaLanguageVersion"), "of") | (Value::Class("JavaVersion"), "toVersion") => {
                first.map_or(Value::Unknown, Value::Text)
            }
            (Value::Configurations, "getByName" | "named" | "getAt") => {
                first.map_or(Value::Unknown, Value::Configuration)
            }
            (left, "plus") if values.len() == 1 => {
                combine(left, "+=", values.into_iter().next().unwrap_or(Value::Unknown))
            }
            _ => Value::Unknown,
        }
    }

    /// `fileTree(dir: 'libs', include: ['*.jar'])` and `fileTree("libs")`.
    fn file_tree(&mut self, args: &[Arg]) -> Value {
        let (dir, include) = match self.arguments(args) {
            Value::Map(entries) => {
                let get = |key: &str| entries.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
                (
                    get("dir").and_then(|v| self.text(&v)),
                    get("include").map(|v| self.texts(&v)),
                )
            }
            other => (self.text(&other), None),
        };
        let Some(dir) = dir else {
            return Value::Unknown;
        };
        let deep = include
            .as_ref()
            .is_some_and(|i| i.iter().any(|p| p.contains("**")));
        let mut found = Vec::new();
        let mut stack = vec![self.file_path(&dir)];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if deep {
                        stack.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "jar") {
                    found.push(path);
                }
            }
        }
        found.sort();
        Value::Files(found)
    }

    /// A path in a script, relative to the project's folder.
    fn file_path(&self, text: &str) -> PathBuf {
        let path = Path::new(text);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        crate::build::normalize(
            &self.build.projects[self.current]
                .dir
                .join(text.replace('\\', "/")),
        )
    }

    // ---- catalogs that the settings build ---------------------------------------------------

    fn catalog_entry(&mut self, catalog: &str, expr: &Expr) {
        let Expr::Call(callee, args, _) = expr else {
            return;
        };
        // `library("a", "g", "n").versionRef("v")` and the like.
        let (base, version): (&Expr, Option<Option<String>>) = match callee.as_ref() {
            Expr::Member(inner, method)
                if matches!(method.as_str(), "version" | "versionRef" | "withoutVersion") =>
            {
                let value = args.first().map(|a| self.value(&a.value));
                let text = value.and_then(|v| self.text(&v));
                let version = match method.as_str() {
                    "versionRef" => text.and_then(|name| {
                        let versions = &self.build.catalogs.get(catalog)?.versions;
                        versions.get(&alias(&name)).cloned()
                    }),
                    "withoutVersion" => None,
                    _ => text,
                };
                (inner, Some(version))
            }
            _ => (expr, None),
        };
        let Expr::Call(function, args, _) = base else {
            return;
        };
        let Expr::Name(function) = function.as_ref() else {
            return;
        };
        let values: Vec<Value> = args.iter().map(|a| self.value(&a.value)).collect();
        let texts: Vec<Option<String>> = values.iter().map(|v| self.text(v)).collect();
        let entry = self.build.catalogs.entry(catalog.to_owned()).or_default();
        match (function.as_str(), &texts[..]) {
            ("from", _) => {
                let files: Vec<PathBuf> = values
                    .iter()
                    .flat_map(|v| match v {
                        Value::Files(paths) => paths.clone(),
                        _ => Vec::new(),
                    })
                    .collect();
                for file in files {
                    self.build.load_catalog(catalog, &file);
                }
            }
            ("library", [Some(name), Some(notation)]) => {
                if let Some(wanted) = Wanted::parse(notation) {
                    entry.libraries.insert(
                        alias(name),
                        crate::catalog::Library {
                            group: wanted.group,
                            name: wanted.name,
                            version: wanted.version.or(version.flatten()),
                        },
                    );
                }
            }
            ("library", [Some(name), Some(group), Some(artifact)]) => {
                entry.libraries.insert(
                    alias(name),
                    crate::catalog::Library {
                        group: group.clone(),
                        name: artifact.clone(),
                        version: version.flatten(),
                    },
                );
            }
            ("version", [Some(name), Some(value)]) => {
                entry.versions.insert(alias(name), value.clone());
            }
            ("plugin", [Some(name), Some(id)]) => {
                entry.plugins.insert(alias(name), (id.clone(), version.flatten()));
            }
            ("bundle", [Some(name), _]) => {
                let members = values.get(1).map(|v| self.texts(v)).unwrap_or_default();
                let entry = self.build.catalogs.entry(catalog.to_owned()).or_default();
                entry
                    .bundles
                    .insert(alias(name), members.iter().map(|m| alias(m)).collect());
            }
            _ => {}
        }
    }
}

/// `+=`, `<<` and `+` add to lists and texts; `=` replaces.
fn combine(old: Value, op: &str, new: Value) -> Value {
    if op == "=" {
        return new;
    }
    match (old, new) {
        (Value::List(mut items), Value::List(more)) => {
            items.extend(more);
            Value::List(items)
        }
        (Value::List(mut items), one) => {
            items.push(one);
            Value::List(items)
        }
        (Value::Text(a), Value::Text(b)) => Value::Text(a + &b),
        (Value::Map(mut entries), Value::Map(more)) => {
            for (key, value) in more {
                entries.retain(|(k, _)| *k != key);
                entries.push((key, value));
            }
            Value::Map(entries)
        }
        (Value::Unknown | Value::Null, new) if op != "+=" || matches!(new, Value::List(_)) => new,
        _ => Value::Unknown,
    }
}

/// `annotationProcessor`, `configurations.annotationProcessor.get()` and the like.
fn configuration_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Name(name) => Some(name),
        Expr::Member(_, name) => Some(name),
        Expr::Index(_, key) => match key.as_ref() {
            Expr::Text(parts) => match parts.as_slice() {
                [Part::Plain(name)] => Some(name),
                _ => None,
            },
            _ => None,
        },
        Expr::Call(callee, args, _) => match callee.as_ref() {
            Expr::Member(of, method) if matches!(method.as_str(), "get" | "getByName" | "named") => {
                if method == "get" {
                    configuration_name(of)
                } else {
                    configuration_name(&args.first()?.value)
                }
            }
            _ => None,
        },
        Expr::Text(parts) => match parts.as_slice() {
            [Part::Plain(name)] => Some(name),
            _ => None,
        },
        _ => None,
    }
}
