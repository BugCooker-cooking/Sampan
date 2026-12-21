//! The databases that the configuration of a project names.
//!
//! Every property with a JDBC address counts, whatever it is called: the one
//! of Spring, those of Druid, `dynamic-datasource` and Quartz, and `jdbc.url`
//! in a file of its own. The user and the password are next to it or above it.
//! Nothing is run for this; what only the program can know stays open.

use crate::bundle;
use crate::config::{Format, format_of, properties, yaml};
use crate::files::decode;
use crate::index::Index;
use sampan_database::Address;
use sampan_database::kind::{self, Kind};
use sampan_maven::{Module, Reactor};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// More than this is data, not configuration.
const MAX_SIZE: u64 = 1 << 20;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// Stays the same as long as the property is called the same.
    pub id: String,
    pub url: String,
    pub user: Option<String>,
    pub password: Option<String>,
    /// The password is written in a way that only the program can read.
    pub is_encrypted: bool,
    /// The class of the driver, if one is named.
    pub driver: String,
    pub path: PathBuf,
    /// The line of the property, counted from 0.
    pub line: u32,
    pub key: String,
    /// The profiles it takes, separated by commas.
    pub profile: String,
    pub module: Option<usize>,
    /// The program uses it when it is started without any options.
    pub is_active: bool,
    /// Only tests use it.
    pub is_for_tests: bool,
    /// Names that have no value in the project.
    pub missing: Vec<String>,
}

/// Looks up the value of a variable.
pub type Lookup<'o> = &'o dyn Fn(&str) -> Option<String>;

/// What is known apart from the files.
pub struct Outside<'o> {
    /// From `--name=value` and `-Dname=value` in the options of the program.
    pub given: Vec<(String, String)>,
    /// The environment of the program, and then that of the computer.
    pub variables: Vec<Lookup<'o>>,
    /// The folder of the project.
    pub root: &'o Path,
}

impl Outside<'_> {
    fn get(&self, name: &str) -> Option<String> {
        let wanted = normal(name);
        let given = self.given.iter().find(|(n, _)| normal(n) == wanted);
        if let Some((_, value)) = given {
            return Some(value.clone());
        }
        let variable = |name: &str| self.variables.iter().find_map(|get| get(name));
        // Spring looks for `db.host` as `DB_HOST` too.
        let plain: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect();
        variable(name).or_else(|| variable(&plain.to_uppercase()))
    }
}

/// Spring takes `jdbc-url`, `jdbcUrl` and `JDBC_URL` for the same name.
fn normal(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Debug, Clone, Default)]
struct Setting {
    name: String,
    value: String,
    /// Where its key is.
    at: usize,
}

/// A file, or one document of a YAML file.
struct Page {
    path: Arc<Path>,
    text: Arc<str>,
    settings: Vec<Setting>,
    /// When it counts. Empty is always.
    profile: String,
    module: Option<usize>,
    is_for_tests: bool,
    /// Spring reads it by itself.
    is_spring: bool,
}

impl Page {
    /// Later ones have the last word.
    fn rank(&self) -> (bool, bool, bool, bool, Arc<Path>) {
        let path = self.path.to_string_lossy();
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let folder = self.path.parent().and_then(Path::file_name);
        (
            !self.profile.is_empty(),
            !name.starts_with("bootstrap"),
            folder.is_some_and(|f| f == "config"),
            path.ends_with(".properties"),
            self.path.clone(),
        )
    }

    fn counts_with(&self, profiles: &[&str]) -> bool {
        self.profile.is_empty()
            || self.profile.split([',', '|']).any(|term| {
                let has = |name: &str| match name.trim().trim_matches(['(', ')']).strip_prefix('!') {
                    Some(name) => !profiles.contains(&name.trim()),
                    None => profiles.contains(&name.trim().trim_matches(['(', ')'])),
                };
                term.split('&').all(has)
            })
    }

    /// The profiles it asks for by name.
    fn names(&self) -> impl Iterator<Item = &str> {
        self.profile
            .split([',', '|', '&'])
            .map(|p| p.trim().trim_matches(['(', ')']))
            .filter(|p| !p.is_empty() && !p.starts_with('!'))
    }
}

