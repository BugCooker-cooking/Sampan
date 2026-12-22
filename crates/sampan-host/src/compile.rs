//! Compiles the project with the `javac` of the chosen JDK.
//!
//! Only what changed is compiled again, together with the code that depends on
//! it. Main code and tests are separate parts of a module, as they are for
//! Maven. The classes go to a folder of the IDE. Maven's `target` is never
//! touched, so a half-finished edit cannot end up in a release.

use crate::error::{ErrorCode, HostError, Result};
use crate::project::Snapshot;
use sampan_java::classfile::{Footprint, footprint};
use sampan_java::decl::Span;
use sampan_maven::{Artifact, ClasspathKind, Module, Reactor, Resource, Scope};
use sampan_toolchain::Jdk;
use serde::{Deserialize, Serialize};
use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, UNIX_EPOCH};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Problem {
    /// Empty if the problem is not about one file.
    pub path: String,
    pub span: Span,
    pub severity: Severity,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BuildReport {
    /// Whether everything that was asked for is up to date now.
    pub ok: bool,
    /// All problems that are known, also those of code that was not looked at
    /// this time.
    pub problems: Vec<Problem>,
    /// Number of source files that went through the compiler.
    pub compiled: usize,
    pub millis: u32,
}

/// One of the two halves of a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Main,
    Tests,
}

impl Part {
    /// Where a file of this module belongs.
    pub fn of(m: &Module, path: &Path) -> Self {
        let tests = m
            .test_sources
            .iter()
            .chain(m.test_resources.iter().map(|r| &r.dir));
        // With unusual folders, one can be inside the other.
        let depth = |roots: &mut dyn Iterator<Item = &PathBuf>| {
            roots
                .filter(|r| path.starts_with(r))
                .map(|r| r.components().count())
                .max()
        };
        let main = m.sources.iter().chain(m.resources.iter().map(|r| &r.dir));
        if depth(&mut { tests }) > depth(&mut { main }) {
            Part::Tests
        } else {
            Part::Main
        }
    }

    fn sources(self, m: &Module) -> &[PathBuf] {
        match self {
            Part::Main => &m.sources,
            Part::Tests => &m.test_sources,
        }
    }

    fn resources(self, m: &Module) -> &[Resource] {
        match self {
            Part::Main => &m.resources,
            Part::Tests => &m.test_resources,
        }
    }

    /// The class path it is compiled with.
    fn kind(self) -> ClasspathKind {
        match self {
            Part::Main => ClasspathKind::Compile,
            Part::Tests => ClasspathKind::Test,
        }
    }
}

/// A part of one of the modules, by its id.
pub type PartId = (usize, Part);

/// What has to be up to date after a build.
#[derive(Debug, Clone)]
pub enum Goal {
    /// Everything there is.
    Project,
    /// All main code.
    Main,
    /// These parts, with everything they need.
    Parts(Vec<PartId>),
    /// The same, and what a change to this part is most likely to break: the
    /// tests of the module, if they have been compiled before, and everything
    /// that is broken already and may be fine now.
    Check(PartId),
    /// Compile one entry point in a folder without a build descriptor.
    Source { root: PathBuf, path: PathBuf },
}

/// What is known about the last build of a part. Saved next to the classes.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Manifest {
    /// Class path, options and JDK. A change means starting over.
    setup: u64,
    /// Modification time and size of every source that was compiled.
    sources: BTreeMap<PathBuf, (u64, u64)>,
    /// Sources that still have to be compiled because something they use has
    /// changed and the build failed before it was their turn.
    pending: BTreeSet<PathBuf>,
    resources: BTreeSet<PathBuf>,
    /// What the classes of other parts looked like that are used here.
    seen: BTreeMap<String, u64>,
    /// The constants of other parts that may have been copied.
    constants: BTreeMap<String, u64>,
}

#[derive(Default)]
struct Compiled {
    manifest: Manifest,
    /// By binary name.
    classes: HashMap<String, (PathBuf, Footprint)>,
    problems: Vec<Problem>,
    /// When this last looked different from outside, and when it was last
    /// compared with what it uses, according to the clock of the builder.
    changed: u64,
    compared: u64,
}

pub struct Builder {
    output: PathBuf,
    /// By the folder of the module.
    parts: HashMap<(PathBuf, Part), Compiled>,
    /// Counts the changes that others can see.
    clock: u64,
    /// The classes that were replaced by a different version, in the order
    /// this happened, with their files.
    replaced: Vec<(String, PathBuf)>,
}

/// Names of classes whose interface changed, and whether a constant did.
#[derive(Default)]
struct Changes {
    classes: HashSet<String>,
    constants: bool,
}

/// What a part is compiled with.
struct Setup<'a> {
    module: &'a Module,
    jdk: &'a Jdk,
    /// For the messages.
    language: &'a str,
    /// For the classes and everything else that is written.
    dir: PathBuf,
    classpath: Vec<PathBuf>,
    options: Vec<String>,
}

/// A build that is going on.
struct Progress<'a> {
    reactor: &'a Reactor,
    jdk: &'a Jdk,
    language: &'a str,
    /// The stamps of the jars that were looked at.
    jars: HashMap<PathBuf, Option<(u64, u64)>>,
    compiled: usize,
}

/// A readable folder name that is unique for a path.
pub fn folder_name(path: &Path) -> String {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{name}-{:08x}", h.finish() as u32)
}

