//! An open project: loading it, keeping it up to date, looking things up.

use crate::Shared;
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::files::{Facts, FolderRole, is_excluded_dir};
use crate::git::Repositories;
use crate::index::{Index, nature_of, source_path};
use crate::refactor::changes::Undo;
use crate::refactor::rename::Prepared;
use notify::{RecursiveMode, Watcher};
use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use sampan_java::library::{Archive, Library, Visible};
use sampan_java::types::{Origin, TypeEntry, Types};
use sampan_maven::{
    Artifact, ClasspathKind, Environment, ImportProblem, ModelStore, Reactor, Repository, Resource,
    find_root_poms,
};
use sampan_toolchain::{Jdk, jdk};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use ts_rs::TS;

#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectStatus {
    pub id: u32,
    /// Grows with every change, to tell which one of two is newer.
    pub revision: u32,
    pub name: String,
    pub root: String,
    pub loading: bool,
    /// The branch that was checked out when the project was opened, to show
    /// something before git has answered.
    pub branch: Option<String>,
    pub files: usize,
    pub java_files: usize,
    pub types: usize,
    pub library_types: usize,
    pub modules: usize,
    /// How many of the modules come from Gradle builds.
    pub gradle_modules: usize,
    /// `group:artifact:version` of everything that has to be downloaded.
    pub missing: Vec<String>,
    pub problems: Vec<ImportProblem>,
    /// The Java release the project is written for.
    pub java_release: Option<u32>,
    pub jdk: Option<Jdk>,
    /// Milliseconds spent on files, on Maven and on libraries.
    pub timings: [u32; 3],
}

/// The classes of the JDK and of all dependencies.
#[derive(Default)]
pub struct Classes {
    pub library: Library,
    /// What each module can see, by module id.
    pub visible: Vec<Visible>,
}

/// Everything that is known at one moment. Requests work on a snapshot, so
/// they never wait for an update and never see half of one.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub index: Arc<Index>,
    pub reactor: Arc<Reactor>,
    pub classes: Arc<Classes>,
    pub jdk: Option<Jdk>,
}

impl Snapshot {
    /// What the tree of files shows besides names.
    pub fn facts(&self, path: &Path) -> Facts {
        let unit = self.index.unit(path);
        let declared = unit.and_then(|u| u.types.first());
        let kind = declared.map(|t| t.kind.into());
        let nature = declared.and_then(nature_of);
        let Some(module) = self.reactor.module_of(path) else {
            let has_tests = kind.is_none() && self.reactor.modules.iter().any(|m| m.dir.starts_with(path));
            return Facts {
                kind,
                nature,
                has_tests,
                role: None,
            };
        };
        let is_in = |dirs: &[Resource]| dirs.iter().any(|r| r.dir == path);
        let is_source = |dirs: &[PathBuf]| dirs.iter().any(|d| d == path);
        let role = match () {
            _ if module.dir == path => Some(FolderRole::Module),
            _ if is_source(&module.sources) => Some(FolderRole::Sources),
            _ if is_source(&module.test_sources) => Some(FolderRole::Tests),
            _ if is_in(&module.resources) => Some(FolderRole::Resources),
            _ if is_in(&module.test_resources) => Some(FolderRole::TestResources),
            _ => None,
        };
        let is_java = unit.is_some();
        let has_tests = module.test_sources.iter().any(|tests| {
            path.starts_with(tests) && (is_java || path.is_dir()) || tests.starts_with(path) && tests.is_dir()
        });
        Facts {
            kind,
            nature,
            role,
            has_tests,
        }
    }
}

pub struct Project {
    pub id: u32,
    pub root: PathBuf,
    pub shared: Arc<Shared>,
    state: RwLock<Snapshot>,
    status: Mutex<ProjectStatus>,
    /// Held while Maven is read, so that two changes do not do it at once.
    importing: Mutex<()>,
    pub watcher: Mutex<Option<Box<dyn Watcher + Send>>>,
    closed: std::sync::atomic::AtomicBool,
    pub(crate) history_guard: Mutex<()>,
    pub(crate) activity: crate::activity::Tracker,
    pub builder: Mutex<crate::compile::Builder>,
    /// Files whose lines matter to someone, as they were when last looked at.
    pub noted: Mutex<HashMap<PathBuf, Arc<str>>>,
    pub git: Repositories,
    /// What can be taken back, the latest last.
    pub undos: Mutex<Vec<Undo>>,
    /// What is about to get another name.
    pub renames: Mutex<Option<Prepared>>,
    /// What is known about configuration properties.
    pub config: crate::config::Cache,
    pub(crate) relations: crate::relations::Cache,
    pub databases: Arc<crate::database::Databases>,
}

