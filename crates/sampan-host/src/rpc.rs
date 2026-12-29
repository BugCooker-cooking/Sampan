//! The methods of the host, by name.

use crate::breakpoints::Breakpoint;
use crate::bundle::{self, Change};
use crate::compile::Goal;
use crate::configs::RunConfiguration;
use crate::error::{HostError, Result};
use crate::event::Event;
use crate::files::{self, LineEnds, NewEntry};
use crate::git;
use crate::hierarchy::Spot;
use crate::nav::{self, Cursor};
use crate::refactor::code::Selection;
use crate::refactor::rename::ExtraKind;
use crate::run::{GradleRequest, MavenRequest};
use crate::search::{self, SearchScope, TextQuery};
use crate::settings::{
    AgentSettings, EditorSettings, GradleSettings, MavenSettings, ProjectSettings, ProjectTools, Settings,
    UpdateSettings, WaitingSettings,
};
use crate::testing::pair::NewTest;
use crate::testing::{Again, TestRequest};
use crate::{Host, Project};
use sampan_debug::session::ExceptionRule;
use sampan_java::syntax;
use sampan_toolchain::{JdkOrigin, jdk, maven};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

/// Every method `Host::call` knows. The user interface has the same list with
/// types, and a test compares the two.
pub const METHODS: &[&str] = &[
    "app.info",
    "window.new",
    "window.projects",
    "companion.join",
    "companion.projects",
    "companion.list",
    "companion.reviewed",
    "companion.show",
    "settings.get",
    "settings.appearance",
    "settings.palette",
    "settings.plugin",
    "settings.agents",
    "settings.waiting",
    "settings.updates",
    "settings.editor",
    "settings.keymap",
    "settings.templates",
    "java.templates",
    "settings.maven",
    "settings.gradle",
    "settings.forgetRecent",
    "folder.list",
    "jdk.list",
    "jdk.add",
    "jdk.remove",
    "project.open",
    "project.close",
    "project.status",
    "project.resume",
    "project.reload",
    "project.settings",
    "project.configure",
    "fs.list",
    "fs.read",
    "fs.merge",
    "fs.write",
    "fs.create",
    "fs.rename",
    "fs.delete",
    "history.list",
    "history.preview",
    "history.restore",
    "history.clear",
    "search.everywhere",
    "project.graph",
    "search.text",
    "java.definition",
    "java.implementations",
    "java.references",
    "java.hover",
    "java.occurrences",
    "java.signatures",
    "java.excerpts",
    "java.overridden",
    "java.hints",
    "java.family",
    "java.familyOf",
    "java.callable",
    "java.callers",
    "java.impact",
    "java.callees",
    "java.complete",
    "java.outline",
    "java.syntax",
    "java.format",
    "java.imports",
    "java.actions",
    "java.members",
    "java.generate",
    "java.extract",
    "java.inline",
    "java.surround",
    "config.complete",
    "config.problems",
    // An optional Java buffer shadows only the declaration in params.path.
    "spring.inspect",
    "spring.request",
    "bundle.read",
    "bundle.set",
    "bundle.rename",
    "bundle.remove",
    "refactor.inspect",
    "refactor.preview",
    "refactor.apply",
    "refactor.unused",
    "rename.start",
    "rename.plan",
    "rename.apply",
    "changes.undo",
    "library.read",
    "packages.read",
    "packages.change",
    "packages.catalog",
    "maven.modules",
    "maven.tools",
    "maven.install",
    "maven.defaults",
    "maven.profiles",
    "gradle.tools",
    "build.run",
    "run.targets",
    // Main methods, tests and optional Spring endpoints from the same editor revision.
    "run.markers",
    "run.java",
    "run.maven",
    "run.gradle",
    "run.repeatBuild",
    "run.list",
    "run.output",
    "run.input",
    "run.stop",
    "run.forget",
    "run.configurations",
    "run.configure",
    "run.select",
    "run.start",
    "tests.marks",
    "tests.related",
    "tests.run",
    "tests.again",
    "tests.tree",
    "tests.comparison",
    "tests.source",
    "tests.counterpart",
    "tests.create",
    "debug.settings",
    "debug.configure",
    "debug.toggle",
    "debug.change",
    "debug.remove",
    "debug.attach",
    "debug.state",
    "debug.resume",
    "debug.pause",
    "debug.step",
    "debug.runTo",
    "debug.popFrame",
    "debug.swap",
    "debug.threads",
    "debug.frames",
    "debug.locate",
    "debug.variables",
    "debug.children",
    "debug.evaluate",
    "debug.text",
    "debug.assign",
    "debug.hover",
    "debug.inline",
    "debug.complete",
    "git.state",
    "git.refresh",
    "git.init",
    "git.clone",
    "git.act",
    "git.cancel",
    "git.answer",
    "git.ignore",
    "git.draft",
    "git.text",
    "git.refs",
    "git.log",
    "git.details",
    "git.between",
    "git.outgoing",
    "git.stashes",
    "git.stashed",
    "git.blame",
    "database.list",
    "database.address",
    "database.driver",
    "database.download",
    "database.test",
    "database.save",
    "database.remove",
    "database.showHidden",
    "database.connect",
    "database.disconnect",
    "database.schemas",
    "database.showSchemas",
    "database.tables",
    "database.table",
    "database.definition",
    "database.template",
    "database.condition",
    "database.rows",
    "database.count",
    "database.value",
    "database.edit",
    "database.statements",
    "database.format",
    "database.execute",
    "database.cancel",
    "database.transaction",
    "database.release",
    "database.complete",
    "database.meaning",
    "database.consoles",
    "database.openConsole",
    "database.renameConsole",
    "database.deleteConsole",
    "database.target",
    "database.sendTo",
    "database.export",
    "database.cancelExport",
    "database.copy",
    "database.entityDefaults",
    "database.entity",
    "database.entityFiles",
    "database.createEntityFiles",
    "mapper.tables",
    "mapper.complete",
    "mapper.meaning",
    "mapper.inspect",
    "mapper.preview",
    "activity.clients",
    "activity.desktopApps",
    "activity.chooseDesktop",
    "activity.openDesktop",
    "activity.localChat", // Includes cover/check for dialogs over an existing desktop lease.
    "activity.start",
    "activity.status",
    "activity.reviewed",
    "activity.decide",
    "activity.lines",
    "activity.impact",
    "activity.diff",
    "activity.share",
    "activity.stop",
    "activity.clear",
    "terminal.open",
    "terminal.write",
    // A resize in flight may arrive after a PTY has exited.
    "terminal.resize",
    "terminal.close",
];

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppInfo {
    pub version: String,
    pub os: String,
    pub home: String,
    /// Memory of this process, in bytes.
    #[ts(type = "number")]
    pub memory: u64,
}