impl Builder {
    pub fn new(output: PathBuf) -> Self {
        Builder {
            output,
            parts: HashMap::new(),
            clock: 1,
            replaced: Vec::new(),
        }
    }

    /// The classes that were replaced since the list had a certain length.
    pub fn replaced(&self) -> &[(String, PathBuf)] {
        &self.replaced
    }

    /// The lines that have code in a source file, counted from 0. `None` if
    /// the file has changed since it was compiled.
    pub fn code_lines(&mut self, m: &Module, source: &Path) -> Option<BTreeSet<u32>> {
        let part = Part::of(m, source);
        let classes_dir = self.classes_dir(m, part);
        let state = self.part(m, part);
        if state.manifest.sources.get(source) != Some(&stamp(source)?) {
            return None;
        }
        let names = state.classes.iter().filter(|(_, (s, _))| s == source);
        let mut lines = BTreeSet::new();
        for (name, _) in names {
            let bytes = std::fs::read(classes_dir.join(format!("{name}.class"))).ok()?;
            lines.extend(sampan_java::classfile::lines(&bytes).ok()?);
        }
        Some(lines)
    }

    /// What is known about a part, at first from the last time the IDE ran.
    fn part(&mut self, m: &Module, part: Part) -> &mut Compiled {
        let dir = self.dir(m, part);
        self.parts
            .entry((m.dir.clone(), part))
            .or_insert_with(|| Compiled::load(&dir))
    }

    fn dir(&self, m: &Module, part: Part) -> PathBuf {
        let name = folder_name(&m.dir);
        self.output.join(match part {
            Part::Main => name,
            Part::Tests => name + "-tests",
        })
    }

    pub fn classes_dir(&self, m: &Module, part: Part) -> PathBuf {
        self.dir(m, part).join("classes")
    }

    /// Jars and class folders, in the order the class path needs them.
    pub fn classpath(&self, reactor: &Reactor, module: usize, kind: ClasspathKind) -> Vec<PathBuf> {
        let m = &reactor.modules[module];
        let mut out = Vec::new();
        if kind == ClasspathKind::Test {
            out.push(self.classes_dir(m, Part::Tests));
        }
        out.push(self.classes_dir(m, Part::Main));
        for d in reactor.classpath(module, kind) {
            match &d.artifact {
                Artifact::File(path) => out.push(path.clone()),
                Artifact::Module { id, tests } => {
                    out.push(self.classes_dir(&reactor.modules[*id], half(*tests)))
                }
                Artifact::Missing => {}
            }
        }
        out
    }

    /// A plain folder uses the same local jars as the Java index. Give each
    /// entry file its own output so different examples can reuse class names.
    pub(crate) fn source_classpath(&self, snapshot: &Snapshot, path: &Path) -> Vec<PathBuf> {
        let output = self
            .output
            .join("sources")
            .join(folder_name(path))
            .join("classes");
        std::iter::once(output)
            .chain(
                snapshot
                    .index
                    .files()
                    .filter(|p| p.extension().is_some_and(|e| e == "jar"))
                    .map(|p| p.to_path_buf()),
            )
            .collect()
    }