impl Project {
    /// Returns at once; the project is loaded in the background.
    pub fn open(id: u32, root: &Path, shared: Arc<Shared>) -> Result<Arc<Self>> {
        if !root.is_dir() {
            return Err(HostError::not_found(root.display()));
        }
        let name = root.file_name().map_or_else(
            || root.to_string_lossy().into_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let status = ProjectStatus {
            id,
            name,
            root: root.to_string_lossy().into_owned(),
            loading: true,
            branch: sampan_git::checked_out(root),
            ..Default::default()
        };
        let output = shared
            .dirs
            .cache
            .join("build")
            .join(crate::compile::folder_name(root));
        let project = Arc::new(Project {
            id,
            root: root.to_path_buf(),
            shared,
            state: RwLock::default(),
            status: Mutex::new(status),
            importing: Mutex::default(),
            watcher: Mutex::default(),
            closed: Default::default(),
            activity: Default::default(),
            history_guard: Default::default(),
            builder: Mutex::new(crate::compile::Builder::new(output)),
            noted: Mutex::default(),
            git: Repositories::default(),
            undos: Mutex::default(),
            renames: Mutex::default(),
            config: Default::default(),
            relations: Default::default(),
            databases: Default::default(),
        });
        let background = project.clone();
        std::thread::spawn(move || {
            background.watch();
            let git = background.clone();
            std::thread::spawn(move || git.find_repositories());
            let start = Instant::now();
            let index = Arc::new(Index::scan(&background.root));
            background.state.write().index = index;
            background.find_breakpoints_again();
            background.update_status(|s| s.timings[0] = start.elapsed().as_millis() as u32);
            background.import();
        });
        Ok(project)
    }

    pub fn status(&self) -> ProjectStatus {
        self.status.lock().clone()
    }

    pub fn snapshot(&self) -> Snapshot {
        self.state.read().clone()
    }

    /// Whether the module of a file is built for Java 8 or older, whose
    /// resource bundles are read as Latin-1.
    pub fn old_java_at(&self, path: &Path) -> bool {
        let snapshot = self.snapshot();
        let module = snapshot
            .reactor
            .modules
            .iter()
            .filter(|m| path.starts_with(&m.dir))
            .max_by_key(|m| m.dir.components().count());
        module.is_some_and(|m| {
            m.java
                .release
                .or(m.java.target)
                .or(m.java.source)
                .is_some_and(|n| n <= 8)
        })
    }

    fn update_status(&self, change: impl FnOnce(&mut ProjectStatus)) {
        let snapshot = self.snapshot();
        let status = {
            let mut s = self.status.lock();
            change(&mut s);
            s.revision += 1;
            s.files = snapshot.index.file_count();
            s.java_files = snapshot.index.java_files().count();
            s.types = snapshot.index.types().count();
            s.modules = snapshot.reactor.modules.len();
            s.gradle_modules = snapshot
                .reactor
                .modules
                .iter()
                .filter(|m| m.gradle.is_some())
                .count();
            s.clone()
        };
        self.shared.sink.send(Event::ProjectStatus {
            status: Box::new(status),
        });
    }

    /// Where Gradle keeps its caches.
    pub(crate) fn gradle_home(&self) -> PathBuf {
        if let Some(chosen) = self.shared.settings.lock().gradle.user_home.clone() {
            return chosen;
        }
        let machine = self.shared.machine();
        sampan_gradle::user_home(&machine.home, machine.var("GRADLE_USER_HOME").map(OsStr::new))
    }

    /// The Gradle installations one can choose from, and the version of the
    /// wrapper of the build if it has one.
    pub fn gradle_tools(&self) -> GradleTools {
        let snapshot = self.snapshot();
        let build = snapshot.reactor.modules.iter().find_map(|m| m.gradle.as_ref());
        let build = build.map_or_else(|| self.root.clone(), |g| g.root.clone());
        let has_wrapper = build
            .ancestors()
            .take_while(|dir| dir.starts_with(&self.root))
            .any(|dir| dir.join("gradlew").is_file() || dir.join("gradlew.bat").is_file());
        let chosen = self.shared.settings.lock().project(&self.root).gradle;
        GradleTools {
            wrapper: has_wrapper
                .then(|| sampan_toolchain::gradle::wrapper_version(&build).unwrap_or_default()),
            installations: sampan_toolchain::gradle::locate(self.shared.machine(), chosen.as_deref()),
        }
    }

    /// The local Maven repository, as the settings have it.
    pub(crate) fn maven_repository(&self) -> Repository {
        let maven = self.shared.settings.lock().maven.clone();
        Repository::configured(
            &self.shared.machine().home,
            maven.user_settings.as_deref(),
            maven.local_repository.as_deref(),
        )
    }

    /// Reads the POMs and Gradle builds, picks the JDK and lists the classes
    /// of the libraries.
    pub fn import(&self) {
        let _one_at_a_time = self.importing.lock();
        self.update_status(|s| s.loading = true);
        let start = Instant::now();
        let machine = self.shared.machine();
        let settings = self.shared.settings.lock().project(&self.root);
        let jdks = self.shared.jdks();
        let fixed = settings
            .jdk
            .and_then(|home| jdk::inspect(&home, sampan_toolchain::JdkOrigin::Manual, machine));
        let roots = find_root_poms(&self.root);
        // A folder that Maven also builds is left to Maven.
        let gradle_roots: Vec<PathBuf> = sampan_gradle::find_roots(&self.root)
            .into_iter()
            .filter(|dir| !dir.join("pom.xml").is_file())
            .collect();
        let gradle_home = self.gradle_home();

        // Profiles can depend on the JDK, and the JDK depends on the project,
        // so the POMs are read again if the first guess was wrong.
        let mut jdk = fixed.clone().or_else(|| jdk::choose(&jdks, None).cloned());
        let mut reactor = Reactor::default();
        for _ in 0..2 {
            let version = jdk.as_ref().map_or("17", |j| &j.version);
            let env = || {
                let mut env = Environment::new(
                    version,
                    jdk.as_ref().map(|j| j.home.clone()),
                    machine.home.clone(),
                );
                env.profiles = settings.maven_profiles.clone();
                env
            };
            let mut store = ModelStore::new(self.maven_repository(), env());
            reactor = Reactor::load(&roots, &mut store);
            if !gradle_roots.is_empty() {
                let repository = self.maven_repository().with_gradle(&gradle_home);
                let store = ModelStore::new(repository, env());
                let first = reactor.modules.len();
                let gradle = sampan_gradle::load(&gradle_roots, &store, &gradle_home, first);
                reactor.modules.extend(gradle.modules);
                reactor.problems.extend(gradle.problems);
            }
            let better = fixed
                .clone()
                .or_else(|| jdk::choose(&jdks, java_release(&reactor)).cloned());
            if better.as_ref().map(|j| &j.version) == jdk.as_ref().map(|j| &j.version) {
                break;
            }
            jdk = better;
        }
        let reactor = Arc::new(reactor);
        {
            let mut state = self.state.write();
            state.reactor = reactor.clone();
            state.jdk = jdk.clone();
        }
        self.update_status(|s| {
            s.timings[1] = start.elapsed().as_millis() as u32;
            s.missing = reactor.missing().into_iter().collect();
            s.problems = reactor.problems.clone();
            s.java_release = java_release(&reactor);
            s.jdk = jdk.clone();
        });

        let start = Instant::now();
        let classes = Arc::new(self.list_classes(&reactor, jdk.as_ref()));
        let library_types = classes
            .library
            .archives
            .iter()
            .map(|a| a.type_names().count())
            .sum();
        self.state.write().classes = classes;
        self.update_status(|s| {
            s.timings[2] = start.elapsed().as_millis() as u32;
            s.library_types = library_types;
            s.loading = false;
        });
    }

    fn list_classes(&self, reactor: &Reactor, jdk: Option<&Jdk>) -> Classes {
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut ids: HashMap<PathBuf, u32> = HashMap::new();
        let mut visible: Vec<Visible> = Vec::new();
        for m in &reactor.modules {
            let files = reactor
                .classpath(m.id, ClasspathKind::Test)
                .into_iter()
                .filter_map(|d| match &d.artifact {
                    Artifact::File(path) => Some(path.clone()),
                    _ => None,
                });
            let seen = files.map(|f| {
                *ids.entry(f.clone()).or_insert_with(|| {
                    paths.push(f);
                    paths.len() as u32
                })
            });
            // Position 0 is the JDK.
            visible.push(seen.chain([0]).collect());
        }
        if reactor.modules.is_empty() {
            // Without a build tool, every jar in the project counts.
            let index = self.snapshot().index;
            paths.extend(
                index
                    .files()
                    .filter(|p| p.extension().is_some_and(|x| x == "jar"))
                    .map(|p| p.to_path_buf()),
            );
        }
        let platform = jdk
            .and_then(|j| self.shared.archives.jdk(&j.home))
            .unwrap_or_default();
        let jars: Vec<Arc<Archive>> = paths
            .par_iter()
            .map(|p| self.shared.archives.jar(p).unwrap_or_default())
            .collect();
        Classes {
            library: Library::new([platform].into_iter().chain(jars).collect()),
            visible,
        }
    }

    fn watch(self: &Arc<Self>) {
        let (send, receive) = channel();
        let changed = move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event
                && !event.kind.is_access()
            {
                let _ = send.send(event.paths);
            }
        };
        let start = |mut watcher: Box<dyn Watcher + Send>| {
            watcher.watch(&self.root, RecursiveMode::Recursive)?;
            Ok::<_, notify::Error>(watcher)
        };
        // Some volumes and restricted processes cannot subscribe to native
        // events. Fall back to metadata polling without following links.
        let watcher = notify::recommended_watcher(changed.clone())
            .and_then(|w| start(Box::new(w)))
            .or_else(|_| {
                let config = notify::Config::default()
                    .with_follow_symlinks(false)
                    .with_poll_interval(Duration::from_secs(1));
                start(Box::new(notify::PollWatcher::new(changed, config)?))
            });
        if let Ok(watcher) = watcher {
            let mut active = self.watcher.lock();
            if self.is_closed() {
                return;
            }
            *active = Some(watcher);
            let project = Arc::downgrade(self);
            std::thread::spawn(move || follow_changes(&receive, &project));
        }
    }

