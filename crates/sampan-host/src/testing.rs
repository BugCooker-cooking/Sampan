//! Running tests and reading their results.
//!
//! A run compiles the tests, starts a JVM for each module, and listens to what
//! the runner in it reports. What a test prints arrives on the same
//! connection, so it is known which test it was.

pub mod find;
pub mod pair;
pub mod results;
mod runner;

use crate::compile::{Goal, Part, PartId};
use crate::configs;
use crate::debug;
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::index::source_path;
use crate::nav::{Document, Location, subtypes};
use crate::project::{Project, Snapshot, View};
use crate::run::{Launch, RunInfo, RunState, follow, java_args, split_args};
use find::{Finder, Style, TestMark, is_abstract};
use parking_lot::Mutex;
use results::{Message, Results, TestComparison, TestPlace, TestTree};
use runner::Framework;
use sampan_java::classfile::canonical;
use sampan_java::types::{Found, TypeEntry, Types};
use sampan_maven::{ClasspathKind, Coordinates, Module};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::BufReader;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};
use ts_rs::TS;

/// Which tests to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestRequest {
    /// The file the tests are in, or a folder.
    pub path: String,
    /// If there are none, all tests below the path are meant.
    pub tests: Vec<TestId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TestId {
    /// The binary name.
    pub class_name: String,
    /// Empty for a whole class.
    pub method: String,
    /// The simple names of the parameter types, separated by commas.
    pub params: String,
}

/// What to take from an earlier run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum Again {
    Everything,
    /// The tests that have failed.
    Failed,
    /// One of the tests, or everything inside of it.
    Node {
        id: u32,
    },
}

/// A run of tests.
pub struct TestRun {
    pub request: TestRequest,
    related: Vec<TestRequest>,
    title: String,
    jobs: Vec<Job>,
    pub results: Mutex<Results>,
    /// The options of the configuration the tests were started with.
    launch: Option<Launch>,
}

/// The tests of one module.
#[derive(Debug, Clone)]
struct Job {
    /// The folder of the module. Its number can change.
    module: PathBuf,
    framework: Framework,
    /// What the runner is told, see `runner/Framework.java`.
    wanted: Vec<String>,
}

const NEWS: Duration = Duration::from_millis(30);

impl Project {
    /// The tests in a file as it is in the editor.
    pub fn test_marks(&self, path: &Path, text: String) -> Vec<TestMark> {
        let snapshot = self.snapshot();
        let Some(module) = snapshot.reactor.module_of(path) else {
            return Vec::new();
        };
        if Part::of(module, path) != Part::Tests {
            return Vec::new();
        }
        find::marks(&Document::new(&snapshot, path, text, true))
    }

    pub fn run_tests(self: &Arc<Self>, request: TestRequest, debug: bool) -> Result<RunInfo> {
        self.run_tests_with(request, debug, None)
    }

    /// Runs tests with the options of a configuration, or else with those
    /// of the settings for tests.
    pub(crate) fn run_tests_with(
        self: &Arc<Self>,
        request: TestRequest,
        debug: bool,
        launch: Option<Launch>,
    ) -> Result<RunInfo> {
        let (title, jobs) = self.jobs_of(&self.snapshot(), &request)?;
        self.start_tests(title, request, jobs, debug, launch, Vec::new())
    }

    /// Runs tests as IDEA does from the gutter: with their configuration,
    /// which is made first if there is none and becomes the chosen one.
    pub fn run_tests_from(self: &Arc<Self>, request: TestRequest, debug: bool) -> Result<RunInfo> {
        let (title, jobs) = self.jobs_of(&self.snapshot(), &request)?;
        let launch = match configs::for_tests(&self.root, &request) {
            Some(made) => {
                let config = self.configuration_for_tests(made, &title)?;
                Some(self.launch_of(&config)?)
            }
            None => None,
        };
        self.start_tests(title, request, jobs, debug, launch, Vec::new())
    }