    fn build_source(
        &self,
        snapshot: &Snapshot,
        jdk: &Jdk,
        root: &Path,
        path: &Path,
        language: &str,
    ) -> Result<BuildReport> {
        let start = Instant::now();
        let unit = snapshot
            .index
            .unit(path)
            .ok_or_else(|| HostError::not_found(path.display()))?;
        let classpath = self.source_classpath(snapshot, path);
        let (classes, jars) = classpath.split_first().expect("the output is always first");
        let dir = classes.parent().expect("the output belongs to the cache");
        std::fs::create_dir_all(dir)?;
        // Let javac find only sources referenced by this file. The declared
        // package must agree with the directories before we use a source root.
        let mut source_root = path.parent();
        for name in unit.package.split('.').rev().filter(|name| !name.is_empty()) {
            source_root = source_root
                .filter(|p| p.file_name().is_some_and(|n| n == name))
                .and_then(Path::parent);
        }
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty)?;
        let source_root = source_root.filter(|p| p.starts_with(root)).unwrap_or(&empty);
        let cp = if jars.is_empty() {
            empty.clone().into_os_string()
        } else {
            std::env::join_paths(jars).map_err(|e| HostError::invalid(e.to_string()))?
        };
        let args = vec![
            "-g".into(),
            "-parameters".into(),
            "-proc:none".into(),
            "-encoding".into(),
            crate::files::read(path)?.encoding,
            "-sourcepath".into(),
            source_root.to_string_lossy().into_owned(),
            "-cp".into(),
            cp.to_string_lossy().into_owned(),
        ];
        let output = invoke_javac(jdk, language, dir, root, path, args, &[path.to_path_buf()])?;
        if output.ok {
            if classes.exists() {
                std::fs::remove_dir_all(classes)?;
            }
            std::fs::rename(output.temp.path(), classes)?;
        }
        Ok(BuildReport {
            ok: output.ok,
            problems: output.problems,
            compiled: 1,
            millis: start.elapsed().as_millis() as u32,
        })
    }

    /// All problems that are known.
    pub fn problems(&self, reactor: &Reactor) -> Vec<Problem> {
        let parts = reactor
            .modules
            .iter()
            .flat_map(|m| [(m.dir.clone(), Part::Main), (m.dir.clone(), Part::Tests)]);
        parts
            .filter_map(|p| self.parts.get(&p))
            .flat_map(|p| p.problems.iter().cloned())
            .collect()
    }

    /// Brings the project up to date, as far as the goal demands it.
    pub fn build(&mut self, snapshot: &Snapshot, goal: Goal, language: &str) -> Result<BuildReport> {
        let start = Instant::now();
        let jdk = snapshot
            .jdk
            .as_ref()
            .ok_or_else(|| HostError::new(ErrorCode::NoJdk, "no JDK is installed"))?;
        if let Goal::Source { root, path } = &goal {
            return self.build_source(snapshot, jdk, root, path, language);
        }
        let reactor = &snapshot.reactor;
        let needed = with_dependencies(reactor, self.parts_for(reactor, goal));
        let missing: BTreeSet<String> = needed
            .iter()
            .flat_map(|&(id, part)| {
                let missing = reactor.modules[id].resolution.missing();
                missing.filter(move |d| part == Part::Tests || d.scope != Scope::Test)
            })
            .map(|d| d.coordinates.to_string())
            .collect();
        if !missing.is_empty() {
            let first: Vec<_> = missing.iter().take(3).map(String::as_str).collect();
            let message = format!(
                "{} dependencies are not downloaded: {} …",
                missing.len(),
                first.join(", ")
            );
            return Err(HostError::new(ErrorCode::MissingDependencies, message));
        }

        let mut progress = Progress {
            reactor,
            jdk,
            language,
            jars: HashMap::new(),
            compiled: 0,
        };
        let mut failed: HashSet<PartId> = HashSet::new();
        // Parts are ordered by module, and modules come after what they need.
        for (id, part) in needed {
            if reactor.modules[id].packaging == "pom" {
                continue;
            }
            let uses = uses(reactor, (id, part));
            let is_hopeless = uses.iter().any(|u| failed.contains(u));
            if is_hopeless || !self.build_part(&mut progress, (id, part), &uses)? {
                failed.insert((id, part));
            }
        }
        Ok(BuildReport {
            ok: failed.is_empty(),
            problems: self.problems(reactor),
            compiled: progress.compiled,
            millis: start.elapsed().as_millis() as u32,
        })
    }

    fn parts_for(&mut self, reactor: &Reactor, goal: Goal) -> Vec<PartId> {
        let all = |part: Part| (0..reactor.modules.len()).map(move |id| (id, part));
        match goal {
            Goal::Project => all(Part::Main).chain(all(Part::Tests)).collect(),
            Goal::Main => all(Part::Main).collect(),
            Goal::Parts(parts) => parts,
            Goal::Source { .. } => unreachable!("a standalone source has no module parts"),
            Goal::Check((id, part)) => {
                let mut parts = vec![(id, part)];
                if !self
                    .part(&reactor.modules[id], Part::Tests)
                    .manifest
                    .sources
                    .is_empty()
                {
                    parts.push((id, Part::Tests));
                }
                let is_broken = |(id, part): &PartId| {
                    let state = self.parts.get(&(reactor.modules[*id].dir.clone(), *part));
                    state.is_some_and(|s| !s.problems.is_empty())
                };
                parts.extend(all(Part::Main).chain(all(Part::Tests)).filter(is_broken));
                parts
            }
        }
    }

    /// Returns whether the part is up to date now.
    fn build_part(&mut self, now: &mut Progress, (id, part): PartId, uses: &[PartId]) -> Result<bool> {
        let m = &now.reactor.modules[id];
        let setup = Setup {
            module: m,
            jdk: now.jdk,
            language: now.language,
            dir: self.dir(m, part),
            classpath: self.classpath(now.reactor, id, part.kind()),
            options: options(m, part, now.jdk),
        };
        let key = |&(id, part): &PartId| (now.reactor.modules[id].dir.clone(), part);
        let uses: Vec<_> = uses.iter().map(key).collect();
        let key = key(&(id, part));
        self.part(m, part);
        let mut state = self.parts.remove(&key).unwrap_or_default();
        let result = self.update(&mut state, &setup, part, &uses, now);
        if result.is_ok() {
            self.parts.insert(key, state);
        } else {
            // Nobody knows how far this has come, so it starts over next time.
            let _ = std::fs::remove_dir_all(&setup.dir);
        }
        result
    }

    fn update(
        &mut self,
        state: &mut Compiled,
        setup: &Setup,
        part: Part,
        uses: &[(PathBuf, Part)],
        now: &mut Progress,
    ) -> Result<bool> {
        let m = setup.module;
        let classes_dir = setup.dir.join("classes");
        let sources = find_sources(part.sources(m));
        let resources = part.resources(m);
        if sources.is_empty() && state.manifest.setup == 0 && !resources.iter().any(|r| r.dir.is_dir()) {
            return Ok(true);
        }
        let fingerprint = {
            let mut h = DefaultHasher::new();
            (&setup.classpath, &setup.options, &setup.jdk.home).hash(&mut h);
            (&setup.jdk.version, &m.compiler.processor_path).hash(&mut h);
            // A snapshot can be installed again under the same name.
            for jar in setup.classpath.iter().filter(|p| !p.starts_with(&self.output)) {
                let stamp = now.jars.entry(jar.clone()).or_insert_with(|| stamp(jar));
                stamp.hash(&mut h);
            }
            h.finish()
        };
        let mut is_changed = state.manifest.setup != fingerprint;
        if is_changed {
            let _ = std::fs::remove_dir_all(&setup.dir);
            *state = Compiled {
                changed: state.changed,
                ..Default::default()
            };
            state.manifest.setup = fingerprint;
        }
        std::fs::create_dir_all(&classes_dir)?;

        let mut dirty: BTreeSet<PathBuf> = sources
            .iter()
            .filter(|(p, stamp)| state.manifest.sources.get(*p) != Some(stamp))
            .map(|(p, _)| p.clone())
            .collect();
        dirty.extend(std::mem::take(&mut state.manifest.pending));
        let mut changes = Changes::default();
        let known = state.manifest.sources.keys();
        let gone: Vec<PathBuf> = known.filter(|p| !sources.contains_key(*p)).cloned().collect();
        for source in &gone {
            let classes = state.remove_classes_of(source, &classes_dir);
            changes.classes.extend(classes);
            state.manifest.sources.remove(source);
        }

        let outside = LazyCell::new(|| outside(&self.parts, uses));
        let used = uses.iter().filter_map(|u| self.parts.get(u));
        if used.into_iter().any(|p| p.changed > state.compared) {
            changes.constants = state.has_old_constants(&outside);
            dirty.extend(state.made_for_something_else(&outside));
            is_changed = true;
        }

        let mut done: BTreeSet<PathBuf> = BTreeSet::new();
        let mut ok = true;
        loop {
            if changes.constants {
                dirty.extend(sources.keys().cloned());
            } else {
                let is_affected = |f: &Footprint| f.uses.iter().any(|u| changes.classes.contains(u));
                let affected = state.classes.values().filter(|(_, f)| is_affected(f));
                dirty.extend(affected.map(|(source, _)| source.clone()));
            }
            dirty.retain(|p| sources.contains_key(p));
            let round: Vec<PathBuf> = dirty.difference(&done).cloned().collect();
            if round.is_empty() {
                break;
            }
            let output = run_javac(setup, &round)?;
            now.compiled += round.len();
            // Those that are not about a file have the path of the POM.
            state.problems.retain(|p| {
                let path = Path::new(&p.path);
                path != m.pom && sources.contains_key(path) && !round.iter().any(|r| r == path)
            });
            state.problems.extend(output.problems);
            if !output.ok {
                ok = false;
                state.manifest.pending = dirty.difference(&done).cloned().collect();
                break;
            }
            let replaced = state.adopt(output.temp.path(), &classes_dir, &round, &sources, &mut changes)?;
            self.replaced.extend(replaced);
            done.extend(round);
        }
        state
            .problems
            .retain(|p| !gone.iter().any(|g| g.as_path() == Path::new(&p.path)));
        if ok {
            is_changed |= state.copy_resources(resources, &m.properties, &classes_dir)?;
        }
        if is_changed || !ok || !done.is_empty() || !gone.is_empty() {
            // Whatever was made for something else is done or pending now.
            state.look_at(&outside);
            state.compared = self.clock;
            state.save(&setup.dir)?;
        }
        if changes.constants || !changes.classes.is_empty() {
            self.clock += 1;
            state.changed = self.clock;
        }
        Ok(ok)
    }
}