    /// Takes in a file saved from the editor at once, so that what is asked
    /// next already knows it: the watcher reports it only after things calm
    /// down. Adding a method to an interface and implementing it in the next
    /// moment is the usual case.
    pub fn saved(&self, path: &Path) {
        if !path.starts_with(&self.root) {
            return;
        }
        let mut state = self.state.write();
        Arc::make_mut(&mut state.index).refresh(&self.root, &[path]);
    }

    pub(crate) fn apply_changes(self: &Arc<Self>, changed: BTreeSet<PathBuf>) {
        self.changed_for_git(&changed);
        let relevant: Vec<PathBuf> = changed
            .into_iter()
            .filter(|p| {
                let mut above = p.ancestors().take_while(|a| *a != self.root);
                p.starts_with(&self.root) && !above.any(is_excluded_dir)
            })
            .collect();
        if relevant.is_empty() {
            return;
        }
        let indexed = {
            let mut state = self.state.write();
            Arc::make_mut(&mut state.index).refresh(&self.root, &relevant)
        };
        self.changed_outside(&relevant);
        self.track_changes(&relevant, &indexed);
        let paths = relevant
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.shared.sink.send(Event::FilesChanged {
            project: self.id,
            paths,
        });
        if relevant.iter().any(|p| is_build_file(p)) {
            let project = self.clone();
            std::thread::spawn(move || project.import());
        } else {
            self.update_status(|_| {});
        }
    }