    /// Explicitly selected methods from the change review. Keep module
    /// boundaries even when the same test class appears more than once.
    pub(crate) fn related_tests(
        self: &Arc<Self>,
        selection: Vec<TestRequest>,
        debug: bool,
    ) -> Result<RunInfo> {
        let snapshot = self.snapshot();
        let mut groups = BTreeMap::<PathBuf, TestRequest>::new();
        let invalid = || HostError::invalid("the selected tests are no longer available");
        if selection.is_empty() || selection.len() > 100 {
            return Err(invalid());
        }
        for group in &selection {
            let path = crate::files::resolve(&self.root, &group.path)?;
            let module = snapshot.reactor.module_of(&path).ok_or_else(invalid)?;
            if Part::of(module, &path) != Part::Tests || group.tests.is_empty() || group.tests.len() > 100 {
                return Err(invalid());
            }
            let file = crate::files::read(&path)?;
            let marks = find::marks(&Document::new(&snapshot, &path, file.text, true));
            let request = groups.entry(module.dir.clone()).or_insert_with(|| TestRequest {
                path: group.path.clone(),
                tests: vec![],
            });
            for test in &group.tests {
                if test.method.is_empty()
                    || !marks.iter().any(|m| {
                        m.method == test.method && m.class_name == test.class_name && m.params == test.params
                    })
                {
                    return Err(invalid());
                }
                if !request.tests.contains(test) {
                    request.tests.push(test.clone());
                }
            }
        }
        let mut jobs = vec![];
        let mut combined = TestRequest {
            path: self.root.to_string_lossy().into_owned(),
            tests: vec![],
        };
        for request in groups.into_values() {
            jobs.extend(self.job_for(&snapshot, &request)?.1);
            combined.tests.extend(request.tests);
        }
        let first = combined.tests.first().ok_or_else(invalid)?;
        let name = first.class_name.rsplit(['.', '$']).next().unwrap_or_default();
        let mut title = format!("{name}.{}", first.method);
        if combined.tests.len() > 1 {
            title += &format!(" +{}", combined.tests.len() - 1);
        }
        self.start_tests(title, combined, jobs, debug, None, selection)
    }

    fn jobs_of(&self, snapshot: &Snapshot, request: &TestRequest) -> Result<(String, Vec<Job>)> {
        if request.tests.is_empty() {
            self.jobs_below(snapshot, Path::new(&request.path))
        } else {
            self.job_for(snapshot, request)
        }
    }

    /// The file a class of the project is in.
    pub(crate) fn source_of_class(&self, class_name: &str) -> Option<PathBuf> {
        let snapshot = self.snapshot();
        let name = canonical(&class_name.replace('.', "/"));
        snapshot.reactor.modules.iter().find_map(|m| {
            let view = View::new(&snapshot, &m.dir);
            let entry = view.find(&name);
            entry.as_ref().and_then(source_path).map(Path::to_path_buf)
        })
    }

    /// Runs the same tests once more, or only some of them.
    pub fn run_tests_again(self: &Arc<Self>, run: u32, what: Again, debug: bool) -> Result<RunInfo> {
        let before = self.shared.runs.tests(run)?;
        let (mut title, mut request) = (before.title.clone(), before.request.clone());
        // Only all of the tests are the configuration again.
        let options = before.launch.clone().map(|l| Launch {
            config: None,
            name: String::new(),
            ..l
        });
        let wanted = match what {
            Again::Everything if !before.related.is_empty() => {
                return self.related_tests(before.related.clone(), debug);
            }
            Again::Everything => return self.run_tests_with(request, debug, before.launch.clone()),
            Again::Failed => before.results.lock().failed(),
            Again::Node { id } => {
                let results = before.results.lock();
                let gone = || HostError::not_found("the test");
                let shown = results.get(id).ok_or_else(gone)?;
                let Some(rerun) = results.rerun(id) else {
                    // The tests of a module.
                    let job = results
                        .job_of(id)
                        .and_then(|j| before.jobs.get(j))
                        .ok_or_else(gone)?;
                    request.path = job.module.to_string_lossy().into_owned();
                    request.tests.clear();
                    drop(results);
                    return self.run_tests_with(request, debug, options);
                };
                let simple = shown.class_name.rsplit(['.', '$']).next().unwrap_or_default();
                title = match shown.method.as_str() {
                    "" => simple.to_owned(),
                    method => format!("{simple}.{method}"),
                };
                // So that running it again means this test and not all of them.
                if let Ok(path) = self.source_of(&before.jobs[rerun.job], &shown.class_name) {
                    request.path = path.to_string_lossy().into_owned();
                    request.tests = vec![TestId {
                        class_name: shown.class_name.clone(),
                        method: shown.method.clone(),
                        params: String::new(),
                    }];
                }
                vec![rerun]
            }
        };
        let mut jobs: Vec<Job> = before.jobs.clone();
        for (number, job) in jobs.iter_mut().enumerate() {
            let of_job = wanted.iter().filter(|f| f.job == number);
            job.wanted = of_job
                .map(|f| match &f.key {
                    Some(key) => format!("again\t{key}"),
                    None => format!("class\t{}", f.class_name),
                })
                .collect();
        }
        jobs.retain(|j| !j.wanted.is_empty());
        if jobs.is_empty() {
            return Err(HostError::not_found("a test that has failed"));
        }
        self.start_tests(title, request, jobs, debug, options, Vec::new())
    }