/// What the classes of other parts look like, by binary name: the hashes of
/// the interface and of the constants.
type Outside<'a> = HashMap<&'a str, (u64, u64)>;

fn outside<'a>(parts: &'a HashMap<(PathBuf, Part), Compiled>, uses: &[(PathBuf, Part)]) -> Outside<'a> {
    let mut found = HashMap::new();
    for (name, (_, f)) in uses.iter().filter_map(|u| parts.get(u)).flat_map(|p| &p.classes) {
        // The first one on the class path counts.
        found
            .entry(name.as_str())
            .or_insert((f.interface_hash, f.constants_hash));
    }
    found
}

fn half(tests: bool) -> Part {
    if tests { Part::Tests } else { Part::Main }
}

/// The parts of the project that a part is compiled with, in the order of the
/// class path.
fn uses(reactor: &Reactor, (id, part): PartId) -> Vec<PartId> {
    let own = (part == Part::Tests).then_some((id, Part::Main));
    let others = reactor.classpath(id, part.kind()).into_iter();
    let others = others.filter_map(|d| match d.artifact {
        Artifact::Module { id, tests } => Some((id, half(tests))),
        _ => None,
    });
    own.into_iter().chain(others).collect()
}

/// Adds everything that is necessary to compile and to run these parts.
fn with_dependencies(reactor: &Reactor, mut open: Vec<PartId>) -> BTreeSet<PartId> {
    let mut found = BTreeSet::new();
    while let Some((id, part)) = open.pop() {
        if !found.insert((id, part)) {
            continue;
        }
        if part == Part::Tests {
            open.push((id, Part::Main));
        }
        let dependencies = reactor.modules[id].resolution.dependencies.iter();
        open.extend(
            dependencies
                .filter(|d| part == Part::Tests || d.scope != Scope::Test)
                .filter_map(|d| match d.artifact {
                    Artifact::Module { id, tests } => Some((id, half(tests))),
                    _ => None,
                }),
        );
    }
    found
}

