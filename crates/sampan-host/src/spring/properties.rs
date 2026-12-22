//! A preview of Spring Boot's local property sources, low to high priority.
//! Do not load remote imports, process environment, test resources or files
//! outside the project. Preserve locations even for values we conceal.
use super::profiles;
use crate::compile::Patterns;
use crate::config::documents::{braces, normal, settings_of, split_default};
use crate::config::{Format, format_of};
use crate::configs::{RunConfiguration, RunKind};
use crate::files;
use crate::project::Snapshot;
use crate::run::split_args;
use sampan_maven::Module;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use ts_rs::TS;

const MAX_FILES: usize = 256;
const MAX_FILE: usize = 1024 * 1024;
const MAX_BYTES: usize = 8 * MAX_FILE;
const MAX_PROPERTIES: usize = 8192;
const MAX_VALUE: usize = 4096;

#[derive(Debug, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub(super) struct SpringEnvironment {
    pub profiles: Vec<String>,
    known_profiles: BTreeSet<String>,
    properties: Vec<SpringProperty>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct SpringProperty {
    name: String,
    value: Option<String>,
    unresolved: bool,
    sources: Vec<SpringOrigin>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct SpringOrigin {
    kind: SpringOriginKind,
    key: String,
    path: Option<String>,
    line: u32,
    value: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
enum SpringOriginKind {
    File,
    Environment,
    Profile,
    Vm,
    Argument,
    Preview,
}

#[derive(Debug)]
struct Raw {
    kind: SpringOriginKind,
    key: String,
    path: Option<String>,
    line: u32,
    value: String,
}

#[derive(Debug)]
struct Document {
    external: bool,
    folder: PathBuf,
    format: u8,
    profile: Option<String>,
    condition: Option<String>,
    values: Vec<Raw>,
}

fn profile_names(value: &str) -> impl Iterator<Item = &str> {
    value
        .trim()
        .trim_matches(['[', ']'])
        .split(',')
        .map(|s| s.trim().trim_matches(['"', '\'']))
        .filter(|s| profiles::valid_name(s))
}

/// Never serialize a credential to the Spring tool, even in a lower-priority
/// source or through a placeholder. Names are matched in their relaxed form.
pub(super) fn sensitive(key: &str) -> bool {
    let key = normal(&key.replace('_', "."));
    let part = key.rsplit('.').next().unwrap_or_default();
    let compact = key.replace('.', "");
    matches!(
        part,
        "user" | "username" | "login" | "pass" | "pwd" | "key" | "authorization" | "auth" | "cookie"
    ) || [
        "password",
        "passwd",
        "secret",
        "token",
        "credential",
        "privatekey",
        "accesskey",
        "sessionid",
        "authkey",
        "keystore",
        "truststore",
        "clientkey",
        "signingkey",
        "connectionstring",
        "authorization",
        "privatepem",
        "username",
        "apikey",
    ]
    .iter()
    .any(|s| compact.contains(s))
}

fn concealed(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("-----begin ")
        || lower.contains("bearer ")
        || lower.contains("enc(")
        || (lower.contains("://") || lower.starts_with("jdbc:")) && lower.contains('@')
        || lower.split(['?', '&', ';', '\n', ',', '{']).any(|part| {
            part.split_once(['=', ':'])
                .is_some_and(|(name, _)| sensitive(name.trim_matches(['"', '\'', ' '])))
        })
}

/// Only files that would be copied to the classpath root or its config/ folder.
fn folders(module: Option<&Module>, root: &Path) -> Vec<(PathBuf, PathBuf, Patterns)> {
    let Some(module) = module else {
        return vec![(
            root.join("src/main/resources"),
            PathBuf::new(),
            Patterns::new(&[], &[]),
        )];
    };
    module
        .resources
        .iter()
        .map(|resource| {
            (
                resource.dir.to_owned(),
                resource.target_path.as_deref().unwrap_or("").into(),
                Patterns::new(&resource.includes, &resource.excludes),
            )
        })
        .collect()
}

fn documents(
    root: &Path,
    snapshot: &Snapshot,
    module: Option<&Module>,
    config: Option<&RunConfiguration>,
    partial: &mut bool,
) -> Vec<Document> {
    let working = root.join(config.map_or("", |c| c.working_dir.trim()));
    let working = files::resolve(root, &working.to_string_lossy()).ok();
    *partial |= working.is_none();
    let folders = folders(module, root);
    // If multiple resource roots map to the same file, only the first wins.
    let mut resources = BTreeMap::new();
    let mut external = Vec::new();
    for path in snapshot.index.files() {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(format) = format_of(name) else { continue };
        let Some(parent) = path.parent() else { continue };
        if let Some(relative) = working.as_deref().and_then(|dir| parent.strip_prefix(dir).ok())
            && (relative.as_os_str().is_empty()
                || relative.starts_with("config") && relative.components().count() <= 2)
        {
            external.push((true, relative.to_path_buf(), path, format));
            continue;
        }
        for (index, (dir, target, rules)) in folders.iter().enumerate() {
            let Ok(relative) = path.strip_prefix(dir) else {
                continue;
            };
            if !rules.accept(&relative.to_string_lossy().replace('\\', "/")) {
                continue;
            }
            let output = target.join(relative);
            let Some(folder) = output.parent() else { continue };
            if !folder.as_os_str().is_empty() && folder != Path::new("config") {
                continue;
            }
            if resources
                .get(&output)
                .is_none_or(|(priority, _)| index < *priority)
            {
                resources.insert(
                    output.clone(),
                    (index, (false, folder.to_path_buf(), path, format)),
                );
            }
            break;
        }
    }
    let mut pages = Vec::new();
    let mut total = 0;
    let mut count = 0;
    let candidates = resources.into_values().map(|(_, item)| item).chain(external);
    for (i, (external, folder, path, format)) in candidates.enumerate() {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        if !stem.starts_with("application") {
            // Spring Cloud's bootstrap phase is conditional and may be remote.
            *partial = true;
            continue;
        }
        let profile = stem.strip_prefix("application-").map(str::to_owned);
        if i >= MAX_FILES || total >= MAX_BYTES {
            *partial = true;
            break;
        }
        let Some(text) = files::small_text(root, path, MAX_FILE.min(MAX_BYTES - total)) else {
            *partial = true;
            continue;
        };
        total += text.len();
        let lines: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
        for settings in settings_of(&text, format) {
            let mut condition = None;
            let mut values = Vec::new();
            let mut supported = true;
            for setting in settings {
                count += 1;
                if count > MAX_PROPERTIES {
                    *partial = true;
                    return pages;
                }
                let key = normal(&setting.name);
                match key.as_str() {
                    "spring.config.activate.onprofile" | "spring.profiles" => {
                        condition = Some(setting.value);
                        continue;
                    }
                    "spring.config.activate.oncloudplatform" => {
                        supported = false;
                        *partial = true;
                    }
                    "spring.config.import"
                    | "spring.config.location"
                    | "spring.config.name"
                    | "spring.config.additionallocation" => {
                        *partial = true;
                    }
                    _ => {}
                }
                if setting.value.len() > MAX_VALUE || setting.name.len() > 512 {
                    *partial = true;
                    continue;
                }
                values.push(Raw {
                    kind: SpringOriginKind::File,
                    path: Some(path.to_string_lossy().into_owned()),
                    key: setting.name,
                    value: setting.value,
                    line: lines.partition_point(|n| *n < setting.at) as u32,
                });
            }
            if supported && !values.is_empty() {
                pages.push(Document {
                    external,
                    folder: folder.clone(),
                    profile: profile.clone(),
                    condition,
                    values,
                    format: match format {
                        Format::Properties => 2,
                        Format::Yaml => u8::from(path.extension().is_some_and(|e| e == "yaml")),
                    },
                });
            }
        }
    }
    pages
}

fn env_key(key: &str) -> String {
    key.chars()
        .filter(|&c| c != '-')
        .map(|c| if c == '.' { '_' } else { c.to_ascii_uppercase() })
        .collect()
}

/// CLI flags override -D, which override the launch environment. The dedicated
/// Profiles field precedes additional JVM flags in run::java_args.
fn launch(
    config: Option<&RunConfiguration>,
    preview: Option<&str>,
    docs: &[Document],
    partial: &mut bool,
) -> Vec<Raw> {
    let mut args = Vec::new();
    let mut add = |kind, key: &str, value: &str| {
        if key.is_empty() || key.len() > 512 || value.len() > MAX_VALUE || args.len() >= MAX_PROPERTIES {
            *partial = true;
            return;
        }
        args.push(Raw {
            kind,
            key: key.to_owned(),
            value: value.to_owned(),
            path: None,
            line: 0,
        });
    };
    if let Some(config) = config {
        let known = docs
            .iter()
            .flat_map(|d| &d.values)
            .map(|s| s.key.as_str())
            .chain([
                "spring.profiles.active",
                "spring.profiles.include",
                "spring.profiles.default",
                "server.port",
                "server.servlet.context-path",
                "server.ssl.enabled",
                "spring.application.name",
            ]);
        let mut names = HashMap::new();
        for name in known {
            names.insert(env_key(name), name);
            names.insert(name.replace(['.', '-'], "_").to_ascii_uppercase(), name);
        }
        for (name, value) in &config.env {
            if let Some(key) = names.get(name) {
                add(SpringOriginKind::Environment, key, value);
            } else if name.starts_with("SPRING_") || name.starts_with("SERVER_") {
                add(
                    SpringOriginKind::Environment,
                    &name.to_lowercase().replace('_', "."),
                    value,
                );
            }
        }
        if config.kind == RunKind::SpringBoot && !config.profiles.trim().is_empty() {
            add(
                SpringOriginKind::Profile,
                "spring.profiles.active",
                config.profiles.trim(),
            );
        }
        for (s, prefix, kind) in [
            (&config.vm_args, "-D", SpringOriginKind::Vm),
            (&config.args, "--", SpringOriginKind::Argument),
        ] {
            for argument in split_args(s) {
                if let Some(option) = argument.strip_prefix(prefix) {
                    let (key, value) = option.split_once('=').unwrap_or((option, ""));
                    add(kind, key, value);
                }
            }
        }
    }
    if let Some(preview) = preview {
        add(SpringOriginKind::Preview, "spring.profiles.active", preview);
    }
    args
}

struct Values<'a> {
    all: BTreeMap<String, Vec<&'a Raw>>,
    config: Option<&'a RunConfiguration>,
}

#[derive(Debug)]
struct Filled {
    text: String,
    hidden: bool,
    unresolved: bool,
}

impl<'a> Values<'a> {
    fn new(docs: &[&'a Document], args: &'a [Raw], config: Option<&'a RunConfiguration>) -> Self {
        let mut all = BTreeMap::<String, Vec<&Raw>>::new();
        for setting in docs.iter().flat_map(|d| &d.values).chain(args) {
            all.entry(normal(&setting.key)).or_default().push(setting);
        }
        Self { all, config }
    }

    fn expand(&self, name: &str, value: &str, depth: usize, budget: &mut usize) -> Filled {
        let mut filled = Filled {
            text: String::new(),
            hidden: sensitive(name) || concealed(value),
            unresolved: value.starts_with('@') && value.ends_with('@') && value.len() > 2,
        };
        if filled.hidden {
            return filled;
        }
        if depth > 10 || *budget == 0 || value.len() > MAX_VALUE {
            // A cycle or expansion limit could otherwise expose a nested default.
            filled.hidden = true;
            filled.unresolved = true;
            return filled;
        }
        *budget -= 1;
        let mut rest = value;
        while let Some(start) = rest.find("${") {
            let Some((inside, after)) = braces(&rest[start + 2..]) else {
                filled.unresolved = true;
                break;
            };
            filled.text.push_str(&rest[..start]);
            let (raw, default) = split_default(inside);
            let name = raw.trim();
            let value = self
                .all
                .get(&normal(name))
                .and_then(|list| list.last())
                .map(|r| r.value.as_str())
                .or_else(|| {
                    let env = &self.config?.env;
                    env.get(name)
                        .or_else(|| env.get(&env_key(name)))
                        .map(String::as_str)
                })
                .or(default);
            if sensitive(name) {
                filled.hidden = true;
                break;
            }
            if let Some(value) = value {
                let field = self.expand(name, value, depth + 1, budget);
                filled.hidden |= field.hidden;
                filled.unresolved |= field.unresolved;
                filled.text.push_str(&field.text);
            } else {
                filled.text.push_str(&rest[start..rest.len() - after.len()]);
                filled.unresolved = true;
            }
            if filled.hidden || filled.text.len() > MAX_VALUE {
                filled.hidden = true;
                break;
            }
            rest = after;
        }
        filled.text.push_str(rest);
        filled.hidden |= filled.text.len() > MAX_VALUE || concealed(&filled.text);
        filled
    }

    fn names(&self, key: &str, unknown: &mut bool) -> Vec<String> {
        let mut names = Vec::new();
        let mut collect = |raw: &Raw| {
            let value = self.expand(&raw.key, &raw.value, 0, &mut 64);
            let names_here: Vec<_> = profile_names(&value.text).map(str::to_owned).collect();
            if value.hidden || value.unresolved || !value.text.trim().is_empty() && names_here.is_empty() {
                *unknown = true;
            } else {
                names.extend(names_here);
            }
        };
        if let Some(raw) = self.all.get(&normal(key)).and_then(|list| list.last()) {
            collect(raw);
        } else {
            for index in 0..64 {
                let name = format!("{}[{index}]", normal(key));
                let Some(raw) = self.all.get(&name).and_then(|list| list.last()) else {
                    break;
                };
                collect(raw);
            }
        }
        names
    }

    fn profiles(&self, partial: &mut bool) -> Vec<String> {
        let mut unknown = false;
        let mut names = self.names("spring.profiles.include", &mut unknown);
        names.extend(self.names("spring.profiles.active", &mut unknown));
        if names.is_empty() {
            names = self.names("spring.profiles.default", &mut unknown);
        }
        if names.is_empty() {
            names.push("default".into());
        }
        let mut expanded = Vec::new();
        let mut known = HashSet::new();
        names.reverse();
        while let Some(name) = names.pop() {
            if !known.insert(name.clone()) {
                continue;
            }
            if known.len() > 64 {
                *partial = true;
                break;
            }
            let group = self.names(&format!("spring.profiles.group.{name}"), &mut unknown);
            expanded.push(name);
            names.extend(group.into_iter().rev());
        }
        if unknown {
            // A missing launch variable may select a different profile. Do
            // not silently substitute default or apply negated predicates.
            *partial = true;
            Vec::new()
        } else {
            expanded
        }
    }

    fn properties(&self, partial: &mut bool) -> Vec<SpringProperty> {
        let mut total = 0;
        let mut properties = Vec::new();
        for list in self.all.values() {
            let current = list.last().unwrap();
            let value = self.expand(&current.key, &current.value, 0, &mut 64);
            total += value.text.len();
            if total > MAX_BYTES {
                *partial = true;
                break;
            }
            let sources = list
                .iter()
                .rev()
                .map(|raw| {
                    let hidden = value.hidden || self.expand(&raw.key, &raw.value, 0, &mut 64).hidden;
                    SpringOrigin {
                        key: raw.key.clone(),
                        kind: raw.kind,
                        path: raw.path.clone(),
                        line: raw.line,
                        value: (!hidden).then(|| raw.value.clone()),
                    }
                })
                .collect();
            properties.push(SpringProperty {
                name: current.key.clone(),
                value: (!value.hidden).then_some(value.text),
                unresolved: value.unresolved,
                sources,
            });
        }
        properties
    }
}

fn selected<'a>(docs: &'a [Document], profiles: &[String], partial: &mut bool) -> Vec<&'a Document> {
    let rank = |doc: &Document| match &doc.profile {
        Some(name) => profiles.iter().position(|n| n == name).map(|i| i + 1),
        None => Some(0),
    };
    let mut selected = docs
        .iter()
        .filter(|d| {
            if rank(d).is_none() {
                return false;
            }
            let Some(expr) = &d.condition else { return true };
            !profiles.is_empty()
                && profiles::matches(expr, profiles).unwrap_or_else(|| {
                    *partial = true;
                    false
                })
        })
        .collect::<Vec<_>>();
    selected.sort_by_key(|d| (d.external, rank(d), &d.folder, d.format));
    selected
}