    /// The file with a class that was tested.
    fn source_of(&self, job: &Job, class_name: &str) -> Result<PathBuf> {
        let snapshot = self.snapshot();
        let view = View::new(&snapshot, &job.module);
        let entry = view.find(&canonical(&class_name.replace('.', "/")));
        let path = entry.as_ref().and_then(source_path).map(Path::to_path_buf);
        path.ok_or_else(|| HostError::not_found(class_name))
    }

    /// All tests in a folder: those of a package, of a module or of several.
    fn jobs_below(&self, snapshot: &Snapshot, path: &Path) -> Result<(String, Vec<Job>)> {
        let reactor = &snapshot.reactor;
        let has_tests = |m: &Module, package: &str| {
            let is_inside = |name: &str| {
                let rest = name.strip_prefix(package);
                package.is_empty() || rest.is_some_and(|r| r.is_empty() || r.starts_with('.'))
            };
            let mut files = snapshot.index.java_files();
            files.any(|(p, unit)| is_inside(&unit.package) && m.test_sources.iter().any(|r| p.starts_with(r)))
        };
        let nothing = || HostError::new(ErrorCode::NoTests, "there are no tests here");
        let named = |path: &Path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };

        let below: Vec<&Module> = reactor
            .modules
            .iter()
            .filter(|m| m.dir.starts_with(path))
            .collect();
        if !below.is_empty() {
            let with_tests: Vec<&Module> = below.into_iter().filter(|m| has_tests(m, "")).collect();
            let title = match with_tests[..] {
                [only] => only.coordinates.artifact_id.clone(),
                _ => named(path),
            };
            let jobs = with_tests.into_iter().map(|m| self.job(m, "", None, &[]));
            let jobs = jobs.collect::<Result<Vec<_>>>()?;
            return if jobs.is_empty() {
                Err(nothing())
            } else {
                Ok((title, jobs))
            };
        }