impl Compiled {
    fn load(dir: &Path) -> Self {
        let manifest: Manifest = std::fs::read(dir.join("manifest.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut state = Compiled {
            manifest,
            changed: 1,
            ..Default::default()
        };
        let classes = dir.join("classes");
        for file in files_below(&classes, "class") {
            let Some(f) = std::fs::read(&file).ok().and_then(|b| footprint(&b).ok()) else {
                continue;
            };
            if let Some(source) = find_source(&f, state.manifest.sources.keys()) {
                state.classes.insert(f.name.clone(), (source, f));
            }
        }
        state
    }

    fn save(&self, dir: &Path) -> Result<()> {
        let json = serde_json::to_vec(&self.manifest).map_err(|e| HostError::invalid(e.to_string()))?;
        Ok(std::fs::write(dir.join("manifest.json"), json)?)
    }

    /// The sources that use classes of other parts which have changed since.
    fn made_for_something_else(&self, outside: &Outside) -> BTreeSet<PathBuf> {
        let is_old = |f: &Footprint| {
            let now = |name: &String| outside.get(name.as_str()).map(|o| o.0);
            f.uses
                .iter()
                .any(|u| now(u) != self.manifest.seen.get(u).copied())
        };
        let old = self.classes.values().filter(|(_, f)| is_old(f));
        old.map(|(source, _)| source.clone()).collect()
    }

    /// Whether a constant has changed that may have been copied.
    fn has_old_constants(&self, outside: &Outside) -> bool {
        let mut known = self.manifest.constants.iter();
        known.any(|(name, hash)| outside.get(name.as_str()).is_none_or(|o| o.1 != *hash))
    }

    /// Notes what the classes of other parts look like.
    fn look_at(&mut self, outside: &Outside) {
        let used = self.classes.values().flat_map(|(_, f)| &f.uses);
        self.manifest.seen = used
            .filter_map(|u| Some((u.clone(), outside.get(u.as_str())?.0)))
            .collect();
        self.manifest.constants = outside
            .iter()
            .filter(|(_, hashes)| hashes.1 != 0)
            .map(|(name, hashes)| ((*name).to_owned(), hashes.1))
            .collect();
    }

    fn remove_classes_of(&mut self, source: &Path, classes_dir: &Path) -> Vec<String> {
        let names: Vec<String> = self
            .classes
            .iter()
            .filter(|(_, (s, _))| s == source)
            .map(|(n, _)| n.clone())
            .collect();
        for name in &names {
            self.classes.remove(name);
            let _ = std::fs::remove_file(classes_dir.join(format!("{name}.class")));
        }
        names
    }

    /// Replaces the classes of the sources that were compiled and notes which
    /// of them look different from outside. Returns those that are different
    /// at all.
    fn adopt(
        &mut self,
        temp: &Path,
        classes_dir: &Path,
        compiled: &[PathBuf],
        stamps: &BTreeMap<PathBuf, (u64, u64)>,
        changes: &mut Changes,
    ) -> Result<Vec<(String, PathBuf)>> {
        let mut replaced = Vec::new();
        let mut old: HashMap<String, Footprint> = HashMap::new();
        for source in compiled {
            let names: Vec<_> = self
                .classes
                .iter()
                .filter(|(_, (s, _))| s == source)
                .map(|(n, _)| n.clone())
                .collect();
            old.extend(
                names
                    .into_iter()
                    .filter_map(|n| self.classes.remove(&n).map(|(_, f)| (n, f))),
            );
        }
        for file in files_below(temp, "class") {
            let bytes = std::fs::read(&file)?;
            let Ok(new) = footprint(&bytes) else {
                continue;
            };
            let target = classes_dir.join(format!("{}.class", new.name));
            if std::fs::read(&target).is_ok_and(|before| before != bytes) {
                replaced.push((new.name.replace('/', "."), target));
            }
            match old.remove(&new.name) {
                Some(before) => {
                    if before.interface_hash != new.interface_hash {
                        changes.classes.insert(new.name.clone());
                    }
                    changes.constants |= before.constants_hash != new.constants_hash;
                }
                // Code that failed to find this class was never compiled, but
                // a new class can also hide another one with the same name.
                None => {
                    changes.classes.insert(new.name.clone());
                }
            }
            let source = find_source(&new, compiled.iter()).unwrap_or_default();
            self.classes.insert(new.name.clone(), (source, new));
        }
        for name in old.into_keys() {
            let _ = std::fs::remove_file(classes_dir.join(format!("{name}.class")));
            changes.classes.insert(name);
        }
        move_tree(temp, classes_dir)?;
        for source in compiled {
            if let Some(stamp) = stamps.get(source) {
                self.manifest.sources.insert(source.clone(), *stamp);
            }
        }
        Ok(replaced)
    }

    /// Returns whether files were added or removed.
    fn copy_resources(
        &mut self,
        resources: &[Resource],
        properties: &HashMap<String, String>,
        classes_dir: &Path,
    ) -> Result<bool> {
        let mut present = BTreeSet::new();
        for r in resources {
            let rules = Patterns::new(&r.includes, &r.excludes);
            for file in files_below(&r.dir, "") {
                let relative = file.strip_prefix(&r.dir).unwrap_or(&file).to_path_buf();
                if !rules.accept(&relative.to_string_lossy().replace('\\', "/")) {
                    continue;
                }
                let target_name = r
                    .target_path
                    .as_ref()
                    .map_or_else(|| relative.clone(), |t| Path::new(t).join(&relative));
                let target = classes_dir.join(&target_name);
                if !present.insert(target_name) {
                    // The first of several resource folders wins.
                    continue;
                }
                copy_resource(&file, &target, r, properties)?;
            }
        }
        for stale in self.manifest.resources.difference(&present) {
            let _ = std::fs::remove_file(classes_dir.join(stale));
        }
        let is_changed = self.manifest.resources != present;
        self.manifest.resources = present;
        Ok(is_changed)
    }
}

fn copy_resource(from: &Path, to: &Path, r: &Resource, properties: &HashMap<String, String>) -> Result<()> {
    let bytes = std::fs::read(from)?;
    let filtered = match std::str::from_utf8(&bytes) {
        Ok(text) if r.filtering => Some(filter(text, properties, r.at_delimiters_only)),
        _ => None,
    };
    let content = filtered.as_ref().map_or(bytes.as_slice(), |t| t.as_bytes());
    if std::fs::read(to).is_ok_and(|old| old == content) {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(std::fs::write(to, content)?)
}

/// Fills in `@name@` and `${name}` the way the resources plugin does. Names
/// that are not known stay as they are.
fn filter(text: &str, properties: &HashMap<String, String>, at_only: bool) -> String {
    let replace = |text: &str, open: &str, close: &str| {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find(open) {
            let body = &rest[start + open.len()..];
            let value = body
                .find(close)
                .filter(|&end| {
                    end > 0
                        && body[..end]
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
                })
                .and_then(|end| Some((end, properties.get(&body[..end])?)));
            out.push_str(&rest[..start]);
            match value {
                Some((end, value)) => {
                    out.push_str(value);
                    rest = &body[end + close.len()..];
                }
                None => {
                    out.push_str(open);
                    rest = body;
                }
            }
        }
        out + rest
    };
    let text = replace(text, "@", "@");
    if at_only { text } else { replace(&text, "${", "}") }
}

pub(crate) struct Patterns {
    includes: Vec<regex::Regex>,
    excludes: Vec<regex::Regex>,
}

impl Patterns {
    pub(crate) fn new(includes: &[String], excludes: &[String]) -> Self {
        let compile = |list: &[String]| {
            list.iter()
                .filter_map(|p| regex::Regex::new(&ant_pattern(p)).ok())
                .collect()
        };
        Patterns {
            includes: compile(includes),
            excludes: compile(excludes),
        }
    }

    pub(crate) fn accept(&self, path: &str) -> bool {
        (self.includes.is_empty() || self.includes.iter().any(|p| p.is_match(path)))
            && !self.excludes.iter().any(|p| p.is_match(path))
    }
}

/// `**/*.xml` as a regular expression.
fn ant_pattern(pattern: &str) -> String {
    let mut pattern = pattern.replace('\\', "/");
    if pattern.ends_with('/') {
        pattern.push_str("**");
    }
    let escaped = regex::escape(&pattern);
    let body = escaped
        .replace(r"\*\*/", "\u{1}")
        .replace(r"\*\*", "\u{2}")
        .replace(r"\*", "[^/]*")
        .replace(r"\?", "[^/]")
        .replace('\u{1}', "(?:.*/)?")
        .replace('\u{2}', ".*");
    format!("^{body}$")
}

fn options(m: &Module, part: Part, jdk: &Jdk) -> Vec<String> {
    let java = match part {
        Part::Main => &m.java,
        Part::Tests => &m.test_java,
    };
    let mut out: Vec<String> = [
        "-g",
        "-parameters",
        "-nowarn",
        "-Xlint:-options",
        "-Xmaxerrs",
        "1000",
        "-implicit:none",
    ]
    .map(str::to_owned)
    .into();
    out.extend(["-encoding".to_owned(), m.compiler.encoding.clone()]);
    let level = |n: u32| if n <= 8 { format!("1.{n}") } else { n.to_string() };
    match (java.release, java.source.or(java.target)) {
        (Some(release), _) if jdk.major >= 9 => out.extend(["--release".to_owned(), release.to_string()]),
        (_, Some(source)) => {
            let target = java.target.unwrap_or(source);
            out.extend([
                "-source".to_owned(),
                level(source),
                "-target".to_owned(),
                level(target),
            ]);
        }
        _ => {}
    }
    // Since JDK 23, processors on the class path have to be asked for.
    if jdk.major >= 23 && m.compiler.processor_path.is_empty() {
        out.push("-proc:full".to_owned());
    }
    let ours = ["-g", "-parameters", "-nowarn", "-Werror"];
    out.extend(
        m.compiler
            .args
            .iter()
            .filter(|a| !ours.contains(&a.as_str()) && !a.starts_with("-Xlint") && !a.is_empty())
            .cloned(),
    );
    out
}

struct JavacOutput {
    ok: bool,
    problems: Vec<Problem>,
    temp: tempfile::TempDir,
}

fn run_javac(setup: &Setup, sources: &[PathBuf]) -> Result<JavacOutput> {
    let (m, dir) = (setup.module, &setup.dir);
    let generated = dir.join("generated");
    let no_sources = dir.join("no-sources");
    std::fs::create_dir_all(&generated)?;
    std::fs::create_dir_all(&no_sources)?;

    let join = |paths: &[PathBuf]| std::env::join_paths(paths).map(|p| p.to_string_lossy().into_owned());
    let bad_path = |e: std::env::JoinPathsError| HostError::invalid(e.to_string());
    let mut args: Vec<String> = setup.options.clone();
    let path = |p: &Path| p.to_string_lossy().into_owned();
    args.extend([
        "-s".into(),
        path(&generated),
        "-sourcepath".into(),
        path(&no_sources),
    ]);
    args.extend(["-cp".into(), join(&setup.classpath).map_err(bad_path)?]);
    if !m.compiler.processor_path.is_empty() {
        args.extend([
            "-processorpath".into(),
            join(&m.compiler.processor_path).map_err(bad_path)?,
        ]);
    }
    invoke_javac(setup.jdk, setup.language, dir, &m.dir, &m.pom, args, sources)
}

fn invoke_javac(
    jdk: &Jdk,
    language: &str,
    dir: &Path,
    cwd: &Path,
    fallback: &Path,
    mut args: Vec<String>,
    sources: &[PathBuf],
) -> Result<JavacOutput> {
    let temp = tempfile::Builder::new().prefix("javac-").tempdir_in(dir)?;
    args.extend(["-d".into(), temp.path().to_string_lossy().into_owned()]);
    args.extend(sources.iter().map(|s| s.to_string_lossy().into_owned()));
    let list = dir.join("javac.args");
    std::fs::write(
        &list,
        args.iter().map(|a| quote(a)).collect::<Vec<_>>().join("\n"),
    )?;

    let mut command = Command::new(jdk.javac());
    command.args([
        &format!("-J-Duser.language={language}"),
        "-J-Dfile.encoding=UTF-8",
        "-J-Dstderr.encoding=UTF-8",
        "-J-Dsun.stderr.encoding=UTF-8",
        "-J-XX:+UseSerialGC",
        "-J-Xshare:auto",
    ]);
    if sources.len() < 1000 {
        // The optimising compiler costs more time than it saves here.
        command.arg("-J-XX:TieredStopAtLevel=1");
    }
    command.arg(format!("@{}", list.display())).current_dir(cwd);
    crate::run::no_window(&mut command);
    let output = command.output()?;
    let text = String::from_utf8_lossy(&output.stderr);
    let mut problems = parse_javac(&text);
    let ok = output.status.success();
    if !ok && !problems.iter().any(|p| p.severity == Severity::Error) {
        // javac itself failed, for example because a processor crashed.
        let message = text.lines().take(12).collect::<Vec<_>>().join("\n");
        problems.push(Problem {
            path: String::new(),
            span: Span::default(),
            severity: Severity::Error,
            message,
        });
    }
    for p in problems.iter_mut().filter(|p| p.path.is_empty()) {
        p.path = fallback.to_string_lossy().into_owned();
    }
    Ok(JavacOutput { ok, problems, temp })
}

/// Argument files treat backslashes and spaces specially.
pub fn quote(arg: &str) -> String {
    format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Reads what javac prints, in English or Chinese.
pub fn parse_javac(output: &str) -> Vec<Problem> {
    let header = regex::Regex::new(r"^(.+\.java):(\d+): (?:(error|错误|warning|警告): )?(.*)$")
        .expect("a valid pattern");
    let general = regex::Regex::new(r"^(error|错误|warning|警告): (.*)$").expect("a valid pattern");
    let summary = regex::Regex::new(r"^\d+ (errors?|warnings?|个错误|个警告)$").expect("a valid pattern");
    let severity = |word: &str| {
        if matches!(word, "warning" | "警告") {
            Severity::Warning
        } else {
            Severity::Error
        }
    };
    let mut problems: Vec<Problem> = Vec::new();
    let mut body: Vec<&str> = Vec::new();

    fn finish(problems: &mut [Problem], body: &mut Vec<&str>) {
        let lines = std::mem::take(body);
        let Some(p) = problems.last_mut() else { return };
        // Details, the line of code, a caret below it, more details.
        let caret = lines.iter().position(|l| l.trim() == "^");
        let code = caret.and_then(|c| c.checked_sub(1));
        if let (Some(caret), Some(code)) = (caret, code) {
            let column = lines[caret]
                .chars()
                .take_while(|c| *c != '^')
                .map(char::len_utf16)
                .sum::<usize>();
            p.span.column = column as u32;
            p.span.end_column = (column + token_length(lines[code], column)) as u32;
        }
        let details = lines
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != caret && Some(*i) != code)
            .map(|(_, l)| l.trim());
        for d in details.filter(|d| !d.is_empty()) {
            p.message.push('\n');
            p.message.push_str(d);
        }
    }

    for line in output.lines() {
        if let Some(c) = header.captures(line) {
            finish(&mut problems, &mut body);
            problems.push(Problem {
                path: c[1].to_owned(),
                span: Span {
                    line: c[2].parse::<u32>().unwrap_or(1).saturating_sub(1),
                    ..Default::default()
                },
                severity: severity(c.get(3).map_or("", |w| w.as_str())),
                message: c[4].to_owned(),
            });
        } else if let Some(c) = general.captures(line) {
            finish(&mut problems, &mut body);
            problems.push(Problem {
                path: String::new(),
                span: Span::default(),
                severity: severity(&c[1]),
                message: c[2].to_owned(),
            });
        } else if summary.is_match(line.trim()) {
            finish(&mut problems, &mut body);
        } else if !problems.is_empty() {
            body.push(line);
        }
    }
    finish(&mut problems, &mut body);
    problems
}

/// javac names a position. This finds out how much to underline there: a word,
/// a string, or the name behind a dot.
fn token_length(line: &str, column: usize) -> usize {
    let rest: Vec<char> = line.chars().skip(column).collect();
    let word = |from: usize| {
        rest[from.min(rest.len())..]
            .iter()
            .take_while(|c| c.is_alphanumeric() || matches!(**c, '_' | '$'))
            .count()
    };
    let count = match rest.first() {
        Some('"') => (1..rest.len())
            .find(|&i| rest[i] == '"' && rest[i - 1] != '\\')
            .map_or(1, |i| i + 1),
        Some('.') => 1 + word(1),
        _ => word(0).max(1),
    };
    rest.iter()
        .take(count)
        .map(|c| c.len_utf16())
        .sum::<usize>()
        .max(1)
}

fn find_sources(roots: &[PathBuf]) -> BTreeMap<PathBuf, (u64, u64)> {
    roots
        .iter()
        .flat_map(|r| files_below(r, "java"))
        // macOS leaves files that start like this on disks that are not its
        // own. Modules are left out because everything is on the class path.
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            !name.starts_with("._") && name != "module-info.java"
        })
        .filter_map(|p| {
            let stamp = stamp(&p)?;
            Some((p, stamp))
        })
        .collect()
}