/// A module as the Maven panel shows it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModuleView {
    pub id: usize,
    pub aggregator: Option<usize>,
    pub name: String,
    pub coordinates: String,
    pub packaging: String,
    pub pom: String,
    pub java_release: Option<u32>,
    /// The dependency tree from the top, with the depth of each entry.
    pub dependencies: Vec<DependencyView>,
    /// The path of the Gradle project, such as `:core`, if it is one.
    pub gradle: Option<String>,
    /// The tasks of a Gradle project that the panel offers.
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DependencyView {
    pub name: String,
    pub version: String,
    pub scope: sampan_maven::Scope,
    pub depth: u32,
    pub missing: bool,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SaveFile {
    pub path: String,
    pub text: String,
    pub encoding: String,
    #[serde(default)]
    pub line_ends: LineEnds,
    /// The version that was read, or `None` to overwrite.
    pub expected: Option<String>,
    /// The breakpoints of this file that are still there, and their lines.
    #[serde(default)]
    pub breakpoints: Option<Vec<(u32, u32)>>,
    // Restore a deleted file only if the path is still free.
    #[serde(default)]
    pub create_only: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceLine {
    path: PathBuf,
    library_type: Option<String>,
    /// Counted from 0.
    line: u32,
}

impl Project {
    /// Only archives that are on the class path can be read.
    fn check_archive(&self, archive: &Path) -> Result<()> {
        let classes = self.snapshot().classes;
        if classes.library.archives.iter().any(|a| a.path == archive) {
            return Ok(());
        }
        Err(HostError::not_found(archive.display()))
    }
}

pub(crate) fn parse<T: DeserializeOwned>(params: &Value) -> Result<T> {
    T::deserialize(params).map_err(|e| HostError::invalid(format!("bad parameters: {e}")))
}

pub(crate) fn field<T: DeserializeOwned>(params: &Value, name: &str) -> Result<T> {
    parse(params.get(name).unwrap_or(&Value::Null))
        .map_err(|e| HostError::invalid(format!("{name}: {}", e.message)))
}

pub(crate) fn reply<T: Serialize>(value: T) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| HostError::invalid(e.to_string()))
}

impl Host {
    /// Runs a method. It may take a while, so call it on a thread that is
    /// allowed to block.
    pub fn call(&self, method: &str, params: &Value) -> Result<Value> {
        self.call_in(method, params, None)
    }