/// What a YAML value says.
fn yaml_value(text: &str, entry: &yaml::Entry) -> String {
    let Some(range) = entry.value.clone() else {
        return String::new();
    };
    let written = &text[range.clone()];
    if let Some(rest) = written.strip_prefix(['|', '>']) {
        if !rest
            .trim_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '+')
            .is_empty()
        {
            return written.to_owned();
        }
        let lines = text[range.end..entry.end.max(range.end)].lines().map(str::trim);
        let lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
        return lines.join(if written.starts_with('|') { "\n" } else { " " });
    }
    if let Some(inside) = written.strip_prefix('\'').and_then(|w| w.strip_suffix('\'')) {
        return inside.replace("''", "'");
    }
    if let Some(inside) = written.strip_prefix('"').and_then(|w| w.strip_suffix('"')) {
        return bundle::unescape(inside);
    }
    if matches!(written, "~" | "null") {
        return String::new();
    }
    written.to_owned()
}

/// The settings of a text, by document.
fn settings_of(text: &str, format: Format) -> Vec<Vec<Setting>> {
    match format {
        Format::Yaml => {
            let entries = yaml::entries(text);
            let parents: HashSet<usize> = entries.iter().filter_map(|e| e.parent).collect();
            let count = entries.iter().map(|e| e.document).max().map_or(0, |d| d + 1);
            let mut documents = vec![Vec::new(); count];
            for (i, entry) in entries.iter().enumerate() {
                if !parents.contains(&i) {
                    documents[entry.document].push(Setting {
                        name: entry.name.clone(),
                        value: yaml_value(text, entry),
                        at: entry.key.start,
                    });
                }
            }
            documents
        }
        Format::Properties => {
            let lines = properties::lines(text).into_iter().map(|line| {
                let raw = line.value.clone().map_or("", |v| &text[v.start..line.end]);
                Setting {
                    name: properties::key_name(text, &line),
                    value: bundle::unescape(&raw.replace("\r\n", "\n")).trim_end().to_owned(),
                    at: line.key.start,
                }
            });
            // `#---` starts another document since Spring Boot 2.4, which is rare.
            vec![lines.collect()]
        }
    }
}

fn pages(index: &Index, reactor: &Reactor) -> Vec<Page> {
    let mut out = Vec::new();
    for path in index.files() {
        let format = match path.extension().and_then(|e| e.to_str()) {
            Some("yml" | "yaml") => Format::Yaml,
            Some("properties") => Format::Properties,
            _ => continue,
        };
        let name = path.to_string_lossy();
        let is_spring = format_of(&name).is_some();
        if std::fs::metadata(path).map_or(true, |m| m.len() > MAX_SIZE) {
            continue;
        }
        let Some((text, _)) = std::fs::read(path).ok().and_then(decode) else {
            continue;
        };
        if !is_spring && !text.contains("jdbc:") {
            continue;
        }
        let module = reactor.module_of(path);
        let is_for_tests = module.is_some_and(|m| {
            let mut folders = m.test_resources.iter().map(|r| &r.dir).chain(&m.test_sources);
            folders.any(|dir| path.starts_with(dir))
        }) || path.components().any(|c| c.as_os_str() == "test");
        let of_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| is_spring)
            .and_then(|s| s.split_once('-'))
            .map(|(_, profile)| profile.to_owned());
        let text: Arc<str> = text.into();
        for settings in settings_of(&text, format) {
            let inside = settings.iter().find(|s| {
                matches!(
                    normal(&s.name).as_str(),
                    "spring.config.activate.onprofile" | "spring.profiles" | "spring.profiles[0]"
                )
            });
            let profile = inside.map(|s| s.value.clone()).filter(|_| is_spring);
            out.push(Page {
                path: path.clone(),
                text: text.clone(),
                profile: profile.or_else(|| of_name.clone()).unwrap_or_default(),
                settings,
                module: module.map(|m| m.id),
                is_for_tests,
                is_spring,
            });
        }
    }
    out.sort_by_key(Page::rank);
    out
}

/// Where a value has been found.
#[derive(Clone, Copy)]
struct Place<'p> {
    page: &'p Page,
    setting: &'p Setting,
}

/// The settings a program sees with certain profiles.
struct World<'w> {
    settings: HashMap<String, Place<'w>>,
    /// Their names, in the order of the files.
    order: Vec<String>,
    outside: &'w Outside<'w>,
    module: Option<&'w Module>,
    /// The other files with the same profiles, for names that come from elsewhere.
    others: Vec<&'w Page>,
    /// The profiles whose files have been needed so far.
    used: RefCell<BTreeSet<String>>,
    missing: RefCell<Vec<String>>,
}