/// Modification time and size of a file.
fn stamp(file: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(file).ok()?;
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((time.as_nanos() as u64, meta.len()))
}

/// What is needed to compile something apart from the project, as if it were
/// in one of its parts.
pub struct Apart {
    output: PathBuf,
    classpath: Vec<PathBuf>,
    options: Vec<String>,
    module: Module,
    jdk: Jdk,
}

impl Builder {
    pub fn apart(&self, reactor: &Reactor, (id, part): PartId, jdk: &Jdk) -> Apart {
        let m = &reactor.modules[id];
        Apart {
            output: self.output.clone(),
            classpath: self.classpath(reactor, id, part.kind()),
            options: options(m, part, jdk),
            module: m.clone(),
            jdk: jdk.clone(),
        }
    }
}

impl Apart {
    /// Compiles one file and returns the class with this name, or what is
    /// wrong with it.
    pub fn compile(
        &self,
        file_name: &str,
        text: &str,
        class: &str,
        language: &str,
    ) -> Result<std::result::Result<Vec<u8>, Vec<Problem>>> {
        std::fs::create_dir_all(&self.output)?;
        let dir = tempfile::Builder::new()
            .prefix("apart-")
            .tempdir_in(&self.output)?;
        let source = dir.path().join(file_name);
        let encoding = &self.module.compiler.encoding;
        let encoding = encoding_rs::Encoding::for_label(encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8);
        std::fs::write(&source, encoding.encode(text).0)?;
        let setup = Setup {
            module: &self.module,
            jdk: &self.jdk,
            language,
            dir: dir.path().to_path_buf(),
            classpath: self.classpath.clone(),
            options: self.options.clone(),
        };
        let output = run_javac(&setup, &[source])?;
        if !output.ok {
            return Ok(Err(output.problems));
        }
        let class = output
            .temp
            .path()
            .join(class.replace('.', "/"))
            .with_extension("class");
        Ok(Ok(std::fs::read(class)?))
    }
}