    pub(crate) fn call_in(
        &self,
        method: &str,
        params: &Value,
        window: Option<&crate::windows::WindowCall<'_>>,
    ) -> Result<Value> {
        let shared = &self.shared;
        let desktop = || window.ok_or_else(|| HostError::invalid("desktop window unavailable"));
        let projects = || match window {
            Some(w) => w.projects(),
            None => self.projects.read().values().cloned().collect(),
        };
        let project = || self.project(field(params, "project")?);
        let companion = || {
            desktop()?;
            project()?
                .activity
                .companion(field(params, "session")?, field(params, "target")?)
        };
        let path = || -> Result<(Arc<Project>, PathBuf)> {
            let project = project()?;
            let path = files::resolve(&project.root, &field::<String>(params, "path")?)?;
            Ok((project, path))
        };
        // Library files have no path in the project, so only others are checked.
        let cursor = || -> Result<(Arc<Project>, Cursor)> {
            let (project, at) = (project()?, parse::<Cursor>(params)?);
            if at.library_type.is_none() {
                files::resolve(&project.root, &at.path)?;
            }
            Ok((project, at))
        };
        let spot = || -> Result<(Arc<Project>, Spot)> {
            let (project, at) = (project()?, parse::<Spot>(params)?);
            match at.library_type {
                Some(_) => project.check_archive(Path::new(&at.path))?,
                None => drop(files::resolve(&project.root, &at.path)?),
            }
            Ok((project, at))
        };
        // Code in an editor, which belongs to a file of the project.
        let selection = || -> Result<(Arc<Project>, Selection)> {
            let (project, at) = (project()?, parse::<Selection>(params)?);
            files::resolve(&project.root, &at.path)?;
            Ok((project, at))
        };
        let program = || shared.debugger.get(field(params, "run")?);
        let repository = || -> Result<_> {
            let project = project()?;
            let repo = project.repository(&field::<String>(params, "repo")?)?;
            Ok((project, repo))
        };
        // A line of a file. Those of libraries are in archives, whose text is
        // only looked up among the archives of the project.
        let source = || -> Result<(Arc<Project>, SourceLine)> {
            let (project, at) = (project()?, parse::<SourceLine>(params)?);
            match at.library_type {
                Some(_) => project.check_archive(&at.path)?,
                None => drop(files::resolve(&project.root, &at.path.to_string_lossy())?),
            }
            Ok((project, at))
        };
        match method {
            "window.new" => reply(desktop()?.new_window()?),
            "window.projects" => reply(desktop()?.other_roots()),
            "companion.join" => reply(project()?.activity.join(
                field(params, "session")?,
                field(params, "roots")?,
                desktop()?.projects(),
            )?),
            "companion.projects" => {
                desktop()?;
                reply(
                    project()?
                        .activity
                        .companions(field(params, "session")?, field(params, "known")?)?,
                )
            }
            "companion.list" => {
                let target = companion()?.project;
                let dir = files::resolve(&target.root, &field::<String>(params, "path")?)?;
                let snapshot = target.snapshot();
                reply(files::list(&dir, |p| snapshot.facts(p))?)
            }
            "companion.reviewed" => reply(companion()?.reviewed(
                field(params, "path")?,
                field(params, "revision")?,
                field(params, "reviewed")?,
            )?),
            "companion.show" => {
                let tab = companion()?;
                tab.show(field(params, "destination")?)?;
                reply(desktop()?.focus_project(tab.project.id)?)
            }
            "app.info" => reply(AppInfo {
                version: env!("CARGO_PKG_VERSION").to_owned(),
                os: std::env::consts::OS.to_owned(),
                home: shared.machine().home.to_string_lossy().into_owned(),
                memory: own_memory(),
            }),
            "settings.get" => {
                if let Some(language) = field::<Option<String>>(params, "system")? {
                    *shared.spoken.lock() = language;
                }
                reply(shared.settings.lock().clone())
            }
            "settings.appearance" => {
                let (theme, language) = (
                    field::<String>(params, "theme")?,
                    field::<String>(params, "language")?,
                );
                let settings: Settings = self.change_settings(|s| {
                    s.theme = theme;
                    s.language = language;
                })?;
                reply(settings)
            }
            "settings.palette" => {
                let mode = field::<String>(params, "mode")?;
                let palette = field::<crate::settings::Palette>(params, "palette")?;
                if !matches!(mode.as_str(), "light" | "dark") || !palette.is_valid() {
                    return Err(HostError::invalid("invalid colour scheme"));
                }
                reply(self.change_settings(|s| match mode.as_str() {
                    "light" => s.palettes.light = palette,
                    _ => s.palettes.dark = palette,
                })?)
            }
            "settings.plugin" => {
                let plugin = field::<crate::settings::Plugin>(params, "plugin")?;
                let enabled = field::<bool>(params, "enabled")?;
                let settings = self.change_settings(|settings| {
                    settings.disabled_plugins.retain(|p| *p != plugin);
                    if !enabled {
                        settings.disabled_plugins.push(plugin);
                    }
                })?;
                if !enabled && plugin == crate::settings::Plugin::Activity {
                    for project in projects() {
                        project.clear_activity(None)?;
                    }
                }
                reply(settings)
            }
            "settings.agents" => {
                let agents = field::<AgentSettings>(params, "agents")?;
                let clear = !agents.keep_review && shared.settings.lock().agents.keep_review;
                let settings = self.change_settings(|s| s.agents = agents)?;
                if clear {
                    crate::activity::clear_archives(&shared.dirs.data)?;
                }
                reply(settings)
            }
            "settings.waiting" => {
                let waiting = field::<WaitingSettings>(params, "waiting")?;
                reply(self.change_settings(|s| s.waiting = waiting)?)
            }
            "settings.updates" => {
                let updates = field::<UpdateSettings>(params, "updates")?;
                if updates.skipped.len() > 64 {
                    return Err(HostError::invalid("invalid version"));
                }
                reply(self.change_settings(|s| s.updates = updates)?)
            }
            "java.templates" => reply(crate::complete::templates::built_in()),
            "settings.templates" => {
                let templates = field::<Vec<crate::complete::templates::LiveTemplate>>(params, "templates")?;
                crate::complete::templates::validate(&templates)?;
                reply(self.change_settings(|s| s.templates = templates)?)
            }
            "settings.keymap" => {
                let bindings = field::<std::collections::BTreeMap<String, String>>(params, "keymap")?;
                if bindings.len() > 512
                    || bindings.iter().any(|(id, b)| {
                        id.is_empty()
                            || id.len() > 100
                            || b.len() > 128
                            || !id
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                            || !b.bytes().all(|c| c.is_ascii_alphanumeric() || b"+ ".contains(&c))
                    })
                {
                    return Err(HostError::invalid("invalid key binding"));
                }
                reply(self.change_settings(|s| s.keymap = bindings)?)
            }
            "settings.editor" => {
                let editor = field::<EditorSettings>(params, "editor")?.cleaned();
                reply(self.change_settings(|s| s.editor = editor)?)
            }
            "settings.maven" => {
                let maven = field::<MavenSettings>(params, "maven")?.cleaned();
                let before = shared.settings.lock().maven.clone();
                let read_by_import = (&maven.user_settings, &maven.local_repository);
                let changed = read_by_import != (&before.user_settings, &before.local_repository);
                let settings = self.change_settings(|s| s.maven = maven)?;
                if changed {
                    Self::import_all(projects());
                }
                reply(settings)
            }
            "settings.gradle" => {
                let gradle = field::<GradleSettings>(params, "gradle")?.cleaned();
                let changed = shared.settings.lock().gradle.user_home != gradle.user_home;
                let settings = self.change_settings(|s| s.gradle = gradle)?;
                if changed {
                    Self::import_all(projects());
                }
                reply(settings)
            }
            "settings.forgetRecent" => {
                let path: PathBuf = field(params, "path")?;
                reply(self.change_settings(|s| s.recent.retain(|p| *p != path))?)
            }
            // Only names of folders: this is how a project is chosen when
            // there is no native dialog.
            "folder.list" => {
                let dir: PathBuf = field(params, "path")?;
                let folders = files::list(&dir, |_| files::Facts::default())?
                    .into_iter()
                    .filter(|e| e.is_dir && !e.name.starts_with('.'));
                reply(folders.collect::<Vec<_>>())
            }
            "jdk.list" => {
                if field::<Option<bool>>(params, "refresh")?.unwrap_or(false) {
                    *shared.jdks.write() = None;
                }
                reply(shared.jdks())
            }
            "jdk.add" => {
                let home: PathBuf = field(params, "home")?;
                let found = jdk::inspect(&home, JdkOrigin::Manual, shared.machine())
                    .ok_or_else(|| HostError::invalid(format!("there is no JDK in {}", home.display())))?;
                self.change_settings(|s| {
                    if !s.jdks.contains(&found.home) {
                        s.jdks.push(found.home.clone());
                    }
                })?;
                *shared.jdks.write() = None;
                reply(found)
            }
            // Only one that was added: the others are found again.
            "jdk.remove" => {
                let home: PathBuf = field(params, "home")?;
                self.change_settings(|s| s.jdks.retain(|p| *p != home))?;
                *shared.jdks.write() = None;
                reply(shared.jdks())
            }
            "project.open" => {
                let path = field::<String>(params, "path")?;
                match window {
                    Some(w) => reply(w.open(&path)?),
                    None => reply(self.open_project(&path)?.status()),
                }
            }
            "project.close" => {
                let id = field(params, "project")?;
                if let Some(w) = window {
                    w.close(id)?;
                } else {
                    self.close_project(id);
                }
                reply(())
            }
            "project.status" => reply(project()?.status()),
            "project.resume" => reply(project()?.resume_files(field(params, "paths")?)),
            "project.reload" => {
                let project = project()?;
                std::thread::spawn(move || project.import());
                reply(())
            }
            "project.settings" => reply(shared.settings.lock().project(&project()?.root)),
            "project.configure" => {
                let project = project()?;
                let tools = parse::<ProjectTools>(params)?;
                self.change_project(&project, |s| tools.apply(s))?;
                std::thread::spawn(move || project.import());
                reply(())
            }

            "fs.list" => {
                let (project, dir) = path()?;
                let snapshot = project.snapshot();
                reply(files::list(&dir, |p| snapshot.facts(p))?)
            }
            "fs.read" => {
                let path = project()?.editable(&field::<String>(params, "path")?)?;
                reply(files::read(&path)?)
            }
            "fs.merge" => reply(crate::lines::merge(
                &field::<String>(params, "base")?,
                &field::<String>(params, "mine")?,
                &field::<String>(params, "disk")?,
            )),
            "fs.write" => {
                let project = project()?;
                let save: SaveFile = parse(params)?;
                let path = project.editable(&save.path)?;
                let expected = save.expected.as_deref();
                let write = || {
                    if save.create_only {
                        files::restore(&path, &save.text, &save.encoding, save.line_ends)
                    } else {
                        files::write(&path, &save.text, &save.encoding, save.line_ends, expected)
                    }
                };
                let written = project.while_writing(
                    &path,
                    &save.text,
                    (&save.encoding, save.line_ends),
                    save.breakpoints.as_deref(),
                    write,
                )?;
                project.saved(&path);
                reply(written)
            }
            "fs.create" => {
                let (project, path) = path()?;
                let text = field::<Option<String>>(params, "text")?.unwrap_or_default();
                let kind = field::<NewEntry>(params, "what")?;
                files::create(&path, kind, &text)?;
                if kind == NewEntry::File {
                    project.track_written(&path, &text, ("UTF-8", files::LineEnds::Lf));
                }
                reply(())
            }
            "fs.rename" => {
                let (project, from) = path()?;
                let to = files::resolve(&project.root, &field::<String>(params, "to")?)?;
                files::rename(&from, &to)?;
                project.moved(&from, Some(&to));
                reply(())
            }
            "fs.delete" => {
                let (project, path) = path()?;
                if path == project.root {
                    return Err(HostError::invalid(
                        "the project folder itself cannot be deleted here",
                    ));
                }
                project.with_history(&path, true, || files::delete(&path))?;
                project.moved(&path, None);
                reply(())
            }

            "history.list" => reply(project()?.history()?),
            "history.preview" => reply(project()?.history_preview(&field::<String>(params, "id")?)?),
            "history.restore" => reply(project()?.restore_history(
                &field::<String>(params, "id")?,
                field::<Option<String>>(params, "version")?.as_deref(),
            )?),
            "history.clear" => {
                if !field::<bool>(params, "confirmed")? {
                    return Err(HostError::invalid("confirmation required"));
                }
                reply(project()?.clear_history()?)
            }

            "search.everywhere" => {
                let project = project()?;
                let s = project.snapshot();
                let (query, scope) = (
                    field::<String>(params, "query")?,
                    field::<SearchScope>(params, "scope")?,
                );
                let limit = if scope == SearchScope::All { 12 } else { 60 };
                let include = field::<Option<bool>>(params, "includeLibraries")?.unwrap_or(true);
                let empty = crate::project::Classes::default();
                reply(search::everywhere(
                    &project.root,
                    &s.index,
                    if include { &s.classes } else { &empty },
                    &query,
                    scope,
                    limit,
                ))
            }
            "project.graph" => reply(project()?.class_graph()),
            "search.text" => {
                let project = project()?;
                reply(search::in_files(
                    &project.root,
                    &project.snapshot().index,
                    &parse::<TextQuery>(params)?,
                )?)
            }

            "java.definition" => cursor().and_then(|(p, at)| reply(p.definition(&at))),
            "java.implementations" => cursor().and_then(|(p, at)| reply(p.implementations(&at))),
            "java.references" => cursor().and_then(|(p, at)| reply(p.references(&at)?)),
            "java.hover" => cursor().and_then(|(p, at)| reply(p.hover(&at))),
            "java.occurrences" => cursor().and_then(|(p, at)| reply(p.occurrences(&at))),
            "java.signatures" => cursor().and_then(|(p, at)| reply(p.signatures(&at))),
            "java.excerpts" => {
                let (project, at) = cursor()?;
                reply(project.excerpts(&at, field(params, "implementations")?))
            }
            "java.overridden" => cursor().and_then(|(p, at)| reply(p.overridden(&at))),
            "java.hints" => cursor().and_then(|(p, at)| reply(p.hints(&at))),
            "java.family" => cursor().and_then(|(p, at)| reply(p.family(&at)?)),
            "java.familyOf" => spot().and_then(|(p, at)| reply(p.family_of(&at)?)),
            "java.callable" => cursor().and_then(|(p, at)| reply(p.callable(&at)?)),
            "java.callers" => spot().and_then(|(p, at)| reply(p.callers(&at)?)),
            "java.impact" => {
                spot().and_then(|(p, at)| reply(p.impact(&at, &field::<String>(params, "title")?)))
            }
            "java.callees" => spot().and_then(|(p, at)| reply(p.callees(&at)?)),
            "java.complete" => cursor().and_then(|(p, at)| reply(p.complete(&at))),
            "config.complete" => cursor().and_then(|(p, at)| reply(p.config_complete(&at))),
            "config.problems" => cursor().and_then(|(p, at)| reply(p.config_problems(&at))),
            "spring.inspect" => reply(project()?.spring_inspect(parse(params)?)?),
            "spring.request" => reply(project()?.spring_request(field(params, "request")?)?),
            "bundle.read" => {
                let (project, path) = path()?;
                reply(bundle::read(&path, project.old_java_at(&path))?)
            }
            "bundle.set" => {
                let (project, path) = path()?;
                let (key, locale): (String, String) = (field(params, "key")?, field(params, "locale")?);
                let value: Option<String> = field(params, "value")?;
                let change = Change::Set {
                    key: &key,
                    locale: &locale,
                    value: value.as_deref(),
                };
                reply(bundle::change(&path, change, project.old_java_at(&path))?)
            }
            "bundle.rename" => {
                let (project, path) = path()?;
                let (from, to): (String, String) = (field(params, "key")?, field(params, "to")?);
                let change = Change::Rename { from: &from, to: &to };
                reply(bundle::change(&path, change, project.old_java_at(&path))?)
            }
            "bundle.remove" => {
                let (project, path) = path()?;
                let key: String = field(params, "key")?;
                reply(bundle::change(
                    &path,
                    Change::Remove { key: &key },
                    project.old_java_at(&path),
                )?)
            }
            "java.outline" => reply(nav::outline(&field::<String>(params, "text")?)),
            "java.syntax" => {
                let text: String = field(params, "text")?;
                reply(syntax::issues(&text, &syntax::parse(&text), 20))
            }
            "java.format" => selection().and_then(|(p, at)| reply(p.format(&at)?)),
            "java.imports" => selection().and_then(|(p, at)| reply(p.organize_imports(&at)?)),
            "java.actions" => selection().and_then(|(p, at)| reply(p.actions(&at))),
            "java.members" => selection().and_then(|(p, at)| reply(p.class_members(&at)?)),
            "java.generate" => {
                let (project, at) = selection()?;
                let chosen: Vec<String> = field(params, "chosen")?;
                reply(project.generate(&at, field(params, "what")?, &chosen)?)
            }
            "java.extract" => {
                let (project, at) = selection()?;
                reply(project.extract(&at, field(params, "what")?, field(params, "all")?)?)
            }
            "java.inline" => selection().and_then(|(p, at)| reply(p.inline(&at)?)),
            "java.surround" => {
                let (project, at) = selection()?;
                reply(project.surround(&at, field(params, "with")?)?)
            }
            "refactor.inspect" => cursor().and_then(|(p, at)| reply(p.inspect_refactor(&at)?)),
            "refactor.preview" => {
                let (p, at) = cursor()?;
                reply(p.preview_refactor(&at, field(params, "request")?)?)
            }
            "refactor.apply" => {
                let (p, at) = cursor()?;
                reply(p.apply_refactor(&at, field(params, "request")?, &field::<String>(params, "token")?)?)
            }
            "refactor.unused" => {
                reply(project()?.unused_members(field::<Option<String>>(params, "path")?.as_deref())?)
            }
            "rename.start" => cursor().and_then(|(p, at)| reply(p.start_rename(&at)?)),
            "rename.plan" | "rename.apply" => {
                let (project, id) = (project()?, field(params, "id")?);
                let name: String = field(params, "name")?;
                let extras: Vec<ExtraKind> = field(params, "extras")?;
                if method == "rename.plan" {
                    reply(project.plan_rename(id, &name, &extras)?)
                } else {
                    reply(project.rename(id, &name, &extras)?)
                }
            }
            "changes.undo" => reply(project()?.take_back(field(params, "undo")?)?),
            "library.read" => {
                let project = project()?;
                let (archive, name) = (
                    field::<PathBuf>(params, "archive")?,
                    field::<String>(params, "type")?,
                );
                project.check_archive(&archive)?;
                reply(project.library_text(&archive, &name))
            }

            "packages.read" => reply(crate::packages::read(&path()?.1)?),
            "packages.change" => reply(crate::packages::change(&path()?.1, parse(params)?)?),
            "packages.catalog" => reply(project()?.package_catalog()),
            "maven.modules" => project().and_then(|p| reply(module_views(&p))),
            "maven.tools" => reply(project()?.maven_tools()),
            "maven.install" => {
                let report = |received, total| shared.sink.send(Event::Download { received, total });
                let tool = maven::install(&shared.dirs.maven(), &report);
                reply(tool.map_err(|e| HostError::invalid(e.to_string()))?)
            }
            // What is used when nothing is chosen.
            "maven.defaults" => {
                let chosen = field::<Option<PathBuf>>(params, "userSettings")?;
                let home = &shared.machine().home;
                let repository = sampan_maven::Repository::configured(home, chosen.as_deref(), None);
                reply(MavenDefaults {
                    user_settings: home
                        .join(".m2")
                        .join("settings.xml")
                        .to_string_lossy()
                        .into_owned(),
                    local_repository: repository.root.to_string_lossy().into_owned(),
                })
            }
            "maven.profiles" => reply(project()?.snapshot().reactor.profiles.clone()),
            "gradle.tools" => reply(project()?.gradle_tools()),
            "build.run" => {
                let project = project()?;
                let goal = match field::<Option<String>>(params, "path")? {
                    Some(path) => Goal::Check(project.part_of(Path::new(&path))?),
                    None => Goal::Project,
                };
                reply(project.build(goal)?)
            }

            "run.targets" => reply(project()?.run_targets()),
            "run.markers" => {
                let (project, path) = path()?;
                reply(project.run_markers(&path, field(params, "text")?))
            }
            "run.java" => {
                let debug = field::<Option<bool>>(params, "debug")?.unwrap_or(false);
                reply(project()?.run_java(&field::<String>(params, "mainClass")?, debug)?)
            }
            "run.maven" => reply(project()?.run_maven(&parse::<MavenRequest>(params)?)?),
            "run.gradle" => reply(project()?.run_gradle(&parse::<GradleRequest>(params)?)?),
            "run.repeatBuild" => reply(project()?.repeat_build(field(params, "run")?)?),
            "run.list" => reply(shared.runs.list(field(params, "project")?)),
            "run.output" => {
                let node = field::<Option<u32>>(params, "node")?.unwrap_or(0);
                reply(shared.runs.output(field(params, "run")?, node)?)
            }
            "run.input" => reply(
                shared
                    .runs
                    .input(field(params, "run")?, &field::<String>(params, "text")?)?,
            ),
            "run.stop" => reply(shared.runs.stop(field(params, "run")?, shared)?),
            "run.forget" => {
                shared.runs.forget(field(params, "run")?);
                reply(())
            }
            "run.configurations" => reply(project()?.configurations()),
            "run.configure" => {
                let project = project()?;
                let (list, selected) = (
                    field::<Vec<RunConfiguration>>(params, "list")?,
                    field::<Option<String>>(params, "selected")?,
                );
                let list = crate::configs::cleaned(list);
                self.change_project(&project, |s| {
                    s.configurations = list;
                    s.selected = selected;
                })?;
                reply(project.configurations())
            }
            // A configuration, or a class whose configuration is made if needed.
            "run.select" => {
                let project = project()?;
                match field::<Option<String>>(params, "mainClass")? {
                    Some(main) => {
                        let source = field::<Option<String>>(params, "path")?
                            .map(|p| files::resolve(&project.root, &p))
                            .transpose()?;
                        project.configuration_for_source(&main, source.as_deref())?;
                    }
                    None => {
                        let id = field::<Option<String>>(params, "id")?;
                        self.change_project(&project, |s| s.selected = id)?;
                    }
                }
                reply(project.configurations())
            }
            "run.start" => {
                let debug = field::<Option<bool>>(params, "debug")?.unwrap_or(false);
                reply(project()?.run_configuration(&field::<String>(params, "id")?, debug)?)
            }

            "tests.related" => reply(project()?.related_tests(field(params, "selection")?, false)?),
            "tests.marks" => {
                let (project, path) = path()?;
                reply(project.test_marks(&path, field(params, "text")?))
            }
            "tests.run" => {
                let debug = field::<Option<bool>>(params, "debug")?.unwrap_or(false);
                let (project, _) = path()?;
                reply(project.run_tests_from(parse::<TestRequest>(params)?, debug)?)
            }
            "tests.again" => {
                let debug = field::<Option<bool>>(params, "debug")?.unwrap_or(false);
                let what = field::<Again>(params, "what")?;
                reply(project()?.run_tests_again(field(params, "run")?, what, debug)?)
            }
            "tests.tree" => reply(project()?.test_tree(field(params, "run")?)?),
            "tests.comparison" => {
                reply(project()?.test_comparison(field(params, "run")?, field(params, "node")?)?)
            }
            "tests.source" => reply(project()?.test_source(field(params, "run")?, field(params, "node")?)?),
            "tests.counterpart" => {
                let (project, path) = path()?;
                reply(project.counterpart(&path)?)
            }
            "tests.create" => {
                let (project, _) = path()?;
                reply(project.create_test(&parse::<NewTest>(params)?)?)
            }

            "debug.settings" => reply(project()?.debug_settings()),
            "debug.configure" => {
                let exceptions = field::<Option<Vec<ExceptionRule>>>(params, "exceptions")?;
                let muted = field::<Option<bool>>(params, "muted")?;
                let watches = field::<Option<Vec<String>>>(params, "watches")?;
                reply(project()?.change_debug(|d| {
                    d.exceptions = exceptions.unwrap_or(std::mem::take(&mut d.exceptions));
                    d.muted = muted.unwrap_or(d.muted);
                    d.watches = watches.unwrap_or(std::mem::take(&mut d.watches));
                })?)
            }
            "debug.toggle" => {
                let (project, place) = source()?;
                reply(project.toggle_breakpoint(&place.path, place.library_type.as_deref(), place.line)?)
            }
            "debug.change" => {
                let new: Breakpoint = field(params, "breakpoint")?;
                reply(project()?.change_debug(|d| {
                    if let Some(old) = d.breakpoints.iter_mut().find(|b| b.id == new.id) {
                        old.change(new);
                    }
                })?)
            }
            "debug.remove" => {
                let ids: Vec<u32> = field(params, "ids")?;
                reply(project()?.change_debug(|d| d.breakpoints.retain(|b| !ids.contains(&b.id)))?)
            }
            "debug.attach" => reply(project()?.attach(&field::<String>(params, "address")?)?),
            "debug.state" => reply(program()?.state()?),
            "debug.resume" => reply(program()?.resume()?),
            "debug.pause" => reply(program()?.pause()?),
            "debug.step" => reply(program()?.step(field(params, "thread")?, field(params, "step")?)?),
            "debug.runTo" => {
                let place = source()?.1;
                reply(program()?.run_to(&place.path, place.library_type.as_deref(), place.line)?)
            }
            "debug.popFrame" => reply(program()?.pop_frame(parse(params)?)?),
            "debug.swap" => reply(project()?.swap(field(params, "run")?)?),
            "debug.threads" => reply(program()?.threads()?),
            "debug.frames" => reply(program()?.frames(
                field(params, "stop")?,
                field(params, "thread")?,
                field(params, "from")?,
                field(params, "count")?,
            )?),
            "debug.locate" => reply(program()?.locate(
                field(params, "stop")?,
                field(params, "thread")?,
                field(params, "frame")?,
            )?),
            "debug.variables" => reply(program()?.variables(parse(params)?)?),
            "debug.children" => reply(program()?.children(parse(params)?, field(params, "children")?)?),
            "debug.evaluate" => {
                reply(program()?.evaluate(parse(params)?, &field::<String>(params, "text")?)?)
            }
            "debug.text" => reply(program()?.full_text(parse(params)?, field(params, "object")?)?),
            "debug.assign" => reply(program()?.assign(
                parse(params)?,
                field(params, "inside")?,
                &field::<String>(params, "name")?,
                &field::<String>(params, "text")?,
            )?),
            "debug.hover" => reply(program()?.hover(parse(params)?, &parse::<Cursor>(params)?)?),
            "debug.inline" => reply(program()?.inline_values(parse(params)?)?),
            "debug.complete" => reply(project()?.complete_expression(&parse(params)?)),

            "git.state" => reply(project()?.git_state()),
            "git.refresh" => reply(project()?.find_repositories()),
            "git.init" => reply(project()?.start_repository(field(params, "task")?)?),
            "git.clone" => reply(shared.clone_repository(
                field(params, "task")?,
                &field::<String>(params, "url")?,
                &field::<PathBuf>(params, "folder")?,
            )?),
            "git.act" => {
                let (project, repo) = repository()?;
                reply(project.act_on_git(&repo, field(params, "task")?, &field(params, "action")?)?)
            }
            "git.cancel" => {
                shared.git_tasks.cancel(field(params, "task")?);
                reply(())
            }
            "git.answer" => {
                shared
                    .git_tasks
                    .answer(field(params, "question")?, field(params, "answer")?);
                reply(())
            }
            "git.ignore" => {
                let (project, repo) = repository()?;
                reply(project.ignore(&repo, &field::<String>(params, "path")?)?)
            }
            "git.draft" => reply(git::draft(&repository()?.1)?),
            "git.text" => reply(git::text_at(
                &repository()?.1,
                &field::<String>(params, "at")?,
                &field::<String>(params, "path")?,
            )?),
            "git.refs" => reply(repository()?.1.refs()?),
            "git.log" => reply(repository()?.1.log(&field(params, "query")?)?),
            "git.details" => reply(repository()?.1.details(&field::<String>(params, "id")?)?),
            "git.between" => reply(
                repository()?
                    .1
                    .between(&field::<String>(params, "from")?, &field::<String>(params, "to")?)?,
            ),
            "git.outgoing" => reply(repository()?.1.outgoing(field(params, "to")?)?),
            "git.stashes" => reply(repository()?.1.stashes()?),
            "git.stashed" => reply(repository()?.1.stashed(&field::<String>(params, "id")?)?),
            "git.blame" => reply(git::blame(
                &repository()?.1,
                &field::<String>(params, "path")?,
                &field::<String>(params, "text")?,
                &field::<String>(params, "encoding")?,
                field(params, "lineEnds")?,
            )?),

            m if m.starts_with("database.") => crate::database::rpc::call(&project()?, m, params),
            "mapper.tables" => {
                let (path, text): (String, String) = (field(params, "path")?, field(params, "text")?);
                reply(project()?.mapper_tables(&path, &text))
            }
            "mapper.complete" => cursor().and_then(|(p, at)| reply(p.mapper_complete(&at))),
            "mapper.meaning" => cursor().and_then(|(p, at)| reply(p.mapper_meaning(&at))),
            "mapper.inspect" => {
                let (p, at) = cursor()?;
                let linked = field::<Option<bool>>(params, "includeXml")?.unwrap_or(false);
                reply(p.mapper_inspect(&at, linked)?)
            }
            "mapper.preview" => {
                let (p, at) = cursor()?;
                let input = parse(params)?;
                let source: Option<String> = field(params, "source")?;
                reply(p.mapper_preview(&at, &input, source.as_deref())?)
            }

            "activity.clients" => reply(project()?.agent_programs()),
            "activity.chooseDesktop" => {
                let project = project()?;
                let selection = shared.chatgpt.choose(
                    self.desktop_companion,
                    &project,
                    field(params, "clear")?,
                    &field::<String>(params, "title")?,
                )?;
                // Cancelling the chooser must neither forget nor start the old selection.
                if let Some(path) = &selection {
                    shared.change_settings(|s| s.desktop_app.clone_from(path))?;
                }
                reply(selection.flatten())
            }
            "activity.localChat" => reply(
                self.shared.chatgpt.execute(
                    self.desktop_companion,
                    project()?.as_ref(),
                    field(params, "session")?,
                    field(params, "action")?,
                    field::<Option<String>>(params, "app")?
                        .as_deref()
                        .unwrap_or("ChatGPT"),
                ),
            ),
            "activity.desktopApps" => {
                let watch = project()?.activity.watching(field(params, "session")?);
                reply(crate::desktop::available(self.desktop_companion && watch))
            }
            "activity.openDesktop" => {
                let watch = project()?.activity.watching(field(params, "session")?);
                let name = field::<String>(params, "app")?;
                reply(crate::desktop::activate(self.desktop_companion && watch, &name))
            }
            "activity.start" => reply(project()?.start_activity(
                field(params, "kind")?,
                field::<Option<bool>>(params, "projectEdits")?.unwrap_or(false),
                field::<Option<String>>(params, "prompt")?.as_deref(),
            )?),
            "activity.status" => {
                let project = project()?;
                reply(project.activity.status(&project))
            }
            "activity.impact" => {
                reply(project()?.review_impact(field(params, "session")?, field(params, "revision")?)?)
            }
            "activity.lines" => {
                let (project, path) = path()?;
                reply(project.review_lines(
                    field(params, "session")?,
                    &path,
                    field(params, "revision")?,
                    &field::<String>(params, "version")?,
                )?)
            }
            "activity.decide" => reply(project()?.decide_review(
                field(params, "session")?,
                field(params, "revision")?,
                field(params, "path")?,
                field(params, "hunk")?,
                field(params, "keep")?,
            )?),
            "activity.reviewed" => {
                let (project, path) = path()?;
                reply(project.activity.reviewed(
                    field(params, "session")?,
                    &path,
                    field(params, "revision")?,
                    field(params, "reviewed")?,
                )?)
            }
            "activity.diff" => {
                let (project, path) = path()?;
                reply(project.activity.diff(field(params, "session")?, &path)?)
            }
            "activity.share" => {
                reply(project()?.share_location(field(params, "session")?, field(params, "location")?)?)
            }
            "activity.stop" => reply(project()?.stop_activity(field(params, "session")?)?),
            "activity.clear" => reply(project()?.clear_activity(Some(field(params, "session")?))?),
            "terminal.open" => {
                let (project, dir) = path()?;
                reply(shared.terminals.open(
                    &project,
                    &dir,
                    field(params, "columns")?,
                    field(params, "rows")?,
                    crate::terminal::interactive(shared),
                )?)
            }
            "terminal.write" => reply(
                shared
                    .terminals
                    .write(field(params, "terminal")?, &field::<String>(params, "text")?)?,
            ),
            "terminal.resize" => reply(shared.terminals.resize(
                field(params, "terminal")?,
                field(params, "columns")?,
                field(params, "rows")?,
            )?),
            "terminal.close" => {
                shared.terminals.close(field(params, "terminal")?);
                reply(())
            }
            other => Err(HostError::invalid(format!("there is no method {other}"))),
        }
    }