impl<'w> World<'w> {
    fn new(
        pages: impl Iterator<Item = &'w Page>,
        module: Option<&'w Module>,
        others: Vec<&'w Page>,
        outside: &'w Outside<'w>,
    ) -> Self {
        let mut world = World {
            settings: HashMap::new(),
            order: Vec::new(),
            outside,
            module,
            others,
            used: RefCell::default(),
            missing: RefCell::default(),
        };
        for page in pages {
            for setting in &page.settings {
                let name = normal(&setting.name);
                let place = Place { page, setting };
                if world.settings.insert(name.clone(), place).is_none() {
                    world.order.push(name);
                }
            }
        }
        world
    }

    fn note(&self, place: Place) {
        self.used
            .borrow_mut()
            .extend(place.page.names().map(str::to_owned));
    }

    /// The value of a property, with everything in it filled in.
    fn value(&self, name: &str, depth: u32) -> Option<String> {
        let normal = normal(name);
        if let Some(value) = self.outside.get(name) {
            return Some(value);
        }
        if let Some(place) = self.settings.get(&normal) {
            self.note(*place);
            return Some(self.filled(&place.setting.value, depth));
        }
        let elsewhere = self.others.iter().rev().find_map(|page| {
            let mut settings = page.settings.iter();
            settings.find(|s| self::normal(&s.name) == normal)
        });
        if let Some(setting) = elsewhere {
            return Some(self.filled(&setting.value, depth));
        }
        self.module?.properties.get(name).cloned()
    }