        let module = reactor.module_of(path).ok_or_else(nothing)?;
        let mut roots = module.test_sources.iter().chain(&module.sources);
        let package = match roots.find_map(|r| path.strip_prefix(r).ok()) {
            Some(below) => {
                let names = below.components().map(|c| c.as_os_str().to_string_lossy());
                names.collect::<Vec<_>>().join(".")
            }
            // Something around the sources, like `src`.
            None if module.test_sources.iter().any(|r| r.starts_with(path)) => String::new(),
            None => return Err(nothing()),
        };
        if !has_tests(module, &package) {
            return Err(nothing());
        }
        let title = match package.as_str() {
            "" => module.coordinates.artifact_id.clone(),
            package => package.to_owned(),
        };
        Ok((title, vec![self.job(module, &package, None, &[])?]))
    }

    fn job(&self, m: &Module, package: &str, wanted: Option<Vec<String>>, styles: &[Style]) -> Result<Job> {
        let parts = parts(m);
        let framework = Framework::choose(&parts, styles).ok_or_else(|| {
            let is_testng = parts.iter().any(|c| c.group_id == "org.testng");
            let what = if is_testng { "TestNG" } else { "JUnit" };
            HostError::new(
                ErrorCode::NoTestFramework,
                format!("{}: {what}", m.coordinates.artifact_id),
            )
        })?;
        let wanted = wanted.unwrap_or_else(|| {
            let classes = self.builder.lock().classes_dir(m, Part::Tests);
            vec![format!("package\t{}\t{package}", classes.display())]
        });
        Ok(Job {
            module: m.dir.clone(),
            framework,
            wanted,
        })
    }

    /// Single classes and methods, which are all in the same module.
    fn job_for(&self, snapshot: &Snapshot, request: &TestRequest) -> Result<(String, Vec<Job>)> {
        let path = Path::new(&request.path);
        let nowhere = || HostError::invalid("the file does not belong to a Maven module");
        let module = snapshot.reactor.module_of(path).ok_or_else(nowhere)?;
        let view = View::new(snapshot, path);
        let finder = Finder::new(&view);
        let (mut wanted, mut styles) = (Vec::new(), Vec::new());
        for test in &request.tests {
            let name = canonical(&test.class_name.replace('.', "/"));
            let entry = view
                .find(&name)
                .ok_or_else(|| HostError::not_found(&test.class_name))?;
            styles.extend(finder.class(&entry));
            for class in classes_to_run(snapshot, module, &entry, &test.class_name) {
                wanted.push(match test.method.as_str() {
                    "" => format!("class\t{class}"),
                    method => format!("method\t{class}\t{method}\t{}", test.params),
                });
            }
        }
        let first = &request.tests[0];
        let simple = first.class_name.rsplit(['.', '$']).next().unwrap_or_default();
        let mut title = match first.method.as_str() {
            "" => simple.to_owned(),
            method => format!("{simple}.{method}"),
        };
        if request.tests.len() > 1 {
            title += &format!(" +{}", request.tests.len() - 1);
        }
        Ok((title, vec![self.job(module, "", Some(wanted), &styles)?]))
    }

    fn start_tests(
        self: &Arc<Self>,
        title: String,
        request: TestRequest,
        jobs: Vec<Job>,
        debug: bool,
        launch: Option<Launch>,
        related: Vec<TestRequest>,
    ) -> Result<RunInfo> {
        // A configuration gives the run its name.
        let title = match launch.as_ref().map(|l| l.name.as_str()) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => title,
        };
        let config = launch.as_ref().and_then(|l| l.config.clone());
        self.jdk()?;
        let reactor = self.snapshot().reactor;
        let name = |j: &Job| {
            let module = reactor.modules.iter().find(|m| m.dir == j.module);
            module.map_or_else(String::new, |m| m.coordinates.artifact_id.clone())
        };
        let names: Vec<String> = jobs.iter().map(name).collect();
        let tests = Arc::new(TestRun {
            request,
            related,
            title: title.clone(),
            jobs,
            results: Mutex::new(Results::new(&names)),
            launch,
        });
        let building = RunState::Building;
        let runs = &self.shared.runs;
        let info = runs.start(
            self.id,
            title,
            String::new(),
            building,
            debug,
            Some(tests.clone()),
            config,
        );
        self.shared.sink.send(Event::RunChanged { run: info.clone() });
        let (project, id) = (self.clone(), info.id);
        std::thread::spawn(move || {
            let code = project.follow_tests(id, &tests, debug);
            let code = code.unwrap_or_else(|e| {
                project.explain(id, e);
                None
            });
            project.shared.runs.change(id, &project.shared, |r| {
                r.info.state = RunState::Exited;
                r.info.exit_code = code;
            });
        });
        Ok(info)
    }

    /// Runs the jobs one after the other. Returns 0 if every test has passed.
    fn follow_tests(self: &Arc<Self>, run: u32, tests: &Arc<TestRun>, debug: bool) -> Result<Option<i32>> {
        let reactor = self.snapshot().reactor;
        let module = |job: &Job| {
            let found = reactor.modules.iter().find(|m| m.dir == job.module);
            found.ok_or_else(|| HostError::not_found(job.module.display()))
        };
        let parts = tests.jobs.iter().map(|j| Ok((module(j)?.id, Part::Tests)));
        let parts = parts.collect::<Result<Vec<PartId>>>()?;
        // What cannot be compiled should be known before the first test runs.
        if !self.build(Goal::Parts(parts.clone()))?.ok {
            return Err(HostError::new(ErrorCode::BuildFailed, "the build failed"));
        }
        if debug {
            self.place_breakpoints_exactly();
        }
        let mut code = Some(0);
        for (number, (job, part)) in tests.jobs.iter().zip(parts).enumerate() {
            if self.shared.runs.is_unwanted(run) {
                return Ok(None);
            }
            let ended = self.follow_job(run, tests, number, job, part, debug)?;
            if ended != Some(0) {
                code = ended;
            }
        }
        let summary = tests.results.lock().summary();
        if summary.total == 0 && code == Some(0) {
            let text = match self.language() {
                "zh" => "没有找到可以运行的测试。",
                _ => "No tests were found.",
            };
            self.note(run, text);
        }
        Ok(code)
    }

    fn note(&self, run: u32, text: &str) {
        let text = format!("\u{1b}[33m{text}\u{1b}[0m\n");
        self.shared.runs.print(run, &self.shared, text);
    }

    fn follow_job(
        self: &Arc<Self>,
        run: u32,
        tests: &Arc<TestRun>,
        number: usize,
        job: &Job,
        part: PartId,
        debug: bool,
    ) -> Result<Option<i32>> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).map_err(|e| HostError::new(ErrorCode::Io, e.to_string()))?;
        let word = format!("{:032x}", u128::from_be_bytes(secret));
        // Everything that is written for this run is gone after it.
        let cache = self.shared.dirs.cache.join("build");
        std::fs::create_dir_all(&cache)?;
        let folder = tempfile::Builder::new().prefix("tests-").tempdir_in(cache)?;
        let mut lines = vec![
            listener.local_addr()?.port().to_string(),
            word.clone(),
            job.framework.class().to_owned(),
        ];
        lines.extend(job.wanted.iter().cloned());
        let request = folder.path().join("request");
        std::fs::write(&request, lines.join("\n"))?;

        let debugger = debug.then(|| TcpListener::bind(("127.0.0.1", 0))).transpose()?;
        let agent = debugger.as_ref().map(debug::agent).transpose()?;
        let mut command = self.test_command(run, job, part.0, agent, folder.path(), tests.launch.as_ref())?;
        command.arg(&request);
        if let Some(debugger) = debugger {
            self.await_program(run, Some(part), debugger);
        }

        tests.results.lock().begin(number);
        let over = Arc::new(AtomicBool::new(false));
        let listening = {
            let (project, tests, over) = (self.clone(), tests.clone(), over.clone());
            std::thread::spawn(move || project.listen(run, &tests, &listener, &word, part.0, &over))
        };
        let code = follow(command, run, &self.shared);
        over.store(true, Ordering::Relaxed);
        let is_complete = listening.join().unwrap_or(false);
        tests.results.lock().end();
        self.tell_news(run, tests);
        if !is_complete && !self.shared.runs.is_unwanted(run) {
            let text = match (self.language(), code) {
                ("zh", Some(code)) => format!("程序在测试完成之前就结束了，退出码 {code}。"),
                ("zh", None) => "程序在测试完成之前就结束了。".to_owned(),
                (_, Some(code)) => format!("The program ended before the tests did, with exit code {code}."),
                (_, None) => "The program ended before the tests did.".to_owned(),
            };
            self.note(run, &text);
            // Somebody may have called `System.exit(0)`.
            return Ok(code.filter(|c| *c != 0).or(Some(1)));
        }
        Ok(code)
    }

    fn test_command(
        &self,
        run: u32,
        job: &Job,
        module: usize,
        agent: Option<String>,
        folder: &Path,
        launch: Option<&Launch>,
    ) -> Result<Command> {
        let snapshot = self.snapshot();
        let launch = launch.cloned().unwrap_or_default();
        // The JDK of the configuration, if it names one.
        let jdk = match launch.jdk.clone() {
            Some(jdk) => jdk,
            None => self.jdk()?,
        };
        let m = &snapshot.reactor.modules[module];
        let mut classpath = self
            .builder
            .lock()
            .classpath(&snapshot.reactor, module, ClasspathKind::Test);
        let dirs = &self.shared.dirs;
        if job.framework == Framework::Platform {
            let chinese = self.language() == "zh";
            let before_download = |name: &str| {
                let text = if chinese {
                    format!("正在下载 {name}，只需要这一次…")
                } else {
                    format!("Downloading {name}. This is necessary only once …")
                };
                self.note(run, &text);
            };
            let mut repository = self.maven_repository();
            // Gradle keeps what it downloads in a cache of its own.
            if m.gradle.is_some() {
                repository = repository.with_gradle(&self.gradle_home());
            }
            let downloads = dirs.data.join("tools/junit");
            let extra = runner::extra_jars(&parts(m), &repository, &downloads, &before_download)?;
            classpath.extend(extra);
        }
        let cache = dirs.cache.join("runner");
        classpath.push(runner::compile(job.framework, &jdk, &classpath, &cache)?);

        let has_spring = parts(m).iter().any(|c| c.group_id == "org.springframework.boot");
        let mut args = java_args(&launch.vm_args, &launch.profiles, has_spring);
        args.push("-ea".to_owned());
        args.push(format!("-Dbasedir={}", m.dir.display()));
        args.extend(split_args(&m.testing.arg_line));
        let properties = m.testing.system_properties.iter();
        args.extend(properties.map(|(name, value)| format!("-D{name}={value}")));
        args.extend(agent);
        let mut command = self.java(&jdk, args, &classpath, &folder.join("jvm.args"))?;
        let environment = m.testing.environment.iter().map(|(n, v)| (n, v));
        command
            .arg("sampan.runner.Main")
            .current_dir(launch.working_dir.as_deref().unwrap_or(&m.dir))
            .envs(environment)
            .envs(&launch.env);
        Ok(command)
    }

    /// Reads what the runner reports until it ends. Returns whether it has
    /// come to the end of the tests.
    fn listen(
        &self,
        run: u32,
        tests: &TestRun,
        listener: &TcpListener,
        word: &str,
        module: usize,
        over: &AtomicBool,
    ) -> bool {
        let mut input = loop {
            match debug::accept(listener, || over.load(Ordering::Relaxed)) {
                Ok(Some(stream)) => {
                    let mut input = BufReader::with_capacity(1 << 16, stream);
                    // Somebody else has called if this is not right.
                    if results::read_word(&mut input).is_ok_and(|w| w == word) {
                        break input;
                    }
                }
                _ => return false,
            }
        };
        let (send, receive) = sync_channel(4096);
        std::thread::spawn(move || {
            while let Ok(message) = results::read(&mut input) {
                if send.send(message).is_err() {
                    break;
                }
            }
        });

        let snapshot = self.snapshot();
        let view = View {
            snapshot: &snapshot,
            module: Some(module),
            unsaved: Default::default(),
        };
        let mut is_complete = false;
        let mut text: Vec<(u32, String)> = Vec::new();
        let mut told = Instant::now();
        let mut is_news = false;
        loop {
            let wait = if is_news {
                NEWS.saturating_sub(told.elapsed())
            } else {
                Duration::from_secs(3600)
            };
            match receive.recv_timeout(wait) {
                Ok(message) => {
                    is_complete |= message == Message::Done;
                    let locate = |class: &str, trace: &str| locate(&view, class, trace);
                    let printed = tests.results.lock().take(message, locate);
                    if let Some((node, piece)) = printed {
                        match text.last_mut() {
                            Some((last, so_far)) if *last == node => so_far.push_str(&piece),
                            _ => text.push((node, piece)),
                        }
                    }
                    is_news = true;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if is_news && told.elapsed() >= NEWS {
                // A test has to be known before it can say something.
                self.tell_news(run, tests);
                for (node, piece) in text.drain(..) {
                    self.shared.runs.print_for(run, node, &self.shared, piece);
                }
                told = Instant::now();
                is_news = false;
            }
        }
        self.tell_news(run, tests);
        for (node, piece) in text {
            self.shared.runs.print_for(run, node, &self.shared, piece);
        }
        is_complete
    }

    fn tell_news(&self, run: u32, tests: &TestRun) {
        if let Some((nodes, summary)) = tests.results.lock().news() {
            self.shared.sink.send(Event::Tests { run, nodes, summary });
        }
    }

    pub fn test_tree(&self, run: u32) -> Result<TestTree> {
        Ok(self.shared.runs.tests(run)?.results.lock().tree())
    }

    pub fn test_comparison(&self, run: u32, node: u32) -> Result<TestComparison> {
        let comparison = self.shared.runs.tests(run)?.results.lock().comparison(node);
        comparison.ok_or_else(|| HostError::not_found("the comparison"))
    }

    /// Where a test is written.
    pub fn test_source(&self, run: u32, node: u32) -> Result<Location> {
        let tests = self.shared.runs.tests(run)?;
        let (class_name, method, job) = {
            let results = tests.results.lock();
            let gone = || HostError::not_found("the test");
            let shown = results.get(node).ok_or_else(gone)?;
            let job = results.job_of(node).ok_or_else(gone)?;
            (shown.class_name.clone(), shown.method.clone(), job)
        };
        let snapshot = self.snapshot();
        let view = View::new(&snapshot, &tests.jobs[job].module);
        let name = canonical(&class_name.replace('.', "/"));
        let entry = view
            .find(&name)
            .ok_or_else(|| HostError::not_found(&class_name))?;
        let graph = sampan_java::types::Graph { types: &view };
        let owner = sampan_java::decl::TypeRef::new(entry.decl.name.clone());
        let found: Option<Found> = graph.methods(&owner, &method).into_iter().next();
        Ok(match found {
            Some(found) => self.locate_member(&found),
            None => self.locate_type(&entry),
        })
    }
}

/// Everything that is on the class path of the tests.
fn parts(m: &Module) -> Vec<&Coordinates> {
    let on_path = m.resolution.classpath(ClasspathKind::Test);
    on_path.into_iter().map(|d| &d.coordinates).collect()
}

/// The class itself, or those that extend it if it is abstract.
fn classes_to_run(snapshot: &Snapshot, module: &Module, entry: &TypeEntry, name: &str) -> Vec<String> {
    if !is_abstract(entry) {
        return vec![name.to_owned()];
    }
    let is_near =
        |t: &TypeEntry| source_path(t).is_some_and(|p| module.test_sources.iter().any(|r| p.starts_with(r)));
    let found = subtypes(snapshot, &entry.decl.name);
    let concrete = found.iter().filter(|t| !is_abstract(t) && is_near(t));
    let names: BTreeSet<String> = concrete
        .map(|t| crate::index::binary_name(t.unit().map_or("", |u| &u.package), &t.decl.name))
        .collect();
    names.into_iter().collect()
}

/// The line of the test that a stack trace leads to, or else the first line
/// in the project.
fn locate(view: &View, class: &str, trace: &str) -> Option<TestPlace> {
    let own = debug::outermost(class);
    let frames: Vec<_> = results::frames(trace).collect();
    let ordered = frames
        .iter()
        .filter(|f| debug::outermost(f.class) == own)
        .chain(frames.iter().filter(|f| debug::outermost(f.class) != own));
    ordered.into_iter().find_map(|f| {
        let entry = view.find(debug::outermost(f.class))?;
        Some(TestPlace {
            path: source_path(&entry)?.to_string_lossy().into_owned(),
            line: f.line.checked_sub(1)?,
        })
    })
}
