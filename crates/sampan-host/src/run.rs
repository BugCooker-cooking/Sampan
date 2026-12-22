//! Programs the IDE starts: the user's application and Maven.

mod service;
use crate::Shared;
use crate::compile::{Goal, Part, PartId, quote};
use crate::debug;
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::index::{binary_name, has_main, main_method, source_path};
use crate::nav::Document;
use crate::project::{Project, Snapshot};
use crate::settings::{GradleSettings, MavenSettings};
use crate::testing::find::{self, TestMark};
use crate::testing::{TestRequest, TestRun};
use parking_lot::Mutex;
use sampan_java::decl::TypeDecl;
use sampan_maven::ClasspathKind;
use sampan_toolchain::{Jdk, JdkOrigin, Machine, Os, gradle, jdk};
use serde::{Deserialize, Serialize};
pub use service::RunIssue;
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use ts_rs::TS;

/// Output that is kept for a panel that is opened later.
const KEPT_OUTPUT: usize = 2 * 1024 * 1024;
/// Tests are looked at one by one, also the first ones after the last.
const KEPT_OUTPUT_OF_TESTS: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunInfo {
    pub id: u32,
    pub project: u32,
    pub title: String,
    /// The main class, or empty for Maven and for tests.
    pub main_class: String,
    /// What is tested, if this runs tests.
    pub tests: Option<TestRequest>,
    pub state: RunState,
    /// Whether it is started for the debugger.
    pub debug: bool,
    /// The id of the run configuration it was started with.
    pub config: Option<String>,
    pub exit_code: Option<i32>,
    pub pid: Option<u32>,
    /// Milliseconds since 1970.
    pub started: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub endpoint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub issue: Option<RunIssue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunState {
    Building,
    Running,
    Stopping,
    Exited,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunTarget {
    pub main_class: String,
    pub name: String,
    pub module: String,
    pub spring_boot: bool,
    pub path: String,
    pub line: u32,
    // Another source file declares the same runnable class.
    pub ambiguous: bool,
}

/// Runnable declarations in a single version of an editor buffer.
#[derive(Debug, Default, Serialize, TS)]
#[ts(export)]
pub struct RunMarkers {
    pub targets: Vec<RunTarget>,
    pub tests: Vec<TestMark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub routes: Option<Vec<crate::spring::SpringMark>>,
}

impl RunTarget {
    fn from_decl(snapshot: &Snapshot, path: &Path, package: &str, decl: &TypeDecl) -> Option<Self> {
        let main = main_method(decl)?;
        Some(Self {
            main_class: binary_name(package, &decl.name),
            name: decl.simple_name().to_owned(),
            module: snapshot
                .reactor
                .module_of(path)
                .map(|m| m.coordinates.artifact_id.clone())
                .unwrap_or_default(),
            spring_boot: decl.annotation("SpringBootApplication").is_some(),
            path: path.to_string_lossy().into_owned(),
            line: main.span.line,
            ambiguous: snapshot
                .index
                .named(&decl.name)
                .iter()
                .any(|t| source_path(t) != Some(path) && has_main(&t.decl)),
        })
    }
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MavenRequest {
    /// Goals and options, as they would be typed after `mvn`.
    pub goals: String,
    /// The id of a module, or `None` for the whole project.
    pub module: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GradleRequest {
    /// Tasks and options, as they would be typed after `gradle`.
    pub tasks: String,
    /// The id of a module, whose tasks are meant, or `None` for the whole build.
    pub module: Option<usize>,
}

// A console title is display text. Keep the original, quoted arguments
// and the module directory, which survives a reimport that renumbers modules.
#[derive(Clone)]
struct BuildRequest {
    gradle: bool,
    command: String,
    module: Option<PathBuf>,
}

pub(crate) struct Run {
    pub info: RunInfo,
    build: Option<BuildRequest>,
    stdin: Option<ChildStdin>,
    output: Output,
    service: service::Log,
    pub tests: Option<Arc<TestRun>>,
}

/// What a program has printed.
#[derive(Default)]
struct Output {
    /// With the test each piece belongs to, or 0.
    pieces: VecDeque<(u32, String)>,
    length: usize,
    /// How many pieces there were, with those that are not kept any more.
    count: u32,
    /// A logpoint supplied the line ending of an unfinished program line.
    interrupted: Option<u32>,
}

impl Output {
    /// Logpoints and the process pipes arrive independently. Finish a partial
    /// line before a logpoint without holding back prompts or progress output.
    /// If the program's own newline arrives next, it has already been shown.
    fn append(
        &mut self,
        node: u32,
        mut text: String,
        limit: usize,
        logpoint: bool,
        mut send: impl FnMut(u32, u32, String),
    ) {
        if text.is_empty() {
            return;
        }
        if logpoint {
            if let Some(&(last, _)) = self.pieces.back().filter(|(_, s)| !s.ends_with('\n')) {
                // Attribute the break to the interrupted test. Its own view
                // filters out the debugger's messages (node zero).
                self.interrupted = Some(last);
                send(self.push(last, "\n".into(), limit), last, "\n".into());
            }
        } else if self.interrupted.take() == Some(node) {
            if text == "\r" {
                // A Windows CRLF may itself span two reads.
                self.interrupted = Some(node);
                return;
            }
            if text.starts_with("\r\n") {
                text.drain(..2);
            } else if text.starts_with('\n') {
                text.remove(0);
            }
        }
        if !text.is_empty() {
            send(self.push(node, text.clone(), limit), node, text);
        }
    }

    /// Returns the number of the piece.
    fn push(&mut self, node: u32, text: String, limit: usize) -> u32 {
        self.length += text.len();
        self.pieces.push_back((node, text));
        self.count += 1;
        // One half is dropped at once, so that this does not happen all the time.
        if self.length > limit {
            while self.length > limit / 2 && self.pieces.len() > 1 {
                self.length -= self.pieces.pop_front().map_or(0, |(_, text)| text.len());
            }
        }
        self.count - 1
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunText {
    pub text: String,
    /// The number of the piece that comes next. Those before it are included.
    pub next: u32,
}

#[derive(Default)]
pub struct Runs {
    next: AtomicU32,
    runs: Mutex<BTreeMap<u32, Run>>,
}

impl Runs {
    pub fn list(&self, project: u32) -> Vec<RunInfo> {
        self.runs
            .lock()
            .values()
            .filter(|r| r.info.project == project)
            .map(|r| r.info.clone())
            .collect()
    }

    /// Everything a program has printed, or only what belongs to a test and
    /// the tests inside of it.
    pub fn output(&self, id: u32, node: u32) -> Result<RunText> {
        let tests = self.tests(id).ok();
        let runs = self.runs.lock();
        let run = runs.get(&id).ok_or_else(|| HostError::not_found("the run"))?;
        let wanted = tests.filter(|_| node != 0).map(|t| t.results.lock().below(node));
        let pieces = run.output.pieces.iter();
        Ok(RunText {
            text: pieces
                .filter(|(node, _)| wanted.as_ref().is_none_or(|w| w.contains(node)))
                .map(|(_, text)| text.as_str())
                .collect(),
            next: run.output.count,
        })
    }

    pub(crate) fn tests(&self, id: u32) -> Result<Arc<TestRun>> {
        let runs = self.runs.lock();
        let tests = runs.get(&id).and_then(|r| r.tests.clone());
        tests.ok_or_else(|| HostError::not_found("the run"))
    }

    pub fn input(&self, id: u32, text: &str) -> Result<()> {
        let mut runs = self.runs.lock();
        let stdin = runs
            .get_mut(&id)
            .and_then(|r| r.stdin.as_mut())
            .ok_or_else(|| HostError::not_found("the run"))?;
        stdin.write_all(text.as_bytes())?;
        Ok(stdin.flush()?)
    }

    /// Asks a program to end. A second request does not wait any longer. A
    /// program that was started elsewhere only loses its debugger.
    pub fn stop(&self, id: u32, shared: &Shared) -> Result<()> {
        shared.debugger.release(id);
        let (pid, again) = {
            let mut runs = self.runs.lock();
            let run = runs.get_mut(&id).ok_or_else(|| HostError::not_found("the run"))?;
            let again = run.info.state == RunState::Stopping;
            // While it is being compiled, this keeps it from being started.
            if matches!(run.info.state, RunState::Building | RunState::Running) {
                run.info.state = RunState::Stopping;
                shared.sink.send(Event::RunChanged {
                    run: run.info.clone(),
                });
            }
            (run.info.pid, again)
        };
        if let Some(pid) = pid {
            kill_tree(pid, again);
        }
        Ok(())
    }

    /// Ends everything that was started for a project.
    pub fn stop_all(&self, project: Option<u32>) {
        let running: Vec<u32> = {
            let runs = self.runs.lock();
            let wanted =
                |r: &&Run| r.info.state != RunState::Exited && project.is_none_or(|p| p == r.info.project);
            runs.values().filter(wanted).filter_map(|r| r.info.pid).collect()
        };
        for pid in running {
            kill_tree(pid, false);
        }
    }

    pub fn forget(&self, id: u32) {
        let mut runs = self.runs.lock();
        if runs.get(&id).is_some_and(|r| r.info.state == RunState::Exited) {
            runs.remove(&id);
        }
    }

    /// Whether a program has ended or could not even be started.
    pub fn is_over(&self, id: u32) -> bool {
        let runs = self.runs.lock();
        runs.get(&id).is_none_or(|r| r.info.state == RunState::Exited)
    }

    /// Whether somebody does not want it any more.
    pub(crate) fn is_unwanted(&self, id: u32) -> bool {
        let runs = self.runs.lock();
        runs.get(&id).is_none_or(|r| r.info.state == RunState::Stopping)
    }

    /// The debugger has lost a program. Nothing else is known about those that
    /// were started elsewhere.
    pub(crate) fn disconnected(&self, id: u32, shared: &Shared) {
        let is_foreign =
            |r: &Run| r.info.pid.is_none() && r.info.main_class.is_empty() && r.info.tests.is_none();
        if self.runs.lock().get(&id).is_some_and(is_foreign) {
            self.change(id, shared, |r| r.info.state = RunState::Exited);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(
        &self,
        project: u32,
        title: String,
        main_class: String,
        state: RunState,
        debug: bool,
        tests: Option<Arc<TestRun>>,
        config: Option<String>,
    ) -> RunInfo {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as f64;
        let info = RunInfo {
            id,
            project,
            title,
            main_class,
            tests: tests.as_ref().map(|t| t.request.clone()),
            state,
            debug,
            config,
            exit_code: None,
            pid: None,
            started,
            endpoint: None,
            issue: None,
        };
        self.runs.lock().insert(
            id,
            Run {
                info: info.clone(),
                build: None,
                stdin: None,
                output: Output::default(),
                service: service::Log::default(),
                tests,
            },
        );
        info
    }

    pub(crate) fn change(&self, id: u32, shared: &Shared, change: impl FnOnce(&mut Run)) {
        let mut runs = self.runs.lock();
        if let Some(run) = runs.get_mut(&id) {
            change(run);
            if run.info.state == RunState::Exited && run.tests.is_none() {
                run.service
                    .push("\n", &mut run.info.endpoint, &mut run.info.issue);
            }
            shared.sink.send(Event::RunChanged {
                run: run.info.clone(),
            });
        }
    }

    pub(crate) fn print(&self, id: u32, shared: &Shared, text: String) {
        self.print_for(id, 0, shared, text);
    }

    /// Prints something that belongs to a test.
    pub(crate) fn print_for(&self, id: u32, node: u32, shared: &Shared, text: String) {
        self.write(id, node, shared, text, false);
    }

    pub(crate) fn logpoint(&self, id: u32, shared: &Shared, text: String) {
        self.write(id, 0, shared, text, true);
    }

    fn write(&self, id: u32, node: u32, shared: &Shared, text: String, logpoint: bool) {
        let mut runs = self.runs.lock();
        let Some(run) = runs.get_mut(&id) else { return };
        let limit = match run.tests {
            Some(_) => KEPT_OUTPUT_OF_TESTS,
            None => KEPT_OUTPUT,
        };
        if !logpoint
            && run.tests.is_none()
            && run
                .service
                .push(&text, &mut run.info.endpoint, &mut run.info.issue)
        {
            shared.sink.send(Event::RunChanged {
                run: run.info.clone(),
            });
        }
        // Sent before anybody else can print, so the pieces stay in order.
        run.output
            .append(node, text, limit, logpoint, |piece, node, text| {
                shared.sink.send(Event::RunOutput {
                    run: id,
                    piece,
                    node,
                    text,
                });
            });
    }
}

impl Snapshot {
    /// Resolve a launch against this exact version of the project. Two modules
    /// can have the same main class, so a name alone is not always enough.
    pub(crate) fn run_target(&self, main_class: &str, path: Option<&Path>) -> Result<RunTarget> {
        let missing = || HostError::not_found(main_class);
        if let Some(path) = path {
            let unit = self.index.unit(path).ok_or_else(missing)?;
            return unit
                .types
                .iter()
                .find(|decl| binary_name(&unit.package, &decl.name) == main_class)
                .and_then(|decl| RunTarget::from_decl(self, path, &unit.package, decl))
                .ok_or_else(missing);
        }
        // A '$' can be part of an identifier as well as a nesting separator.
        let entries: Box<dyn Iterator<Item = _> + '_> = if main_class.contains('$') {
            Box::new(self.index.types())
        } else {
            Box::new(self.index.named(main_class).iter())
        };
        let mut matches = entries.filter_map(|t| {
            let unit = t.unit()?;
            if !has_main(&t.decl) || binary_name(&unit.package, &t.decl.name) != main_class {
                return None;
            }
            RunTarget::from_decl(self, source_path(t)?, &unit.package, &t.decl)
        });
        let target = matches.next().ok_or_else(missing)?;
        if matches.next().is_some() {
            return Err(HostError::invalid(format!(
                "choose a source file for {main_class}"
            )));
        }
        Ok(target)
    }
}

impl Project {
    /// Only the configuration editor needs the list for the whole project.
    pub fn run_targets(&self) -> Vec<RunTarget> {
        let snapshot = self.snapshot();
        snapshot
            .index
            .main_types()
            .into_iter()
            .filter_map(|(t, _)| {
                RunTarget::from_decl(&snapshot, source_path(t)?, &t.unit()?.package, &t.decl)
            })
            .collect()
    }

    /// The gutter and the toolbar both follow the text, including unsaved changes.
    pub fn run_markers(&self, path: &Path, text: String) -> RunMarkers {
        let snapshot = self.snapshot();
        if snapshot.index.unit(path).is_none() {
            return RunMarkers::default();
        }
        let tests = snapshot
            .reactor
            .module_of(path)
            .is_some_and(|m| Part::of(m, path) == Part::Tests);
        let controller = !tests
            && text.contains("Controller")
            && text.contains("Mapping")
            && self.spring_enabled().is_ok();
        if !tests && !text.contains("main") {
            let routes = if controller {
                crate::spring::markers(&sampan_java::syntax::read(&text))
            } else {
                None
            };
            return RunMarkers {
                routes,
                ..RunMarkers::default()
            };
        }
        let document = Document::new(&snapshot, path, text, true);
        let unit = &document.unit;
        RunMarkers {
            targets: unit
                .types
                .iter()
                .filter_map(|decl| RunTarget::from_decl(&snapshot, path, &unit.package, decl))
                .collect(),
            tests: if tests { find::marks(&document) } else { vec![] },
            routes: if controller {
                crate::spring::markers(unit)
            } else {
                None
            },
        }
    }

    /// Builds and starts a class. Returns at once; progress arrives as events.
    pub(crate) fn run_class(
        self: &Arc<Self>,
        main_class: &str,
        source: Option<&Path>,
        title: String,
        launch: Launch,
        debug: bool,
    ) -> Result<RunInfo> {
        let snapshot = self.snapshot();
        let target = snapshot.run_target(main_class, source)?;
        let path = crate::files::resolve(&self.root, &target.path)?;
        let part = snapshot
            .reactor
            .module_of(&path)
            .map(|module| (module.id, Part::of(module, &path)));
        let goal = match part {
            Some(part) => Goal::Parts(vec![part]),
            None if snapshot.reactor.modules.is_empty() => Goal::Source {
                root: self.root.clone(),
                path,
            },
            None => {
                return Err(HostError::invalid(
                    "the class does not belong to a project module",
                ));
            }
        };
        self.jdk()?;
        let info = self.shared.runs.start(
            self.id,
            title,
            main_class.to_owned(),
            RunState::Building,
            debug,
            None,
            launch.config.clone(),
        );
        self.shared.sink.send(Event::RunChanged { run: info.clone() });

        let (project, id) = (self.clone(), info.id);
        std::thread::spawn(move || {
            let shared = &project.shared;
            let started = (|| {
                if launch.build_first && !project.build(goal)?.ok {
                    return Err(HostError::new(ErrorCode::BuildFailed, "the build failed"));
                }
                if !debug {
                    return project.java_command(part, &target, &launch, None);
                }
                project.place_breakpoints_exactly();
                let listener = TcpListener::bind(("127.0.0.1", 0))?;
                let agent = debug::agent(&listener)?;
                let command = project.java_command(part, &target, &launch, Some(agent))?;
                project.await_program(id, part, listener);
                Ok(command)
            })();
            match started {
                Ok(command) => launch_program(command, id, shared, || {}),
                Err(e) => {
                    project.explain(id, e);
                    shared
                        .runs
                        .change(id, shared, |r| r.info.state = RunState::Exited);
                }
            }
        });
        Ok(info)
    }

    /// Prints why a program could not be started.
    pub(crate) fn explain(&self, run: u32, e: HostError) {
        let chinese = self.language() == "zh";
        let message = match e.code {
            ErrorCode::BuildFailed if chinese => "编译失败，详见“问题”面板。".to_owned(),
            ErrorCode::BuildFailed => "The build failed. See the Problems panel.".to_owned(),
            ErrorCode::MissingDependencies if chinese => {
                "有依赖还没下载，请先在 Maven 面板里下载。".to_owned()
            }
            ErrorCode::NoJdk if chinese => "没有找到 JDK，请在设置里添加。".to_owned(),
            ErrorCode::NotFound if chinese && e.message.starts_with("working directory") => {
                format!(
                    "工作目录不存在：{}",
                    e.message.trim_start_matches("working directory ")
                )
            }
            _ => e.message,
        };
        let text = format!("\u{1b}[31m{message}\u{1b}[0m\n");
        self.shared.runs.print(run, &self.shared, text);
    }

    fn java_command(
        &self,
        part: Option<PartId>,
        target: &RunTarget,
        launch: &Launch,
        agent: Option<String>,
    ) -> Result<Command> {
        let snapshot = self.snapshot();
        let jdk = match &launch.jdk {
            Some(jdk) => jdk.clone(),
            None => self.jdk()?,
        };
        let builder = self.builder.lock();
        let classpath = if let Some((module, part)) = part {
            let m = snapshot
                .reactor
                .module_of(Path::new(&target.path))
                .filter(|m| m.id == module)
                .ok_or_else(|| HostError::not_found(&target.path))?;
            let kind = match part {
                Part::Main => ClasspathKind::Runtime,
                Part::Tests => ClasspathKind::Test,
            };
            let mut classpath = builder.classpath(&snapshot.reactor, module, kind);
            if m.packaging == "war" {
                // The container that normally provides these is not there.
                let provided = builder.classpath(&snapshot.reactor, module, ClasspathKind::Compile);
                classpath.extend(
                    provided
                        .into_iter()
                        .filter(|p| !classpath.contains(p))
                        .collect::<Vec<_>>(),
                );
            }
            classpath
        } else {
            builder.source_classpath(&snapshot, Path::new(&target.path))
        };
        drop(builder);

        let mut args = java_args(&launch.vm_args, &launch.profiles, target.spring_boot);
        args.extend(agent);
        let name = crate::compile::folder_name(Path::new(&target.main_class));
        let prefix = launch
            .config
            .as_deref()
            .map_or_else(String::new, |c| format!("{c}-"));
        let file = self
            .shared
            .dirs
            .cache
            .join("build")
            .join(format!("run-{prefix}{name}.args"));
        let mut command = self.java(&jdk, args, &classpath, &file)?;
        command
            .arg(&target.main_class)
            .args(split_args(&launch.args))
            .current_dir(launch.working_dir.as_deref().unwrap_or(&self.root))
            .envs(&launch.env);
        Ok(command)
    }

    /// Starts a JVM. The name of the main class has to follow. `file` is used
    /// for arguments, because a class path can be longer than Windows allows
    /// on a command line.
    pub(crate) fn java(
        &self,
        jdk: &Jdk,
        mut args: Vec<String>,
        classpath: &[PathBuf],
        file: &Path,
    ) -> Result<Command> {
        let joined = std::env::join_paths(classpath).map_err(|e| HostError::invalid(e.to_string()))?;
        let mut command = Command::new(jdk.java());
        if jdk.major >= 9 {
            args.extend(["-cp".to_owned(), joined.to_string_lossy().into_owned()]);
            let lines: Vec<String> = args.iter().map(|a| quote(a)).collect();
            std::fs::write(file, lines.join("\n"))?;
            command.arg(format!("@{}", file.display()));
        } else {
            command.args(args).env("CLASSPATH", joined);
        }
        self.environment(&mut command, Some(&jdk.home));
        Ok(command)
    }

    fn environment(&self, command: &mut Command, java_home: Option<&Path>) {
        let machine = self.shared.machine();
        if let Some(path) = machine.var("PATH") {
            command.env("PATH", path);
        }
        if let Some(home) = java_home {
            command.env("JAVA_HOME", home);
        }
    }

    pub(crate) fn repeat_build(self: &Arc<Self>, run: u32) -> Result<RunInfo> {
        let request = self
            .shared
            .runs
            .runs
            .lock()
            .get(&run)
            .filter(|r| {
                r.info.project == self.id && r.info.config.is_none() && r.info.state == RunState::Exited
            })
            .and_then(|r| r.build.clone())
            .ok_or_else(|| HostError::not_found("the build"))?;
        let snapshot = self.snapshot();
        let module = request
            .module
            .as_deref()
            .map(|dir| {
                snapshot
                    .reactor
                    .modules
                    .iter()
                    .find(|m| m.dir == dir && m.gradle.is_some() == request.gradle)
                    .map(|m| m.id)
                    .ok_or_else(|| HostError::not_found(dir.display()))
            })
            .transpose()?;
        if request.gradle {
            self.gradle_in(
                &GradleRequest {
                    tasks: request.command,
                    module,
                },
                None,
                &snapshot,
            )
        } else {
            self.maven_in(
                &MavenRequest {
                    goals: request.command,
                    module,
                },
                None,
                &snapshot,
            )
        }
    }

    pub fn run_maven(self: &Arc<Self>, request: &MavenRequest) -> Result<RunInfo> {
        self.run_maven_with(request, None)
    }

    /// Runs goals, with the options of a configuration if there is one.
    pub(crate) fn run_maven_with(
        self: &Arc<Self>,
        request: &MavenRequest,
        from: Option<(&str, &Launch)>,
    ) -> Result<RunInfo> {
        self.maven_in(request, from, &self.snapshot())
    }

    fn maven_in(
        self: &Arc<Self>,
        request: &MavenRequest,
        from: Option<(&str, &Launch)>,
        snapshot: &Snapshot,
    ) -> Result<RunInfo> {
        let goals = split_args(&request.goals);
        if goals.is_empty() {
            return Err(HostError::invalid("no goal was given"));
        }
        let tool = self
            .maven_tools()
            .into_iter()
            .next()
            .ok_or_else(|| HostError::new(ErrorCode::NoMaven, "Maven is not installed"))?;
        let module = request
            .module
            .map(|id| {
                snapshot
                    .reactor
                    .modules
                    .get(id)
                    .filter(|m| m.gradle.is_none())
                    .ok_or_else(|| HostError::not_found("the Maven module"))
            })
            .transpose()?;
        // A single module is built from the top, so that Maven finds its siblings.
        let mut top = module.or_else(|| snapshot.reactor.modules.iter().find(|m| m.aggregator.is_none()));
        while let Some(above) = top.and_then(|m| m.aggregator) {
            top = snapshot.reactor.modules.get(above);
        }
        let top = top.ok_or_else(|| HostError::invalid("this is not a Maven project"))?;

        let (settings, profiles) = {
            let all = self.shared.settings.lock();
            (all.maven.clone(), all.project(&self.root).maven_profiles)
        };
        let mut command = Command::new(&tool.launcher);
        command.args(["-B", "-Dstyle.color=always", "-f"]).arg(&top.pom);
        if let Some(m) = module.filter(|m| m.id != top.id) {
            let path = m.dir.strip_prefix(&top.dir).unwrap_or(&m.dir);
            command.arg("-pl").arg(path).arg("-am");
        }
        command
            .args(maven_flags(&settings, &profiles))
            .args(&goals)
            .current_dir(&top.dir);
        let jdk = match from.and_then(|(_, l)| l.jdk.as_ref()) {
            Some(jdk) => Some(jdk.home.clone()),
            None => snapshot.jdk.as_ref().map(|j| j.home.clone()),
        };
        self.environment(&mut command, jdk.as_deref());
        let vm = [
            settings.vm_options.trim(),
            from.map_or("", |(_, l)| l.vm_args.trim()),
        ];
        let vm = vm
            .iter()
            .filter(|v| !v.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        if !vm.is_empty() {
            command.env("MAVEN_OPTS", vm);
        }
        if let Some((_, launch)) = from {
            command.envs(&launch.env);
        }

        let title = match from {
            Some((name, _)) => name.to_owned(),
            None => format!("mvn {}", request.goals.trim()),
        };
        let config = from.and_then(|(_, l)| l.config.clone());
        let info = self.shared.runs.start(
            self.id,
            title,
            String::new(),
            RunState::Running,
            false,
            None,
            config,
        );
        if let Some(run) = self.shared.runs.runs.lock().get_mut(&info.id) {
            run.build = Some(BuildRequest {
                gradle: false,
                command: request.goals.clone(),
                module: module.map(|m| m.dir.clone()),
            });
        }
        let (project, id) = (self.clone(), info.id);
        std::thread::spawn(move || {
            let after = project.clone();
            // Maven may have downloaded what was missing.
            launch_program(command, id, &project.shared, move || after.import());
        });
        Ok(info)
    }
}

impl Project {
    pub fn run_gradle(self: &Arc<Self>, request: &GradleRequest) -> Result<RunInfo> {
        self.run_gradle_with(request, None)
    }

    /// Runs tasks, with the options of a configuration if there is one.
    pub(crate) fn run_gradle_with(
        self: &Arc<Self>,
        request: &GradleRequest,
        from: Option<(&str, &Launch)>,
    ) -> Result<RunInfo> {
        self.gradle_in(request, from, &self.snapshot())
    }

    fn gradle_in(
        self: &Arc<Self>,
        request: &GradleRequest,
        from: Option<(&str, &Launch)>,
        snapshot: &Snapshot,
    ) -> Result<RunInfo> {
        let mut tasks = split_args(&request.tasks);
        if tasks.is_empty() {
            return Err(HostError::invalid("no task was given"));
        }
        let module = request
            .module
            .map(|id| {
                snapshot
                    .reactor
                    .modules
                    .get(id)
                    .filter(|m| m.gradle.is_some())
                    .ok_or_else(|| HostError::not_found("the Gradle module"))
            })
            .transpose()?;
        let own = module.and_then(|m| m.gradle.as_ref());
        let gradle = own
            .or_else(|| snapshot.reactor.modules.iter().find_map(|m| m.gradle.as_ref()))
            .ok_or_else(|| HostError::invalid("this is not a Gradle project"))?;
        let (settings, chosen) = {
            let all = self.shared.settings.lock();
            let project = all.project(&self.root);
            (all.gradle.clone(), (project.gradle, project.gradle_jdk))
        };
        let machine = self.shared.machine();
        let installed = chosen
            .0
            .as_deref()
            .and_then(|home| gradle::at_home(home, machine));
        let launcher = match installed {
            Some(tool) => Launcher::Program(tool.launcher),
            None => gradle_launcher(machine, &gradle.root, &self.root)
                .ok_or_else(|| HostError::new(ErrorCode::NoGradle, "Gradle is not installed"))?,
        };
        // The tasks of one project are named by its path.
        if own.is_some() && gradle.path != ":" {
            for task in &mut tasks {
                if !task.starts_with('-') && !task.starts_with(':') {
                    *task = format!("{}:{task}", gradle.path);
                }
            }
        }

        let mut command = match &launcher {
            // A wrapper that was checked out without its permission still runs.
            Launcher::Script(script) => {
                let mut command = Command::new("sh");
                command.arg(script);
                command
            }
            Launcher::Program(program) => Command::new(program),
        };
        let mut settings = settings;
        if let Some((_, launch)) = from.filter(|(_, l)| !l.vm_args.trim().is_empty()) {
            settings.vm_options = format!("{} {}", settings.vm_options, launch.vm_args)
                .trim()
                .to_owned();
        }
        command
            .arg("--console=plain")
            .args(gradle_flags(&settings))
            .args(&tasks)
            .current_dir(&gradle.root);
        let chosen_jdk = from.and_then(|(_, l)| l.jdk.clone()).or_else(|| {
            chosen
                .1
                .as_deref()
                .and_then(|home| jdk::inspect(home, JdkOrigin::Manual, machine))
        });
        let jdk = match chosen_jdk {
            Some(jdk) => Some(jdk.home),
            None => snapshot.jdk.as_ref().map(|j| j.home.clone()),
        };
        self.environment(&mut command, jdk.as_deref());
        if let Some(home) = &settings.user_home {
            command.env("GRADLE_USER_HOME", home);
        }
        if let Some((_, launch)) = from {
            command.envs(&launch.env);
        }

        let title = match from {
            Some((name, _)) => name.to_owned(),
            None => format!("gradle {}", tasks.join(" ")),
        };
        let config = from.and_then(|(_, l)| l.config.clone());
        let info = self.shared.runs.start(
            self.id,
            title,
            String::new(),
            RunState::Running,
            false,
            None,
            config,
        );
        if let Some(run) = self.shared.runs.runs.lock().get_mut(&info.id) {
            run.build = Some(BuildRequest {
                gradle: true,
                command: request.tasks.clone(),
                module: module.map(|m| m.dir.clone()),
            });
        }
        let (project, id) = (self.clone(), info.id);
        std::thread::spawn(move || {
            let after = project.clone();
            // Gradle may have downloaded what was missing.
            launch_program(command, id, &project.shared, move || after.import());
        });
        Ok(info)
    }
}

/// What Maven is told besides the goals, from the settings.
pub(crate) fn maven_flags(settings: &MavenSettings, profiles: &[String]) -> Vec<String> {
    let mut flags = Vec::new();
    if let Some(file) = &settings.user_settings {
        flags.extend(["-s".to_owned(), file.display().to_string()]);
    }
    if let Some(repository) = &settings.local_repository {
        flags.push(format!("-Dmaven.repo.local={}", repository.display()));
    }
    if settings.offline {
        flags.push("-o".to_owned());
    }
    if settings.update_snapshots {
        flags.push("-U".to_owned());
    }
    if !settings.threads.is_empty() {
        flags.extend(["-T".to_owned(), settings.threads.clone()]);
    }
    if settings.skip_tests {
        flags.push("-DskipTests".to_owned());
    }
    let profiles: Vec<&str> = profiles
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    if !profiles.is_empty() {
        flags.push(format!("-P{}", profiles.join(",")));
    }
    flags
}

/// What Gradle is told besides the tasks, from the settings.
pub(crate) fn gradle_flags(settings: &GradleSettings) -> Vec<String> {
    let mut flags = Vec::new();
    if settings.offline {
        flags.push("--offline".to_owned());
    }
    if !settings.vm_options.trim().is_empty() {
        flags.push(format!("-Dorg.gradle.jvmargs={}", settings.vm_options.trim()));
    }
    flags.extend(split_args(&settings.arguments));
    flags
}

enum Launcher {
    /// A Unix shell script that cannot be run by itself.
    Script(PathBuf),
    Program(PathBuf),
}

/// The wrapper of the build, or of a build around it in the project, or else
/// Gradle on the `PATH`.
fn gradle_launcher(machine: &Machine, build: &Path, project: &Path) -> Option<Launcher> {
    let windows = machine.os == Os::Windows;
    let name = if windows { "gradlew.bat" } else { "gradlew" };
    let wrapper = build
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .map(|dir| dir.join(name))
        .find(|w| w.is_file());
    if let Some(wrapper) = wrapper {
        return Some(if windows || is_executable(&wrapper) {
            Launcher::Program(wrapper)
        } else {
            Launcher::Script(wrapper)
        });
    }
    let program = if windows { "gradle.bat" } else { "gradle" };
    machine
        .path_dirs()
        .into_iter()
        .map(|dir| dir.join(program))
        .find(|p| p.is_file())
        .map(Launcher::Program)
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    true
}

pub(crate) fn java_args(vm_args: &str, profiles: &str, spring_boot: bool) -> Vec<String> {
    let mut args: Vec<String> = [
        "-Dfile.encoding=UTF-8",
        "-Dstdout.encoding=UTF-8",
        "-Dstderr.encoding=UTF-8",
        "-Dsun.stdout.encoding=UTF-8",
        "-Dsun.stderr.encoding=UTF-8",
    ]
    .map(str::to_owned)
    .into();
    if spring_boot {
        args.push("-Dspring.output.ansi.enabled=always".into());
    }
    if !profiles.trim().is_empty() {
        args.push(format!("-Dspring.profiles.active={}", profiles.trim()));
    }
    args.extend(split_args(vm_args));
    args
}

/// How a program is started: with the options of a run configuration, or
/// with none.
#[derive(Debug, Clone, Default)]
pub(crate) struct Launch {
    /// The id of the configuration.
    pub config: Option<String>,
    /// The name of the configuration, or empty.
    pub name: String,
    pub args: String,
    pub vm_args: String,
    pub profiles: String,
    pub env: BTreeMap<String, String>,
    /// `None` is the folder of the project, or of the module for tests.
    pub working_dir: Option<PathBuf>,
    /// `None` is the JDK of the project.
    pub jdk: Option<Jdk>,
    pub build_first: bool,
}

/// Splits like a shell: quotes keep spaces together.
pub fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    let mut quote = None;
    for c in text.chars() {
        match (c, quote) {
            (c, Some(q)) if c == q => quote = None,
            (c, Some(_)) => current.get_or_insert_default().push(c),
            ('"' | '\'', None) => {
                quote = Some(c);
                current.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => out.extend(current.take()),
            (c, None) => current.get_or_insert_default().push(c),
        }
    }
    out.extend(current);
    out
}

/// Starts the only program of a run and waits for its end.
pub(crate) fn launch_program(command: Command, id: u32, shared: &Arc<Shared>, after: impl FnOnce()) {
    let code = follow(command, id, shared);
    after();
    shared.runs.change(id, shared, |r| {
        r.info.state = RunState::Exited;
        r.info.exit_code = code;
    });
}

/// Starts a program, unless it is not wanted any more, and forwards its output
/// until it ends. Returns the exit code, if there is one.
pub(crate) fn follow(mut command: Command, id: u32, shared: &Arc<Shared>) -> Option<i32> {
    if shared.runs.is_unwanted(id) {
        return None;
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_group(&mut command);
    let mut child: Child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            let program = PathBuf::from(command.get_program());
            shared
                .runs
                .print(id, shared, format!("{}: {e}\n", program.display()));
            return None;
        }
    };
    let stdin = child.stdin.take();
    let mut is_unwanted = false;
    shared.runs.change(id, shared, |r| {
        is_unwanted = r.info.state == RunState::Stopping;
        if !is_unwanted {
            r.info.state = RunState::Running;
        }
        r.info.pid = Some(child.id());
        r.stdin = stdin;
    });
    if is_unwanted {
        // This was said in the moment in which it started.
        kill_tree(child.id(), false);
    }

    let (send, receive) = channel::<Vec<u8>>();
    let pipes: Vec<Box<dyn Read + Send>> = [
        child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
        child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    for mut pipe in pipes {
        let send = send.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            while let Ok(n) = pipe.read(&mut buffer) {
                if n == 0 || send.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    drop(send);

    // Output is sent in batches: a program that logs a lot would otherwise
    // flood the user interface with tiny events.
    let mut decoder = Utf8Stream::default();
    let mut pending = String::new();
    let mut flushed = Instant::now();
    loop {
        let wait = Duration::from_millis(30).saturating_sub(flushed.elapsed());
        match receive.recv_timeout(if pending.is_empty() {
            Duration::from_secs(3600)
        } else {
            wait
        }) {
            Ok(bytes) => pending.push_str(&decoder.push(&bytes)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !pending.is_empty() && (flushed.elapsed() > Duration::from_millis(30) || pending.len() > 64 * 1024)
        {
            shared.runs.print(id, shared, std::mem::take(&mut pending));
            flushed = Instant::now();
        }
    }
    if !pending.is_empty() {
        shared.runs.print(id, shared, pending);
    }
    let code = child.wait().ok().and_then(|s| s.code());
    shared.runs.change(id, shared, |r| {
        r.info.pid = None;
        r.stdin = None;
    });
    code
}

/// Decodes text that arrives in pieces, which can end inside a character.
#[derive(Default)]
pub struct Utf8Stream {
    rest: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.rest.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.rest) {
                Ok(text) => {
                    out.push_str(text);
                    self.rest.clear();
                    return out;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    out.push_str(&String::from_utf8_lossy(&self.rest[..valid]));
                    match e.error_len() {
                        Some(bad) => {
                            out.push('\u{fffd}');
                            self.rest.drain(..valid + bad);
                        }
                        None => {
                            self.rest.drain(..valid);
                            return out;
                        }
                    }
                }
            }
        }
    }
}

/// Puts a program into a group of its own, so that it can be ended together
/// with everything it starts. Maven, for example, starts a JVM.
fn own_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    no_window(command);
}

/// Keeps Windows from opening a console window for a command line program.
pub fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = command;
}

pub(crate) fn kill_tree(pid: u32, force: bool) {
    #[cfg(unix)]
    {
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        // SAFETY: only sends a signal. The group was created by `own_group`.
        unsafe {
            libc::killpg(pid as libc::pid_t, signal);
        }
    }
    #[cfg(windows)]
    {
        let _ = force;
        let mut command = Command::new("taskkill");
        command.args(["/PID", &pid.to_string(), "/T", "/F"]);
        no_window(&mut command);
        let _ = command.output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_split_like_in_a_shell() {
        assert_eq!(
            split_args(r#"-Xmx1g  "-Dname=a b" 'c d' -De="" "#),
            ["-Xmx1g", "-Dname=a b", "c d", "-De="]
        );
        assert!(split_args("  ").is_empty());
    }

    #[test]
    fn characters_that_arrive_in_two_pieces() {
        let mut s = Utf8Stream::default();
        let bytes = "订单".as_bytes();
        assert_eq!(s.push(&bytes[..4]), "订");
        assert_eq!(s.push(&bytes[4..]), "单");
        assert_eq!(s.push(&[0xff, b'a']), "\u{fffd}a");
    }

    #[test]
    fn logpoints_between_pipe_reads_own_a_line_in_live_and_replayed_output() {
        let render = |chunks: &[&str]| {
            let mut output = Output::default();
            let mut live = Vec::new();
            for &chunk in chunks {
                output.append(
                    0,
                    chunk.into(),
                    KEPT_OUTPUT,
                    chunk.starts_with("Cart:"),
                    |piece, node, text| {
                        assert_eq!(piece as usize, live.len());
                        live.push((node, text));
                    },
                );
            }
            assert_eq!(live, output.pieces.into_iter().collect::<Vec<_>>());
            live.into_iter().map(|(_, text)| text).collect::<Vec<_>>()
        };
        let raw = ["pri", "ce 30", "\r", "\n\n", "price 12", "…"];
        assert_eq!(render(&raw), raw);
        let first = "Cart:16 adding 30\n";
        let second = "Cart:16 adding 12\n";
        for ending in ["\n", "\r\n"] {
            for split in 0..=ending.len() {
                let (before, after) = ending.split_at(split);
                let next = format!("{after}\nprice 12\n");
                let chunks = ["price 30", before, first, second, &next];
                assert_eq!(
                    render(&chunks).concat().replace("\r\n", "\n"),
                    format!("price 30\n{first}{second}\nprice 12\n")
                );
            }
        }
        assert_eq!(
            render(&["price 30", first, "\r", "\n", "price 12"]),
            ["price 30", "\n", first, "price 12"]
        );
        assert_eq!(
            render(&[first, "prompt", second, "answer\n"]).concat(),
            format!("{first}prompt\n{second}answer\n")
        );
        let mut output = Output::default();
        let mut filtered = String::new();
        for (node, text) in [
            (7, "price 30"),
            (0, first),
            (7, "\nprice 12"),
            (0, second),
            (8, "\n"),
        ] {
            output.append(node, text.into(), KEPT_OUTPUT, node == 0, |_, id, text| {
                if id == 7 {
                    filtered.push_str(&text);
                }
            });
        }
        assert_eq!(filtered, "price 30\nprice 12\n");
        assert_eq!(output.pieces.back().unwrap().0, 8);
    }
}