/// All files below a folder, or those with an extension.
fn files_below(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if extension.is_empty() || path.extension().is_some_and(|e| e == extension) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The file a class was compiled from. A class knows its package and the name
/// of the file.
fn find_source<'a>(class: &Footprint, mut among: impl Iterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    let file = class.source.as_deref()?;
    let package = class.name.rsplit_once('/').map_or("", |(p, _)| p);
    among
        .find(|s| {
            s.file_name().is_some_and(|n| n == file) && s.parent().is_some_and(|d| d.ends_with(package))
        })
        .cloned()
}

fn move_tree(from: &Path, to: &Path) -> Result<()> {
    for file in files_below(from, "") {
        let target = to.join(file.strip_prefix(from).unwrap_or(&file));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Replaced by renaming: a program that is running keeps the old file.
        std::fs::rename(&file, &target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javac_messages_in_both_languages() {
        let output = "/p/A.java:3: 错误: 找不到符号\n        订单.foo(x);\n           ^\n  符号:   方法 foo(int)\n  位置: 类 A\n\
            C:\\p\\B.java:10: error: incompatible types: String cannot be converted to int\n\tint y = \"s\";\n\t        ^\n\
            warning: [options] bootstrap class path not set\n2 errors\n1 warning\n";
        let found = parse_javac(output);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].message, "找不到符号\n符号:   方法 foo(int)\n位置: 类 A");
        assert_eq!(
            (found[0].span.line, found[0].span.column, found[0].span.end_column),
            (2, 11, 14)
        );
        assert_eq!(token_length("order.pay(1)", 5), 4, "the dot and the name");
        assert_eq!(token_length("a + b", 2), 1);
        assert_eq!(found[1].path, "C:\\p\\B.java");
        assert_eq!(
            (found[1].span.column, found[1].span.end_column),
            (9, 12),
            "the whole string"
        );
        assert_eq!(
            (found[2].severity, found[2].path.as_str()),
            (Severity::Warning, "")
        );
    }

    #[test]
    fn resource_filtering() {
        let p = HashMap::from([("env".to_owned(), "dev".to_owned())]);
        assert_eq!(
            filter("a=@env@ b=${env} c=@other@ d=me@x.com", &p, true),
            "a=dev b=${env} c=@other@ d=me@x.com"
        );
        assert_eq!(
            filter("b=${env} c=${server.port:80}", &p, false),
            "b=dev c=${server.port:80}"
        );
    }

    #[test]
    fn ant_patterns() {
        let accepts = |pattern: &str, path: &str| Patterns::new(&[pattern.to_owned()], &[]).accept(path);
        assert!(accepts("**/*.xml", "a/b/C.xml") && accepts("**/*.xml", "C.xml"));
        assert!(
            accepts("application*.yml", "application-dev.yml")
                && !accepts("application*.yml", "x/application.yml")
        );
        assert!(accepts("mapper/", "mapper/a/B.xml") && !accepts("*.xml", "a/B.xml"));
    }
}