    /// Fills in `${name}`, `${name:default}` and `@name@`.
    fn filled(&self, text: &str, depth: u32) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("${") {
            let Some((inside, after)) = braces(&rest[start + 2..]) else {
                break;
            };
            out.push_str(&rest[..start]);
            let (name, default) = split_default(inside);
            let name = if name.contains("${") {
                self.filled(name, depth + 1)
            } else {
                name.to_owned()
            };
            let value = if depth < 8 {
                self.value(name.trim(), depth + 1)
            } else {
                None
            };
            match (value, default) {
                (Some(value), _) => out.push_str(&value),
                (None, Some(default)) => out.push_str(&self.filled(default, depth + 1)),
                (None, None) => {
                    let mut missing = self.missing.borrow_mut();
                    if !missing.contains(&name) {
                        missing.push(name.clone());
                    }
                    out.push_str(&format!("${{{name}}}"));
                }
            }
            rest = after;
        }
        out.push_str(rest);
        self.filled_by_maven(&out)
    }

    /// `@name@` is filled in by Maven while it copies the file.
    fn filled_by_maven(&self, text: &str) -> String {
        let Some(module) = self.module.filter(|_| text.contains('@')) else {
            return text.to_owned();
        };
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('@') {
            let after = &rest[start + 1..];
            let value = after.find('@').and_then(|end| {
                let value = module.properties.get(&after[..end])?;
                Some((value, &after[end + 1..]))
            });
            match value {
                Some((value, after)) => {
                    out.push_str(&rest[..start]);
                    out.push_str(value);
                    rest = after;
                }
                None => {
                    out.push_str(&rest[..=start]);
                    rest = after;
                }
            }
        }
        out + rest
    }

    /// A property beside another one, or further up: `spring.datasource.username`
    /// also counts for `spring.datasource.druid.url`.
    fn beside(&self, key: &str, names: &[&str]) -> Option<String> {
        let (mut above, last) = key.rsplit_once('.').unwrap_or(("", key));
        let last = normal(last);
        let stem = last.strip_suffix("url").unwrap_or("");
        let is_there = |name: &str| self.settings.contains_key(&normal(name));
        loop {
            let full = |name: String| {
                if above.is_empty() {
                    name
                } else {
                    format!("{above}.{name}")
                }
            };
            let candidates = names
                .iter()
                .map(|name| full(format!("{stem}{name}")))
                .chain(names.iter().map(|name| full((*name).to_owned())));
            // The environment can have what the files do not mention.
            for name in candidates {
                if is_there(&name) || !above.is_empty() && self.outside.get(&name).is_some() {
                    return self.value(&name, 0);
                }
            }
            above = above.rsplit_once('.')?.0;
            if above == "spring" {
                return None;
            }
        }
    }

    /// All databases it names.
    fn databases(&self) -> Vec<Found> {
        let mut out = Vec::new();
        for name in &self.order {
            let place = self.settings[name];
            let (key, written) = (&place.setting.name, &place.setting.value);
            let last = key.rsplit('.').next().unwrap_or(key);
            // Those of containers have names that only mean something in there.
            let is_variable = last.contains('_') && !last.contains(char::is_lowercase);
            let can_be = written.contains("jdbc:") || written.contains("${") && normal(last).ends_with("url");
            if !can_be || is_variable && key != last {
                continue;
            }
            self.used.borrow_mut().clear();
            self.missing.borrow_mut().clear();
            let Some(value) = self.value(key, 0) else { continue };
            let value = value.trim();
            if !value.to_lowercase().starts_with("jdbc:") || !is_useful(value) {
                continue;
            }
            let (url, user, password) = kind::without_login(value);
            let user = user.or_else(|| self.beside(key, &["username", "user", "userid"]));
            let password = password.or_else(|| self.beside(key, &["password", "pwd", "passwd", "pass"]));
            let driver = self.beside(key, &["driverclassname", "driver", "driverclass"]);
            let options = self.beside(key, &["connectionproperties"]).unwrap_or_default();
            let is_encrypted = options.contains("config.decrypt=true")
                || password.as_deref().is_some_and(|p| {
                    let p = p.trim();
                    p.starts_with("ENC(") || p.starts_with("{cipher}") || p.contains("${")
                });
            let used = self.used.borrow();
            out.push(Found {
                id: String::new(),
                url: self.anchored(&url),
                user,
                password: password.filter(|_| !is_encrypted),
                is_encrypted,
                driver: driver.filter(|d| d.contains('.')).unwrap_or_default(),
                path: place.page.path.to_path_buf(),
                line: line_of(&place.page.text, place.setting.at),
                key: key.clone(),
                profile: used.iter().cloned().collect::<Vec<_>>().join(","),
                module: place.page.module,
                is_active: false,
                is_for_tests: place.page.is_for_tests,
                missing: self.missing.borrow().clone(),
            });
        }
        out
    }

    /// A database in a file: programs look for it from the folder they are
    /// started in, which is the project, or else the module.
    fn anchored(&self, url: &str) -> String {
        let mut address = Address::parse(url);
        if !address.kind.is_embedded() || !address.host.is_empty() || address.is_in_memory() {
            return url.to_owned();
        }
        let (scheme, path) = match address.database.strip_prefix("file:") {
            Some(path) => ("file:", path),
            None => ("", address.database.as_str()),
        };
        if path.is_empty()
            || path.starts_with(['~', ':'])
            || path.contains(':')
            || Path::new(path).is_absolute()
        {
            return url.to_owned();
        }
        let path = path.strip_prefix("./").unwrap_or(path);
        let exists = |base: &Path| {
            let whole = base.join(path);
            let with = |ending: &str| {
                let mut name = whole.clone().into_os_string();
                name.push(ending);
                Path::new(&name).exists()
            };
            ["", ".mv.db", ".h2.db", ".script"].iter().any(|e| with(e))
        };
        let of_module = self.module.map(|m| m.dir.as_path());
        let root = self.outside.root;
        let base = match of_module {
            Some(dir) if !exists(root) && exists(dir) => dir,
            _ => root,
        };
        address.database = format!("{scheme}{}", base.join(path).display());
        address.url()
    }
}

/// Some addresses lead to another file, or to a container that does not run.
fn is_useful(url: &str) -> bool {
    let url = kind::plain(url).to_lowercase();
    !["jdbc:shardingsphere:", "jdbc:tc:", "jdbc:aws-wrapper:"]
        .iter()
        .any(|s| url.starts_with(s))
}

/// What is in front of the brace that closes, and what comes after it.
fn braces(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some((&text[..i], &text[i + 1..])),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `name:default`. A name can have another placeholder in it.
fn split_default(inside: &str) -> (&str, Option<&str>) {
    let mut depth = 0;
    for (i, c) in inside.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ':' if depth == 0 => return (&inside[..i], Some(&inside[i + 1..])),
            _ => {}
        }
    }
    (inside, None)
}