pub(super) fn inspect(
    root: &Path,
    snapshot: &Snapshot,
    module: Option<&Module>,
    config: Option<&RunConfiguration>,
    preview: Option<&str>,
    partial: &mut bool,
) -> SpringEnvironment {
    let docs = documents(root, snapshot, module, config, partial);
    let args = launch(config, preview, &docs, partial);
    let base = selected(&docs, &[], partial);
    let base_values = Values::new(&base, &args, config);
    let profiles = base_values.profiles(partial);
    let mut known_profiles: BTreeSet<_> = profiles.iter().cloned().collect();
    for doc in &docs {
        if let Some(name) = &doc.profile
            && profiles::valid_name(name)
        {
            known_profiles.insert(name.to_owned());
        }
        if let Some(condition) = &doc.condition {
            known_profiles.extend(
                condition
                    .split(['!', '&', '|', ',', '(', ')'])
                    .map(str::trim)
                    .filter(|s| profiles::valid_name(s))
                    .map(str::to_owned),
            );
        }
    }
    for key in base_values.all.keys() {
        if let Some(name) = key.strip_prefix("spring.profiles.group.")
            && let Some(name) = name.split('[').next().filter(|s| profiles::valid_name(s))
        {
            known_profiles.insert(name.to_owned());
        }
    }
    let active = selected(&docs, &profiles, partial);
    let values = Values::new(&active, &args, config);
    *partial |= values.all.keys().any(|key| {
        matches!(
            key.as_str(),
            "spring.config.location"
                | "spring.config.name"
                | "spring.config.import"
                | "spring.config.additionallocation"
                | "spring.application.json"
        )
    });
    let properties = values.properties(partial);
    SpringEnvironment {
        profiles,
        known_profiles,
        properties,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use std::fs;

    fn example(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn snapshot(root: &Path) -> Snapshot {
        Snapshot {
            index: Index::scan(root).into(),
            ..Default::default()
        }
    }

    fn property<'a>(env: &'a SpringEnvironment, key: &str) -> &'a SpringProperty {
        env.properties
            .iter()
            .find(|p| p.name == key)
            .unwrap_or_else(|| panic!("{key}"))
    }

    #[test]
    fn preview_composes_profiles_sources_and_hides_secret_values() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        example(
            root,
            "src/main/resources/application.yml",
            "spring:\n  profiles:\n    active: team\n    group:\n      team:\n        - dev\n        - db\nserver:\n  port: 5000\n---\nspring.config.activate.on-profile: dev & !prod\nfeature: yes\n",
        );
        example(
            root,
            "src/main/resources/application-dev.properties",
            "server.port=5001\n",
        );
        example(
            root,
            "src/main/resources/application-db.properties",
            "server.port=5002\n",
        );
        example(
            root,
            "src/test/resources/application.properties",
            "server.port=9000\n",
        );
        example(
            root,
            "application.properties",
            "server.port=7000\n#---\nspring.config.activate.on-profile=dev\nserver.port=7001\n",
        );
        example(
            root,
            "config/application-dev.properties",
            "server.port=8000\napp.url=http://${host:localhost}:${server.port}\ndb.password=SECRET_A\nalias=${db.password}\nother=${SECRET_TOKEN:SECRET_B}\njdbc.url=jdbc:mysql://user:SECRET_C@host/db\n",
        );
        let snap = snapshot(root);
        let mut partial = false;
        let env = inspect(root, &snap, None, None, None, &mut partial);
        assert!(!partial);
        assert_eq!(env.profiles, ["team", "dev", "db"]);
        assert_eq!(
            property(&env, "app.url").value.as_deref(),
            Some("http://localhost:8000")
        );
        assert_eq!(property(&env, "feature").value.as_deref(), Some("yes"));
        let chain = &property(&env, "server.port").sources;
        assert_eq!(
            chain
                .iter()
                .map(|s| s.value.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["8000", "7001", "7000", "5002", "5001", "5000"]
        );
        assert_eq!(chain[1].line, 3);
        for key in ["db.password", "alias", "other", "jdbc.url"] {
            assert!(property(&env, key).value.is_none(), "{key}");
        }
        let json = serde_json::to_string(&env).unwrap();
        for hidden in ["SECRET_A", "SECRET_B", "SECRET_C"] {
            assert!(!json.contains(hidden));
        }

        let env = inspect(root, &snap, None, None, Some("db"), &mut partial);
        assert_eq!(env.profiles, ["db"]);
        assert_eq!(property(&env, "server.port").value.as_deref(), Some("7000"));
        assert!(env.properties.iter().all(|p| p.name != "feature"));
    }

    #[test]
    fn an_unknown_runtime_profile_never_activates_default_or_a_negated_document() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        example(
            root,
            "application.properties",
            "spring.profiles.active=${NOT_SUPPLIED}\n#---\nspring.config.activate.on-profile=!dev\nwrong=secret\n",
        );
        example(root, "application-default.yml", "wrong: activation\n");
        let snap = snapshot(root);
        let mut partial = false;
        let env = inspect(root, &snap, None, None, None, &mut partial);
        assert!(partial);
        assert!(env.profiles.is_empty());
        assert!(env.properties.iter().all(|p| p.name != "wrong"));
    }

    #[test]
    fn args_override_system_properties_and_launch_environment_without_reading_process_env() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        example(
            root,
            "application.properties",
            "server.port=9090\nhost=${HOST_VAR:local}\nsecret.url=${XX}\nuser.home=${HOME}\ncycle=${cycle}\n",
        );
        let snap = snapshot(root);
        let mut config = RunConfiguration {
            kind: RunKind::SpringBoot,
            profiles: "profile".into(),
            vm_args: "-Dserver.port=7004 -Dspring.profiles.active=vm".into(),
            args: "--server.port=7005 --spring.profiles.active=cli".into(),
            ..Default::default()
        };
        config.env.insert("SERVER_PORT".into(), "7003".into());
        config.env.insert("HOST_VAR".into(), "localhost".into());
        let env = inspect(root, &snap, None, Some(&config), None, &mut false);
        assert_eq!(env.profiles, ["cli"]);
        assert_eq!(property(&env, "server.port").sources.len(), 4);
        assert_eq!(property(&env, "server.port").value.as_deref(), Some("7005"));
        assert_eq!(property(&env, "host").value.as_deref(), Some("localhost"));
        assert!(property(&env, "user.home").unresolved);
        assert!(property(&env, "cycle").unresolved);
    }
}
