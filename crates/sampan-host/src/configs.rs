//! Run and debug configurations, as in IDEA: what the run button starts, and
//! with which options. They are kept with the settings, outside of the project.

use crate::error::{ErrorCode, HostError, Result};
use crate::project::Project;
use crate::run::{GradleRequest, Launch, MavenRequest, RunInfo};
use crate::settings::{ProjectSettings, RunOptions};
use crate::testing::{TestId, TestRequest};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

/// How many configurations that were made by starting a class are kept.
const TEMPORARY: usize = 5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunKind {
    #[default]
    Application,
    SpringBoot,
    Tomcat,
    Junit,
    Maven,
    Gradle,
    /// Attaches the debugger to a program that was started elsewhere.
    Remote,
}

impl RunKind {
    pub fn starts_a_class(self) -> bool {
        matches!(self, RunKind::Application | RunKind::SpringBoot)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RunConfiguration {
    /// Stays the same when the name changes.
    pub id: String,
    pub name: String,
    pub kind: RunKind,
    /// Made by starting a class, not by the user. Only a few are kept.
    pub temporary: bool,
    /// Application and Spring Boot: the class that is started.
    pub main_class: String,
    /// JUnit: the file or folder whose tests run, relative to the project.
    /// Empty is all tests.
    pub test_path: String,
    /// JUnit: the binary name of one class. It counts before the path.
    pub test_class: String,
    /// JUnit: a method of that class, such as `pays` or `counts(int)`.
    pub test_method: String,
    /// Maven goals or Gradle tasks, with their options.
    pub command: String,
    /// Maven and Gradle: the folder of a module, relative to the project.
    /// Empty is the whole project.
    pub module: String,
    pub args: String,
    pub vm_args: String,
    /// Spring Boot: the active profiles, separated by commas.
    pub profiles: String,
    pub env: BTreeMap<String, String>,
    /// Relative to the project, or absolute. Empty is the project, or the
    /// module for tests.
    pub working_dir: String,
    /// `None` is the JDK of the project.
    #[ts(type = "string | null")]
    pub jdk: Option<PathBuf>,
    /// Application and Spring Boot: compiled before it starts.
    pub build_first: bool,
    /// A standalone Tomcat distribution. The web application is in the project.
    pub tomcat_home: String,
    pub artifact: String,
    pub context_path: String,
    /// Remote: where the program waits for the debugger. Tomcat uses port for HTTP.
    pub host: String,
    pub port: u16,
    // Source file for a main class declared in several modules.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub main_file: Option<String>,
}

impl Default for RunConfiguration {
    fn default() -> Self {
        RunConfiguration {
            id: String::new(),
            name: String::new(),
            kind: RunKind::default(),
            temporary: false,
            main_class: String::new(),
            main_file: None,
            test_path: String::new(),
            test_class: String::new(),
            test_method: String::new(),
            command: String::new(),
            module: String::new(),
            args: String::new(),
            vm_args: String::new(),
            profiles: String::new(),
            env: BTreeMap::new(),
            working_dir: String::new(),
            jdk: None,
            build_first: true,
            host: "localhost".to_owned(),
            port: 5005,
            tomcat_home: String::new(),
            artifact: String::new(),
            context_path: "/".into(),
        }
    }
}

impl RunConfiguration {
    /// A configuration that starts a class, named after it.
    pub fn for_class(main_class: &str, temporary: bool, options: RunOptions) -> Self {
        let kind = if options.profiles.trim().is_empty() {
            RunKind::Application
        } else {
            RunKind::SpringBoot
        };
        RunConfiguration {
            name: simple_name(main_class).to_owned(),
            kind,
            temporary,
            main_class: main_class.to_owned(),
            args: options.args,
            vm_args: options.vm_args,
            profiles: options.profiles,
            env: options.env,
            ..RunConfiguration::default()
        }
    }
}

fn simple_name(binary_name: &str) -> &str {
    binary_name.rsplit(['.', '$']).next().unwrap_or(binary_name)
}

/// The configurations of a project, and the one the run button starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Configurations {
    pub list: Vec<RunConfiguration>,
    pub selected: Option<String>,
}

/// Every configuration with an id and a name of its own, within bounds, and
/// only the newest of those that were made by starting a class.
pub fn cleaned(list: Vec<RunConfiguration>) -> Vec<RunConfiguration> {
    let mut next = list
        .iter()
        .filter_map(|c| c.id.strip_prefix('c')?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    let temporary = list.iter().filter(|c| c.temporary).count();
    let mut dropped = temporary.saturating_sub(TEMPORARY);
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    let mut out = Vec::with_capacity(list.len());
    for mut c in list {
        if c.temporary && dropped > 0 {
            dropped -= 1;
            continue;
        }
        if c.id.trim().is_empty() || ids.contains(&c.id) {
            next += 1;
            c.id = format!("c{next}");
        }
        ids.insert(c.id.clone());
        c.host = match c.host.trim() {
            "" => "localhost".to_owned(),
            host => host.to_owned(),
        };
        if c.port == 0 {
            c.port = if c.kind == RunKind::Tomcat { 8080 } else { 5005 };
        }
        let base = c.name.trim().to_owned();
        let base = if base.is_empty() { default_name(&c) } else { base };
        let mut name = base.clone();
        let mut n = 1;
        while names.contains(&name) {
            n += 1;
            name = format!("{base} ({n})");
        }
        names.insert(name.clone());
        c.name = name;
        c.env = std::mem::take(&mut c.env)
            .into_iter()
            .map(|(k, v)| (k.trim().to_owned(), v))
            .filter(|(k, _)| !k.is_empty() && !k.contains('='))
            .collect();
        c.jdk = c.jdk.filter(|p| !p.as_os_str().is_empty());
        out.push(c);
    }
    out
}

fn default_name(c: &RunConfiguration) -> String {
    match c.kind {
        RunKind::Application | RunKind::SpringBoot if !c.main_class.is_empty() => {
            simple_name(&c.main_class).to_owned()
        }
        RunKind::Junit if !c.test_class.is_empty() => simple_name(&c.test_class).to_owned(),
        RunKind::Maven if !c.command.trim().is_empty() => format!("mvn {}", c.command.trim()),
        RunKind::Gradle if !c.command.trim().is_empty() => format!("gradle {}", c.command.trim()),
        RunKind::Tomcat => format!("Tomcat :{}", c.port),
        RunKind::Remote => format!("{}:{}", c.host.trim(), c.port),
        _ => "Unnamed".to_owned(),
    }
}

impl ProjectSettings {
    pub fn configurations(&self) -> Configurations {
        let selected = self
            .selected
            .clone()
            .filter(|id| self.configurations.iter().any(|c| &c.id == id));
        Configurations {
            list: self.configurations.clone(),
            selected,
        }
    }
}

impl Project {
    /// Starts a configuration. Returns at once; progress arrives as events.
    pub fn run_configuration(self: &Arc<Self>, id: &str, debug: bool) -> Result<RunInfo> {
        let config = self
            .shared
            .settings
            .lock()
            .project(&self.root)
            .configurations
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| HostError::not_found("the run configuration"))?;
        let launch = self.launch_of(&config)?;
        match config.kind {
            RunKind::Application | RunKind::SpringBoot => {
                if config.main_class.trim().is_empty() {
                    return Err(HostError::invalid("no main class was chosen"));
                }
                let path = config
                    .main_file
                    .as_deref()
                    .map(|file| crate::files::resolve(&self.root, file))
                    .transpose()?;
                self.run_class(
                    config.main_class.trim(),
                    path.as_deref(),
                    config.name,
                    launch,
                    debug,
                )
            }
            RunKind::Junit => self.run_tests_with(self.test_request(&config)?, debug, Some(launch)),
            RunKind::Maven => {
                let request = MavenRequest {
                    goals: config.command.clone(),
                    module: self.module_at(&config.module)?,
                };
                self.run_maven_with(&request, Some((&config.name, &launch)))
            }
            RunKind::Gradle => {
                let request = GradleRequest {
                    tasks: config.command.clone(),
                    module: self.module_at(&config.module)?,
                };
                self.run_gradle_with(&request, Some((&config.name, &launch)))
            }
            RunKind::Tomcat => self.run_tomcat(&config, launch, debug),
            RunKind::Remote => {
                let address = format!("{}:{}", config.host, config.port);
                self.attach_with(&address, Some((config.id.clone(), config.name.clone())))
            }
        }
    }

    pub fn configurations(&self) -> Configurations {
        self.shared.settings.lock().project(&self.root).configurations()
    }

    /// Starts a class with its configuration, which is made first if there is
    /// none, as IDEA does when a class is started from its gutter.
    pub fn run_java(self: &Arc<Self>, main_class: &str, debug: bool) -> Result<RunInfo> {
        let id = self.configuration_for_class(main_class)?;
        self.run_configuration(&id, debug)
    }

    /// The id of the configuration that starts a class, made if needed. It
    /// becomes the one the run button starts.
    pub fn configuration_for_class(&self, main_class: &str) -> Result<String> {
        self.configuration_for_source(main_class, None)
    }

    pub(crate) fn configuration_for_source(&self, main_class: &str, path: Option<&Path>) -> Result<String> {
        let target = self.snapshot().run_target(main_class, path)?;
        let key = self.root.to_string_lossy().into_owned();
        let id = self.shared.change_settings(|s| {
            let project = s.projects.entry(key).or_default();
            let found = project
                .configurations
                .iter()
                .filter(|c| {
                    c.kind.starts_a_class()
                        && c.main_class == main_class
                        && c.main_file
                            .as_ref()
                            .map_or(!target.ambiguous, |p| p == &target.path)
                })
                .min_by_key(|c| (c.temporary, Some(&c.id) != project.selected.as_ref()))
                .map(|c| c.id.clone());
            let id = match found {
                Some(id) => id,
                None => {
                    let mut made = RunConfiguration::for_class(main_class, true, RunOptions::default());
                    if target.ambiguous {
                        made.main_file = Some(target.path.clone());
                    }
                    if target.spring_boot {
                        made.kind = RunKind::SpringBoot;
                    }
                    project.configurations.push(made);
                    project.configurations = cleaned(std::mem::take(&mut project.configurations));
                    project
                        .configurations
                        .last()
                        .map(|c| c.id.clone())
                        .unwrap_or_default()
                }
            };
            project.selected = Some(id.clone());
            id
        })?;
        Ok(id)
    }

    /// The configuration for tests that are started from the gutter: one that
    /// runs the same tests, or else `made`, named by the title of the run.
    pub(crate) fn configuration_for_tests(
        &self,
        made: RunConfiguration,
        title: &str,
    ) -> Result<RunConfiguration> {
        let key = self.root.to_string_lossy().into_owned();
        let same = |c: &RunConfiguration| {
            c.kind == RunKind::Junit
                && c.test_class.trim() == made.test_class
                && c.test_method.trim() == made.test_method
                && (!made.test_class.is_empty() || same_path(&c.test_path, &made.test_path))
        };
        self.shared.change_settings(|s| {
            let project = s.projects.entry(key).or_default();
            let config = match project.configurations.iter().find(|c| same(c)) {
                Some(found) => found.clone(),
                None => {
                    project.configurations.push(RunConfiguration {
                        name: title.to_owned(),
                        ..made.clone()
                    });
                    project.configurations = cleaned(std::mem::take(&mut project.configurations));
                    project.configurations.last().cloned().unwrap_or_default()
                }
            };
            project.selected = Some(config.id.clone());
            config
        })
    }

    /// The folder, JDK and options a configuration starts with.
    pub(crate) fn launch_of(&self, config: &RunConfiguration) -> Result<Launch> {
        let working_dir = match config.working_dir.trim() {
            "" => None,
            dir => {
                let path = self.root.join(dir);
                if !path.is_dir() {
                    return Err(HostError::new(
                        ErrorCode::NotFound,
                        format!("working directory {}", path.display()),
                    ));
                }
                Some(path)
            }
        };
        let jdk = match &config.jdk {
            None => None,
            Some(home) => Some(
                sampan_toolchain::jdk::inspect(
                    home,
                    sampan_toolchain::JdkOrigin::Manual,
                    self.shared.machine(),
                )
                .ok_or_else(|| {
                    HostError::new(ErrorCode::NoJdk, format!("there is no JDK in {}", home.display()))
                })?,
            ),
        };
        Ok(Launch {
            config: Some(config.id.clone()),
            name: config.name.clone(),
            args: config.args.clone(),
            vm_args: config.vm_args.clone(),
            profiles: if matches!(config.kind, RunKind::SpringBoot | RunKind::Junit) {
                config.profiles.clone()
            } else {
                String::new()
            },
            env: config.env.clone(),
            working_dir,
            jdk,
            build_first: config.build_first,
        })
    }

    /// The module in a folder of the project, or `None` for the whole project.
    fn module_at(&self, folder: &str) -> Result<Option<usize>> {
        let folder = folder.trim().trim_matches(['/', '\\']);
        if folder.is_empty() {
            return Ok(None);
        }
        let dir = self.root.join(folder);
        let snapshot = self.snapshot();
        let found = snapshot.reactor.modules.iter().find(|m| same_dir(&m.dir, &dir));
        found
            .map(|m| Some(m.id))
            .ok_or_else(|| HostError::not_found(format!("the module in {folder}")))
    }

    /// What the test runner is asked to run.
    fn test_request(&self, config: &RunConfiguration) -> Result<TestRequest> {
        let class = config.test_class.trim();
        let path = self
            .root
            .join(config.test_path.trim().trim_start_matches(['/', '\\']));
        if class.is_empty() {
            if !path.exists() {
                return Err(HostError::not_found(path.display().to_string()));
            }
            // A file: its classes, those inside of others run with them.
            let tests = if path.is_file() {
                let marks = self.test_marks(&path, std::fs::read_to_string(&path)?);
                let classes: Vec<&str> = marks
                    .iter()
                    .filter(|m| m.method.is_empty())
                    .map(|m| m.class_name.as_str())
                    .collect();
                let inside = |name: &str| classes.iter().any(|o| name.starts_with(&format!("{o}$")));
                let tests: Vec<TestId> = classes
                    .iter()
                    .filter(|name| !inside(name))
                    .map(|name| TestId {
                        class_name: (*name).to_owned(),
                        method: String::new(),
                        params: String::new(),
                    })
                    .collect();
                if tests.is_empty() {
                    return Err(HostError::new(ErrorCode::NoTests, "there are no tests here"));
                }
                tests
            } else {
                Vec::new()
            };
            return Ok(TestRequest {
                path: path.to_string_lossy().into_owned(),
                tests,
            });
        }
        let file = match path.is_file() {
            true => path,
            false => self
                .source_of_class(class)
                .ok_or_else(|| HostError::not_found(class))?,
        };
        let method = config.test_method.trim();
        let (method, params) = match method.split_once('(') {
            Some((name, rest)) => (name.trim(), rest.trim_end_matches(')').trim()),
            None => (method, ""),
        };
        Ok(TestRequest {
            path: file.to_string_lossy().into_owned(),
            tests: vec![TestId {
                class_name: class.to_owned(),
                method: method.to_owned(),
                params: params.split(',').map(str::trim).collect::<Vec<_>>().join(","),
            }],
        })
    }
}

/// The configuration that runs what a request asks for, if one can.
pub(crate) fn for_tests(root: &Path, request: &TestRequest) -> Option<RunConfiguration> {
    let path = Path::new(&request.path);
    let relative = path.strip_prefix(root).ok()?;
    let test_path = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let made = RunConfiguration {
        kind: RunKind::Junit,
        temporary: true,
        test_path,
        ..RunConfiguration::default()
    };
    match &request.tests[..] {
        [] => Some(made),
        [one] => Some(RunConfiguration {
            test_class: one.class_name.clone(),
            test_method: match (one.method.as_str(), one.params.as_str()) {
                (method, "") => method.to_owned(),
                (method, params) => format!("{method}({params})"),
            },
            ..made
        }),
        // All classes of a file.
        many if many.iter().all(|t| t.method.is_empty()) && path.is_file() => Some(made),
        _ => None,
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let tidy = |p: &str| p.trim().replace('\\', "/").trim_matches('/').to_owned();
    tidy(a) == tidy(b)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || std::fs::canonicalize(a)
            .ok()
            .zip(std::fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> RunConfiguration {
        RunConfiguration {
            name: name.to_owned(),
            ..RunConfiguration::default()
        }
    }

    #[test]
    fn ids_and_names_are_unique() {
        let list = vec![
            RunConfiguration {
                id: "c4".to_owned(),
                ..named("Shop")
            },
            named("Shop"),
            RunConfiguration {
                id: "c4".to_owned(),
                ..named("  ")
            },
            RunConfiguration {
                kind: RunKind::Maven,
                command: " clean install ".to_owned(),
                ..named("")
            },
        ];
        let clean = cleaned(list);
        let ids: Vec<&str> = clean.iter().map(|c| c.id.as_str()).collect();
        let names: Vec<&str> = clean.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(ids, ["c4", "c5", "c6", "c7"]);
        assert_eq!(names, ["Shop", "Shop (2)", "Unnamed", "mvn clean install"]);
    }

    #[test]
    fn keeps_only_the_newest_temporary_ones() {
        let mut list: Vec<RunConfiguration> = (0..7)
            .map(|i| RunConfiguration {
                temporary: true,
                ..named(&format!("T{i}"))
            })
            .collect();
        list.insert(1, named("Kept"));
        let names: Vec<String> = cleaned(list).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Kept", "T2", "T3", "T4", "T5", "T6"]);
    }

    #[test]
    fn bounds_and_environment() {
        let mut env = BTreeMap::new();
        env.insert(" A ".to_owned(), "1".to_owned());
        env.insert(String::new(), "2".to_owned());
        let clean = cleaned(vec![RunConfiguration {
            kind: RunKind::Remote,
            host: " ".to_owned(),
            port: 0,
            env,
            jdk: Some(PathBuf::new()),
            ..named("")
        }]);
        let c = &clean[0];
        assert_eq!(
            (c.host.as_str(), c.port, c.name.as_str()),
            ("localhost", 5005, "localhost:5005")
        );
        assert_eq!(c.env.keys().collect::<Vec<_>>(), ["A"]);
        assert_eq!(c.jdk, None);
    }

    #[test]
    fn a_class_is_named_by_its_simple_name() {
        let options = RunOptions {
            profiles: "dev".to_owned(),
            ..RunOptions::default()
        };
        let c = RunConfiguration::for_class("shop.app.Shop$Inner", true, options);
        assert_eq!(
            (c.name.as_str(), c.kind, c.temporary),
            ("Inner", RunKind::SpringBoot, true)
        );
    }
}