    pub fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
        self.activity.close(self);
        self.shared.chatgpt.dismiss(self.id, 0);
        *self.watcher.lock() = None;
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn jdk(&self) -> Result<Jdk> {
        self.snapshot()
            .jdk
            .ok_or_else(|| HostError::new(ErrorCode::NoJdk, "no JDK is installed"))
    }
}

/// Collects changes until things calm down: a checkout or an agent at work
/// touches many files at once.
fn follow_changes(receive: &Receiver<Vec<PathBuf>>, project: &Weak<Project>) {
    while let Ok(first) = receive.recv() {
        let mut changed: BTreeSet<PathBuf> = first.into_iter().collect();
        let deadline = Instant::now() + Duration::from_millis(600);
        loop {
            match receive.recv_timeout(Duration::from_millis(80)) {
                Ok(more) => changed.extend(more),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if Instant::now() > deadline {
                break;
            }
        }
        let Some(project) = project.upgrade() else { return };
        project.apply_changes(changed);
    }
}

fn java_release(reactor: &Reactor) -> Option<u32> {
    reactor.modules.iter().filter_map(|m| m.java.version()).max()
}

/// Projects share jars and JDKs, so each one is listed only once.
#[derive(Default)]
pub struct ArchiveCache {
    known: Mutex<HashMap<PathBuf, Listed>>,
}

type Listed = (Option<std::time::SystemTime>, Weak<Archive>);

impl ArchiveCache {
    fn jar(&self, path: &Path) -> Option<Arc<Archive>> {
        self.get(path, Archive::jar)
    }

    fn jdk(&self, home: &Path) -> Option<Arc<Archive>> {
        self.get(home, Archive::jdk)
    }

    fn get(&self, path: &Path, open: impl FnOnce(&Path) -> std::io::Result<Archive>) -> Option<Arc<Archive>> {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if let Some((time, archive)) = self.known.lock().get(path)
            && *time == modified
            && let Some(archive) = archive.upgrade()
        {
            return Some(archive);
        }
        let archive = Arc::new(open(path).ok()?);
        self.known
            .lock()
            .insert(path.to_path_buf(), (modified, Arc::downgrade(&archive)));
        Some(archive)
    }
}

/// The types one file can see.
pub struct View<'a> {
    pub snapshot: &'a Snapshot,
    pub module: Option<usize>,
    /// Declarations in a file that has not been saved.
    pub unsaved: HashMap<String, TypeEntry>,
}

