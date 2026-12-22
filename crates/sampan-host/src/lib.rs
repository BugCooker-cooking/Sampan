//! The IDE without a user interface.
//!
//! [`Host::call`] takes a method name and JSON, and everything that happens in
//! between is reported as an [`Event`]. The desktop app and the headless
//! server are thin layers around these two, so the same code can run next to
//! the user interface or on another computer.

pub mod activity;
pub mod breakpoints;
pub mod bundle;
pub mod chatgpt;
pub mod compile;
pub mod complete;
pub mod config;
pub mod configs;
pub mod database;
pub mod debug;
mod desktop;
mod embedded;
pub mod error;
pub mod event;
pub mod files;
pub mod git;
pub mod hierarchy;
mod history;
pub mod index;
pub mod insight;
pub mod lines;
pub mod nav;
pub mod packages;
pub mod project;
pub mod refactor;
pub mod relations;
mod rpc;
pub mod run;
pub mod search;
pub mod settings;
mod spring;
pub mod terminal;
pub mod testing;
mod tomcat;
mod workspace;

pub use error::{ErrorCode, HostError, Result};
pub use event::{Event, EventSink};
pub use rpc::METHODS;
/// Git starts this program once more when it needs a password. Such a process
/// has only one task, and has to end if this returns `true`.
pub use sampan_git::ask::answered;

use crate::compile::{BuildReport, Goal, PartId};
use crate::project::{ArchiveCache, Project};
use crate::settings::Settings;
use parking_lot::{Mutex, RwLock};
use sampan_git::Git;
use sampan_toolchain::{Jdk, Machine, MavenTool, jdk, maven};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

/// Where Sampan keeps its own files.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Dirs {
    pub fn for_user() -> Self {
        let home = || std::env::temp_dir().join("sampan-inline-preview");
        Dirs {
            data: dirs::data_dir().map_or_else(home, |d| d.join("Sampan Inline Preview")),
            cache: dirs::cache_dir().map_or_else(home, |d| d.join("Sampan Inline Preview")),
        }
    }

    fn settings(&self) -> PathBuf {
        self.data.join("settings.json")
    }

    fn maven(&self) -> PathBuf {
        self.data.join("tools/maven")
    }
}

type LibraryTexts = Vec<((PathBuf, String), nav::LibraryText)>;

/// What all projects share.
pub struct Shared {
    chatgpt: chatgpt::Portal,
    pub dirs: Dirs,
    pub sink: Arc<dyn EventSink>,
    pub settings: Mutex<Settings>,
    /// The language of the system, as the user interface sees it.
    spoken: Mutex<String>,
    pub runs: run::Runs,
    pub debugger: debug::Debugger,
    pub terminals: terminal::Terminals,
    pub git_tasks: git::GitTasks,
    archives: ArchiveCache,
    library_texts: Mutex<LibraryTexts>,
    machine: OnceLock<Machine>,
    jdks: RwLock<Option<Vec<Jdk>>>,
    /// With its version, and whether that is too old.
    git: Mutex<Option<(Arc<Git>, String, bool)>>,
    pub(crate) vault: database::Vault,
}

impl Shared {
    pub fn machine(&self) -> &Machine {
        self.machine.get_or_init(|| Machine::current().with_login_shell())
    }

    pub fn jdks(&self) -> Vec<Jdk> {
        if let Some(known) = &*self.jdks.read() {
            return known.clone();
        }
        let found = jdk::discover(self.machine(), &self.settings.lock().jdks);
        *self.jdks.write() = Some(found.clone());
        found
    }

    pub fn change_settings<T>(&self, change: impl FnOnce(&mut Settings) -> T) -> Result<T> {
        let mut settings = self.settings.lock();
        let before = settings.clone();
        let result = change(&mut settings);
        if *settings != before
            && let Err(error) = settings.save(&self.dirs.settings())
        {
            *settings = before;
            return Err(error.into());
        }
        Ok(result)
    }
}

#[derive(Clone)]
pub struct Host {
    shared: Arc<Shared>,
    projects: Arc<RwLock<HashMap<u32, Arc<Project>>>>,
    next: Arc<AtomicU32>,
    desktop_companion: bool,
}

impl Host {
    /// Only the native preview opts in. The HTTP server never launches applications.
    pub fn with_desktop_companion(mut self) -> Self {
        self.desktop_companion = cfg!(target_os = "macos");
        self
    }