fn line_of(text: &str, at: usize) -> u32 {
    text[..at].matches('\n').count() as u32
}

/// Two addresses for the same data.
fn same(a: &Found, b: &Found) -> bool {
    let key = |f: &Found| {
        let Address {
            kind,
            host,
            port,
            database,
            ..
        } = Address::parse(&f.url);
        let host = match host.to_lowercase().as_str() {
            "localhost" | "" => "127.0.0.1".to_owned(),
            host => host.to_owned(),
        };
        // Those that are only understood as a whole are compared as a whole.
        let whole = (kind == Kind::Other || database.is_empty()).then(|| f.url.clone());
        (kind, host, port.or(kind.port()), database, whole)
    };
    key(a) == key(b) && (a.user == b.user || b.user.is_none())
}

/// All databases that the files of a project name, the most likely first.
pub fn search(index: &Index, reactor: &Reactor, outside: &Outside) -> Vec<Found> {
    let pages = pages(index, reactor);
    let mut out: Vec<Found> = Vec::new();
    let mut add = |found: Vec<Found>, is_active: bool, folder: &dyn Fn(&Found) -> String| {
        for mut f in found {
            f.is_active = is_active;
            f.id = format!("{}:{}", folder(&f), normal(&f.key));
            if !f.profile.is_empty() {
                f.id.push(':');
                f.id.push_str(&f.profile);
            }
            if !out.iter().any(|o| same(o, &f) || o.id == f.id) {
                out.push(f);
            }
        }
    };
    let others = |profiles: &[&str]| -> Vec<&Page> {
        let all = pages.iter().filter(|p| !p.is_for_tests);
        all.filter(|p| p.counts_with(profiles)).collect()
    };
    // Each module with a configuration is a program, or a part of one.
    let mut homes: BTreeMap<(bool, Option<usize>), Vec<&Page>> = BTreeMap::new();
    for page in pages.iter().filter(|p| p.is_spring) {
        homes
            .entry((page.is_for_tests, page.module))
            .or_default()
            .push(page);
    }
    for ((for_tests, module), own) in &homes {
        let module = module.map(|m| &reactor.modules[m]);
        // Tests also see the files of the program.
        let of_program = homes.get(&(false, module.map(|m| m.id))).filter(|_| *for_tests);
        let visible: Vec<&Page> = of_program.into_iter().flatten().chain(own).copied().collect();
        let world = |profiles: &[&str]| {
            let chosen = visible.iter().filter(|p| p.counts_with(profiles)).copied();
            World::new(chosen, module, others(profiles), outside)
        };
        let names = |world: &World, key: &str| -> Vec<String> {
            let listed = (0..8).map_while(|i| world.value(&format!("{key}[{i}]"), 0));
            let all: Vec<String> = world.value(key, 0).into_iter().chain(listed).collect();
            all.iter()
                .flat_map(|v| v.split(','))
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty() && !v.contains("${"))
                .collect()
        };
        let plain = world(&[]);
        let mut active = names(&plain, "spring.profiles.include");
        active.extend(names(&plain, "spring.profiles.active"));
        drop(plain);
        let folder = |_: &Found| {
            let dir = module.map_or(outside.root, |m| m.dir.as_path());
            relative(dir, outside.root)
        };
        let only_own = |found: Vec<Found>| -> Vec<Found> {
            found
                .into_iter()
                .filter(|f| f.is_for_tests == *for_tests)
                .collect()
        };
        let active: Vec<&str> = active.iter().map(String::as_str).collect();
        add(only_own(world(&active).databases()), !for_tests, &folder);
        let profiles: BTreeSet<&str> = visible.iter().flat_map(|p| p.names()).collect();
        for profile in profiles.into_iter().filter(|p| !active.contains(p)) {
            let found = world(&[profile]).databases();
            let its_own = found
                .into_iter()
                .filter(|f| f.profile.split(',').any(|p| p == profile))
                .collect();
            add(only_own(its_own), false, &folder);
        }
    }
    // The rest are files that something else reads.
    for page in pages.iter().filter(|p| !p.is_spring) {
        let module = page.module.map(|m| &reactor.modules[m]);
        let world = World::new(std::iter::once(page), module, others(&[]), outside);
        let folder = |_: &Found| relative(&page.path, outside.root);
        add(world.databases(), false, &folder);
    }
    out.sort_by_key(|f| (f.is_for_tests, !f.is_active));
    out
}