impl<'a> View<'a> {
    pub fn new(snapshot: &'a Snapshot, path: &Path) -> Self {
        let module = snapshot.reactor.module_of(path).map(|m| m.id);
        View {
            snapshot,
            module,
            unsaved: HashMap::new(),
        }
    }

    fn pick<'e>(&self, entries: &'e [TypeEntry]) -> Option<&'e TypeEntry> {
        let distance = |entry: &TypeEntry| {
            let theirs = source_path(entry).and_then(|p| self.snapshot.reactor.module_of(p));
            match (self.module, theirs) {
                (Some(own), Some(m)) if own == m.id => 0,
                (Some(own), Some(m)) => {
                    let deps = &self.snapshot.reactor.modules[own].resolution.dependencies;
                    let uses = |d: &sampan_maven::Dependency| matches!(d.artifact, Artifact::Module { id, .. } if id == m.id);
                    if deps.iter().any(uses) { 1 } else { 2 }
                }
                _ => 2,
            }
        };
        match entries {
            [only] => Some(only),
            several => several.iter().min_by_key(|e| distance(e)),
        }
    }
}

impl Types for View<'_> {
    fn find(&self, canonical: &str) -> Option<TypeEntry> {
        if let Some(entry) = self.unsaved.get(canonical) {
            return Some(entry.clone());
        }
        if let Some(entry) = self.pick(self.snapshot.index.named(canonical)) {
            return Some(entry.clone());
        }
        let classes = &self.snapshot.classes;
        let visible = self.module.and_then(|m| classes.visible.get(m));
        let archive = classes.library.archive_of(canonical, visible)?;
        let origin = Origin::Library {
            archive: Arc::from(archive.path.as_path()),
        };
        Some(TypeEntry {
            decl: archive.load(canonical)?,
            origin,
        })
    }
}

/// Files that say what the modules of the project are.
fn is_build_file(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name == "pom.xml"
        || name.ends_with(".gradle")
        || name.ends_with(".gradle.kts")
        || name == "gradle.properties"
        || name.ends_with(".versions.toml")
}

/// What can run the tasks of a Gradle build.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GradleTools {
    /// The version the wrapper downloads, empty if it is not known. `None`
    /// if the build has no wrapper.
    pub wrapper: Option<String>,
    pub installations: Vec<sampan_toolchain::GradleTool>,
}