    pub fn new(dirs: Dirs, sink: impl EventSink) -> Self {
        let shared = Arc::new(Shared {
            chatgpt: chatgpt::Portal::default(),
            settings: Mutex::new(Settings::load(&dirs.settings())),
            spoken: Mutex::default(),
            dirs,
            sink: Arc::new(sink),
            runs: run::Runs::default(),
            debugger: debug::Debugger::default(),
            terminals: terminal::Terminals::default(),
            git_tasks: git::GitTasks::default(),
            archives: ArchiveCache::default(),
            library_texts: Mutex::default(),
            machine: OnceLock::new(),
            jdks: RwLock::default(),
            git: Mutex::default(),
            vault: database::Vault::default(),
        });
        // Asking the login shell takes a moment; start before it is needed.
        let early = shared.clone();
        std::thread::spawn(move || {
            early.jdks();
        });
        Host {
            shared,
            projects: Arc::default(),
            next: Arc::default(),
            desktop_companion: false,
        }
    }

    pub fn open_project(&self, path: &str) -> Result<Arc<Project>> {
        let root = std::fs::canonicalize(path).map_err(|_| HostError::not_found(path))?;
        let root = plain(root);
        if let Some(open) = self.projects.read().values().find(|p| p.root == root) {
            return Ok(open.clone());
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let project = Project::open(id, &root, self.shared.clone())?;
        self.projects.write().insert(id, project.clone());
        self.change_settings(|s| s.remember(&root))?;
        Ok(project)
    }

    pub fn close_project(&self, id: u32) {
        if let Some(project) = self.projects.write().remove(&id) {
            project.close();
            self.shared.terminals.close_project(id);
            self.shared.debugger.release_all(Some(id));
            self.shared.runs.stop_all(Some(id));
            project.databases.close_all();
        }
    }

    /// Ends all programs that were started. Call it before the app quits.
    pub fn shut_down(&self) {
        self.shared.chatgpt.shutdown();
        self.shared.debugger.release_all(None);
        self.shared.runs.stop_all(None);
        self.shared.git_tasks.cancel_all();
        for project in self.projects.read().values() {
            project.close();
            project.databases.close_all();
        }
        self.shared.terminals.close_all();
    }

    /// Passwords of databases may be kept where the system keeps its own. Only
    /// the app for a person does that: a server or a test leaves no traces.
    pub fn keep_passwords(&self) {
        self.shared.vault.open();
    }

    fn project(&self, id: u32) -> Result<Arc<Project>> {
        self.projects
            .read()
            .get(&id)
            .cloned()
            .ok_or_else(|| HostError::not_found("the project"))
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        self.shared.change_settings(|s| {
            change(s);
            s.clone()
        })
    }
}

impl Project {
    pub fn maven_tools(&self) -> Vec<MavenTool> {
        let chosen = self.shared.settings.lock().project(&self.root).maven;
        maven::locate(
            self.shared.machine(),
            Some(&self.root),
            chosen.as_deref(),
            &self.shared.dirs.maven(),
        )
    }

    /// The language for messages, in the form Java wants it.
    pub(crate) fn language(&self) -> &'static str {
        let mut chosen = self.shared.settings.lock().language.clone();
        if chosen.is_empty() {
            chosen = self.shared.spoken.lock().clone();
        }
        // Programs that are started from the desktop do not know these.
        let system = || {
            ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|v| self.shared.machine().var(v).filter(|l| !l.is_empty()))
        };
        match chosen.as_str() {
            "zh" => "zh",
            "en" => "en",
            _ if system().is_some_and(|l| !l.starts_with("zh") && !l.starts_with('C')) => "en",
            _ => "zh",
        }
    }

    /// The part of the project a file belongs to.
    pub fn part_of(&self, path: &Path) -> Result<PartId> {
        let reactor = self.snapshot().reactor;
        let nowhere = || HostError::invalid("the file does not belong to a module");
        let module = reactor.module_of(path).ok_or_else(nowhere)?;
        Ok((module.id, compile::Part::of(module, path)))
    }

    /// Compiles what has changed and publishes the problems.
    pub fn build(&self, goal: Goal) -> Result<BuildReport> {
        let snapshot = self.snapshot();
        let language = self.language();
        let mut builder = self.builder.lock();
        self.shared.sink.send(Event::Building {
            project: self.id,
            active: true,
        });
        let result = builder.build(&snapshot, goal, language);
        self.shared.debugger.built(self.id, builder.replaced());
        drop(builder);
        self.shared.sink.send(Event::Building {
            project: self.id,
            active: false,
        });
        if let Ok(report) = &result {
            self.shared.sink.send(Event::Problems {
                project: self.id,
                problems: report.problems.clone(),
            });
        }
        result
    }
}

/// Windows returns `\\?\C:\…`, which many programs do not understand.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC") => Path::new(rest).to_path_buf(),
        _ => path,
    }
}