/// A path in the project, the same on every system.
fn relative(path: &Path, root: &Path) -> String {
    let rest = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
    if rest.is_empty() {
        ".".to_owned()
    } else {
        rest.replace('\\', "/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Files {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        index: Index,
        reactor: Reactor,
    }

    fn project(files: &[(&str, &str)]) -> Files {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap().join("shop");
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Files {
            index: Index::scan(&root),
            reactor: Reactor::default(),
            _tmp: tmp,
            root,
        }
    }

    impl Files {
        fn found(&self, given: &[(&str, &str)], variables: &[(&str, &str)]) -> Vec<Found> {
            let own = |text: &&str| (*text).to_owned();
            let variable = |name: &str| variables.iter().find(|(n, _)| *n == name).map(|(_, v)| own(v));
            let outside = Outside {
                given: given.iter().map(|(n, v)| (own(n), own(v))).collect(),
                variables: vec![&variable],
                root: &self.root,
            };
            search(&self.index, &self.reactor, &outside)
        }

        fn plain(&self) -> Vec<Found> {
            self.found(&[], &[])
        }
    }

    fn login(f: &Found) -> (&str, &str) {
        (
            f.user.as_deref().unwrap_or("-"),
            f.password.as_deref().unwrap_or("-"),
        )
    }

    const RESOURCES: &str = "src/main/resources";

    #[test]
    fn profiles_fill_in_what_the_main_file_leaves_open() {
        let main = format!("{RESOURCES}/application.yml");
        let dev = format!("{RESOURCES}/application-dev.yml");
        let prod = format!("{RESOURCES}/application-prod.yml");
        let files = project(&[
            (
                &main,
                "spring:\n  profiles:\n    active: dev\n  datasource:\n    url: jdbc:mysql://${db.host}:3306/shop?useSSL=false\n    username: root\n    password: ${db.password:secret}\n",
            ),
            (&dev, "db:\n  host: localhost\n"),
            (&prod, "db:\n  host: 10.0.0.8\n  password: ENC(abc)\n"),
        ]);
        let found = files.plain();
        let shown: Vec<_> = found
            .iter()
            .map(|f| (f.url.as_str(), f.profile.as_str(), f.is_active, f.is_encrypted))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "jdbc:mysql://localhost:3306/shop?useSSL=false",
                    "dev",
                    true,
                    false
                ),
                (
                    "jdbc:mysql://10.0.0.8:3306/shop?useSSL=false",
                    "prod",
                    false,
                    true
                ),
            ]
        );
        assert_eq!(login(&found[0]), ("root", "secret"));
        assert_eq!((found[1].password.as_deref(), found[1].line), (None, 4));
        assert_eq!(found[0].id, ".:spring.datasource.url:dev");

        let by_option = files.found(&[("db.host", "db1")], &[]);
        assert_eq!(by_option[0].url, "jdbc:mysql://db1:3306/shop?useSSL=false");
        let by_variable = files.found(&[], &[("DB_HOST", "db2"), ("SPRING_DATASOURCE_USERNAME", "app")]);
        assert_eq!(by_variable[0].url, "jdbc:mysql://db2:3306/shop?useSSL=false");
        assert_eq!(login(&by_variable[0]).0, "app");
    }

    #[test]
    fn several_databases_of_druid_and_the_like() {
        let druid = format!("{RESOURCES}/application-druid.yml");
        let files = project(&[
            (
                &format!("{RESOURCES}/application.yml"),
                "spring:\n  profiles:\n    active: druid\n",
            ),
            (
                &druid,
                "spring:\n  datasource:\n    driverClassName: com.mysql.cj.jdbc.Driver\n    druid:\n      username: reader\n      master:\n        url: jdbc:mysql://localhost:3306/ry?a=b\n        username: root\n        password: 'it''s'\n      slave:\n        enabled: false\n        url:\n        username:\n      report:\n        jdbc-url: \"jdbc:mysql://127.0.0.1:3306/report\"\n",
            ),
        ]);
        let found = files.plain();
        assert_eq!(found.len(), 2, "an empty address is none: {found:#?}");
        assert_eq!(login(&found[0]), ("root", "it's"));
        assert_eq!(login(&found[1]), ("reader", "-"));
        assert_eq!(found[1].key, "spring.datasource.druid.report.jdbc-url");
        assert_eq!(found[0].driver, "com.mysql.cj.jdbc.Driver");
    }

    #[test]
    fn files_of_older_projects() {
        let files = project(&[
            (
                "src/main/resources/jdbc.properties",
                "# the database\njdbc.driver=com.mysql.jdbc.Driver\njdbc.url=jdbc:mysql\\://localhost:3306/crm?useUnicode=true\\\n  &characterEncoding=utf8\njdbc.username=root\njdbc.password=\n",
            ),
            (
                "src/main/resources/quartz.properties",
                "org.quartz.dataSource.jobs.URL=jdbc:oracle:thin:@10.1.1.1:1521:orcl\norg.quartz.dataSource.jobs.user=job\norg.quartz.dataSource.jobs.password=job1\n",
            ),
            (
                "docker-compose.yml",
                "services:\n  app:\n    environment:\n      SPRING_DATASOURCE_URL: jdbc:mysql://mysql:3306/crm\n",
            ),
            ("src/main/resources/messages.properties", "a=b\n"),
        ]);
        let found = files.plain();
        assert_eq!(found.len(), 2, "{found:#?}");
        assert_eq!(
            found[0].url,
            "jdbc:mysql://localhost:3306/crm?useUnicode=true&characterEncoding=utf8"
        );
        assert_eq!(login(&found[0]), ("root", ""), "an empty password is one");
        assert_eq!(found[0].driver, "com.mysql.jdbc.Driver");
        assert_eq!(login(&found[1]), ("job", "job1"));
        assert_eq!(found[0].id, "src/main/resources/jdbc.properties:jdbc.url");
    }

    #[test]
    fn documents_lists_and_names_without_a_value() {
        let files = project(&[
            (
                &format!("{RESOURCES}/application.yml"),
                "app: 1\n---\nspring:\n  config:\n    activate:\n      on-profile: test | ci\n  datasource:\n    url: ${DB_URL}\n    username: ${DB_USER:sa}\n---\nspring.config.activate.on-profile: local\nspring.datasource.url: ${DB_URL:jdbc:postgresql://localhost/shop?user=me&password=x%40y}\n",
            ),
            (
                &format!("{RESOURCES}/sharding.yaml"),
                "dataSources:\n  - url: jdbc:mysql://a/one\n    username: u1\n  - url: jdbc:mysql://b/two\n    username: u2\n",
            ),
        ]);
        let found = files.plain();
        let urls: Vec<&str> = found.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "jdbc:postgresql://localhost/shop",
                "jdbc:mysql://a/one",
                "jdbc:mysql://b/two"
            ],
            "what nobody knows is left out"
        );
        assert_eq!(login(&found[0]), ("me", "x@y"));
        assert_eq!((login(&found[1]).0, login(&found[2]).0), ("u1", "u2"));
        let known = files.found(&[], &[("DB_URL", "jdbc:mysql://c/three")]);
        assert_eq!(known[0].url, "jdbc:mysql://c/three");
        assert_eq!(login(&known[0]).0, "sa");

        let half = project(&[(
            &format!("{RESOURCES}/application.yml"),
            "spring.datasource.url: jdbc:mysql://${DB_HOST}/shop\n",
        )]);
        assert_eq!(half.plain()[0].missing, ["DB_HOST"]);
    }

    #[test]
    fn files_are_looked_for_where_the_program_starts() {
        let files = project(&[
            (
                &format!("{RESOURCES}/application.properties"),
                "a.url=jdbc:sqlite:data/shop.db\nb.url=jdbc:h2:file:./data/h2;MODE=MySQL\nc.url=jdbc:h2:mem:test\nd.url=jdbc:h2:~/test\n",
            ),
            ("data/shop.db", ""),
        ]);
        let urls: Vec<String> = files.plain().into_iter().map(|f| f.url).collect();
        let at = |path: &str| files.root.join(path).display().to_string();
        assert_eq!(
            urls,
            [
                format!("jdbc:sqlite:{}", at("data/shop.db")),
                format!("jdbc:h2:file:{};MODE=MySQL", at("data/h2")),
                "jdbc:h2:mem:test".to_owned(),
                "jdbc:h2:~/test".to_owned(),
            ]
        );
    }
}