    /// After a change that the import reads.
    fn import_all(projects: Vec<Arc<Project>>) {
        for project in projects {
            std::thread::spawn(move || project.import());
        }
    }

    fn change_project(&self, project: &Project, change: impl FnOnce(&mut ProjectSettings)) -> Result<()> {
        let key = project.root.to_string_lossy().into_owned();
        self.change_settings(|s| change(s.projects.entry(key).or_default()))?;
        Ok(())
    }
}

/// The settings file and local repository Maven uses when none is chosen.
#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MavenDefaults {
    pub user_settings: String,
    pub local_repository: String,
}

fn module_views(project: &Project) -> Vec<ModuleView> {
    let reactor = project.snapshot().reactor;
    let view = |m: &sampan_maven::Module| {
        let all = &m.resolution.dependencies;
        let mut dependencies = Vec::with_capacity(all.len());
        let mut stack: Vec<(usize, u32)> = m.resolution.direct.iter().rev().map(|i| (*i, 0)).collect();
        while let Some((i, depth)) = stack.pop() {
            let d = &all[i];
            dependencies.push(DependencyView {
                name: format!("{}:{}", d.coordinates.group_id, d.coordinates.artifact_id),
                version: d.coordinates.version.clone(),
                scope: d.scope,
                depth,
                missing: d.artifact == sampan_maven::Artifact::Missing,
            });
            stack.extend(d.children.iter().rev().map(|c| (*c, depth + 1)));
        }
        ModuleView {
            id: m.id,
            aggregator: m.aggregator,
            name: m.name.clone(),
            coordinates: m.coordinates.to_string(),
            packaging: m.packaging.clone(),
            pom: m.pom.to_string_lossy().into_owned(),
            java_release: m.java.version(),
            dependencies,
            gradle: m.gradle.as_ref().map(|g| g.path.clone()),
            tasks: m.gradle.as_ref().map(|g| g.tasks.clone()).unwrap_or_default(),
        }
    };
    reactor.modules.iter().map(view).collect()
}

/// The memory of this process, counted like the system's own monitor does:
/// without files that are only mapped, such as the classes of the JDK.
fn own_memory() -> u64 {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: the struct is plain data, and its layout is named by the flavor.
        unsafe {
            let mut info: libc::rusage_info_v4 = std::mem::zeroed();
            let pointer = (&raw mut info).cast();
            if libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, pointer) == 0 {
                return info.ri_phys_footprint;
            }
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(status) = std::fs::read_to_string("/proc/self/status")
        && let Some(line) = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))
        && let Some(kilobytes) = line.trim().split(' ').next().and_then(|n| n.parse::<u64>().ok())
    {
        return kilobytes * 1024;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: the struct is plain data, and its size is passed along.
        unsafe {
            let mut info: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            if K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut info).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            ) != 0
            {
                return info.PrivateUsage as u64;
            }
        }
    }
    0
}
