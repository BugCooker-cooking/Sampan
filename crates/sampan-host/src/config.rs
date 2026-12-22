//! Spring Boot's configuration files: `application.yml`,
//! `application.properties` and those of profiles. What can be written in them
//! comes from the metadata in the jars, the project's `@ConfigurationProperties`
//! classes and its `@Value("${…}")`. Nothing is guessed: a key is only called
//! unknown where every key around it is known.

pub mod code;
pub(crate) mod documents;
pub mod metadata;
pub mod properties;
pub mod yaml;

use crate::files::{byte_offset, decode};
use crate::index::Index;
use crate::nav::{Cursor, Hover, Location, Usages, span_at, subtypes, usage};
use crate::project::{Classes, Project, Snapshot, View};
use crate::search::TextMatch;
use code::Code;
use metadata::{Known, Metadata, Property, Source, element, is_map, map_value, relaxed, short_type};
use parking_lot::Mutex;
use sampan_java::decl::{MemberKind, Span, TypeKind};
use sampan_java::library::Archive;
use sampan_java::types::{Found, Types};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::SystemTime;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Yaml,
    Properties,
}

/// How Spring Boot reads a file, if it reads its configuration from it.
pub fn format_of(path: &str) -> Option<Format> {
    let name = path.rsplit(['/', '\\']).next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    let is_spring = ["application", "bootstrap"].iter().any(|n| {
        stem.strip_prefix(n)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    });
    match extension {
        _ if !is_spring => None,
        "yml" | "yaml" => Some(Format::Yaml),
        "properties" => Some(Format::Properties),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfigCompletions {
    /// Where what has been typed starts, in UTF-16 units.
    pub from: usize,
    pub items: Vec<ConfigItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConfigItemKind {
    Key,
    Value,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfigItem {
    pub label: String,
    /// The type of a key, or what a value means.
    pub detail: String,
    pub description: String,
    pub default_value: Option<String>,
    /// It should not be used any more. What to use instead, which may be nothing.
    pub deprecated: Option<String>,
    pub kind: ConfigItemKind,
    /// Takes the place of what has been typed.
    pub insert: String,
    /// Where the key goes instead, when a key above it is already in the
    /// file. What has been typed is removed then.
    pub elsewhere: Option<Addition>,
    /// Where the cursor ends up, in UTF-16 units into the text that is added.
    pub cursor: usize,
    /// There are values to choose from next.
    pub has_values: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Addition {
    /// In UTF-16 units of the text that was asked about.
    pub at: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConfigProblemKind {
    /// Set twice.
    Duplicate,
    /// Nothing reads it, though everything around it is known.
    Unknown,
    Deprecated,
    /// Deprecated so long ago that it does nothing any more.
    Removed,
    NotBoolean,
    NotNumber,
    /// Not one of the values in `detail`.
    NotOneOf,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfigProblem {
    pub span: Span,
    pub kind: ConfigProblemKind,
    /// The key, or the value that is wrong.
    pub name: String,
    /// What to use instead, or what can be written there.
    pub detail: String,
    pub is_error: bool,
}

/// The metadata of a jar, as of when it was changed last.
type JarNotes = (Option<SystemTime>, Option<Arc<Metadata>>);

/// All keys a module can see, as long as its code and libraries stay the same.
type KnownFor = (Weak<Index>, Weak<Classes>, Arc<Known>);

/// What has been read before, until the jars or the code change.
#[derive(Default)]
pub struct Cache {
    jars: Mutex<HashMap<PathBuf, JarNotes>>,
    code: Mutex<Option<(Weak<Index>, Arc<Code>)>>,
    /// By module, if the file is in one.
    known: Mutex<HashMap<Option<usize>, KnownFor>>,
}

impl Cache {
    fn jar(&self, archive: &Archive) -> Option<Arc<Metadata>> {
        let name = [
            "META-INF/spring-configuration-metadata.json",
            "META-INF/additional-spring-configuration-metadata.json",
        ]
        .into_iter()
        .find(|n| archive.notes.iter().any(|m| &**m == *n))?;
        let modified = std::fs::metadata(&archive.path).and_then(|m| m.modified()).ok();
        if let Some((when, read)) = self.jars.lock().get(&archive.path)
            && *when == modified
        {
            return read.clone();
        }
        let read = archive
            .entry(name)
            .and_then(|b| Metadata::parse(&b))
            .map(Arc::new);
        self.jars
            .lock()
            .insert(archive.path.clone(), (modified, read.clone()));
        read
    }
}

/// Everything one question needs.
struct Context<'a> {
    project: &'a Project,
    snapshot: &'a Snapshot,
    known: Arc<Known>,
    code: Arc<Code>,
    path: &'a Path,
    text: &'a str,
    /// The values of the enums looked up so far.
    enums: RefCell<HashMap<String, Option<Vec<String>>>>,
}

fn utf16(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

impl Project {
    fn config_code(&self, snapshot: &Snapshot) -> Arc<Code> {
        if let Some((index, code)) = &*self.config.code.lock()
            && index.as_ptr() == Arc::as_ptr(&snapshot.index)
        {
            return code.clone();
        }
        let code = Arc::new(code::read(snapshot));
        *self.config.code.lock() = Some((Arc::downgrade(&snapshot.index), code.clone()));
        code
    }

    /// What is known for the module of a file.
    fn config_known(&self, snapshot: &Snapshot, path: &Path) -> (Arc<Known>, Arc<Code>) {
        let code = self.config_code(snapshot);
        let module = snapshot.reactor.module_of(path).map(|m| m.id);
        if let Some((index, classes, known)) = self.config.known.lock().get(&module)
            && index.as_ptr() == Arc::as_ptr(&snapshot.index)
            && classes.as_ptr() == Arc::as_ptr(&snapshot.classes)
        {
            return (known.clone(), code);
        }
        // The project's own classes first, the keys of `@Value` last: what the
        // jars say about a key is more than an `@Value` knows.
        let mut sources = vec![code.classes.clone()];
        let visible = module.and_then(|m| snapshot.classes.visible.get(m));
        for (i, archive) in snapshot.classes.library.archives.iter().enumerate() {
            if visible.is_none_or(|v| v.contains(&(i as u32)))
                && let Some(found) = self.config.jar(archive)
            {
                sources.push(found);
            }
        }
        sources.push(code.values.clone());
        let known = Arc::new(Known::new(&sources));
        let stamp = (Arc::downgrade(&snapshot.index), Arc::downgrade(&snapshot.classes));
        self.config
            .known
            .lock()
            .insert(module, (stamp.0, stamp.1, known.clone()));
        (known, code)
    }

    fn config_context<'a>(&'a self, snapshot: &'a Snapshot, at: &'a Cursor) -> Context<'a> {
        let path = Path::new(&at.path);
        let (known, code) = self.config_known(snapshot, path);
        Context {
            project: self,
            snapshot,
            known,
            code,
            path,
            text: &at.text,
            enums: RefCell::default(),
        }
    }

    pub fn config_complete(&self, at: &Cursor) -> ConfigCompletions {
        let snapshot = self.snapshot();
        let offset = byte_offset(&at.text, at.offset);
        let c = self.config_context(&snapshot, at);
        let (from, items) = match format_of(&at.path) {
            Some(Format::Yaml) => c.yaml_items(offset),
            Some(Format::Properties) => c.properties_items(offset),
            None => (offset, Vec::new()),
        };
        ConfigCompletions {
            from: utf16(&at.text, from),
            items,
        }
    }

    /// What a key of a configuration file means.
    pub(crate) fn config_hover(&self, at: &Cursor) -> Option<Hover> {
        let snapshot = self.snapshot();
        let offset = byte_offset(&at.text, at.offset);
        let (name, key) = key_at(&at.text, format_of(&at.path)?, offset)?;
        let c = self.config_context(&snapshot, at);
        c.hover(&name, span_at(&at.text, key.start, key.len()))
    }

    /// What `${key}` in Java means.
    pub(crate) fn placeholder_hover(&self, at: &Cursor) -> Option<Hover> {
        let offset = byte_offset(&at.text, at.offset);
        let (name, key) = placeholder_at(&at.text, offset)?;
        let snapshot = self.snapshot();
        let c = self.config_context(&snapshot, at);
        c.hover(&name, span_at(&at.text, key.start, key.len()))
    }

    /// From a key to the code that reads it.
    pub(crate) fn config_definition(&self, at: &Cursor) -> Vec<Location> {
        let snapshot = self.snapshot();
        let offset = byte_offset(&at.text, at.offset);
        let Some((name, _)) = format_of(&at.path).and_then(|f| key_at(&at.text, f, offset)) else {
            return Vec::new();
        };
        let c = self.config_context(&snapshot, at);
        c.declarations(&name)
    }

    /// From `${key}` in Java to where the key is set. `None` if there is no
    /// such key under the cursor.
    pub(crate) fn placeholder_definition(&self, at: &Cursor) -> Option<Vec<Location>> {
        let offset = byte_offset(&at.text, at.offset);
        let (name, _) = placeholder_at(&at.text, offset)?;
        let snapshot = self.snapshot();
        let set = settings_of(&snapshot.index, &name);
        let found: Vec<Location> = set
            .iter()
            .map(|(path, text, range)| Location {
                path: path.to_string_lossy().into_owned(),
                library_type: None,
                span: span_at(text, range.start, range.len()),
                title: name.clone(),
                container: file_name(path),
            })
            .collect();
        if !found.is_empty() {
            return Some(found);
        }
        let c = self.config_context(&snapshot, at);
        Some(
            c.declarations(&name)
                .into_iter()
                .filter(|l| l.path != at.path)
                .collect(),
        )
    }

    /// Where a key is set and read: in a configuration file, or `${key}` in Java.
    pub(crate) fn config_references(&self, at: &Cursor) -> Option<Usages> {
        let offset = byte_offset(&at.text, at.offset);
        let (name, _) = match format_of(&at.path) {
            Some(format) => key_at(&at.text, format, offset)?,
            None => placeholder_at(&at.text, offset)?,
        };
        let snapshot = self.snapshot();
        let c = self.config_context(&snapshot, at);
        let wanted = relaxed(&name);
        let mut matches: Vec<TextMatch> = settings_of(&snapshot.index, &name)
            .iter()
            .map(|(path, text, range)| usage(&path.to_string_lossy(), text, range.clone()))
            .collect();
        let mut texts: HashMap<Arc<Path>, Option<String>> = HashMap::new();
        let mut code_place = |source: &Source, matches: &mut Vec<TextMatch>| {
            let Source::Code { path, offset, length } = source else {
                return;
            };
            let text = texts
                .entry(path.clone())
                .or_insert_with(|| decode(std::fs::read(path).ok()?).map(|d| d.0));
            if let Some(text) = text {
                matches.push(usage(&path.to_string_lossy(), text, *offset..offset + length));
            }
        };
        for (key, source) in &c.code.usages {
            if relaxed(key) == wanted {
                code_place(source, &mut matches);
            }
        }
        if let Some(p) = c.known.property(&name)
            && c.code.classes.properties.iter().any(|own| own.source == p.source)
        {
            code_place(&p.source, &mut matches);
        }
        Some(Usages { title: name, matches })
    }

    pub fn config_problems(&self, at: &Cursor) -> Vec<ConfigProblem> {
        let Some(format) = format_of(&at.path) else {
            return Vec::new();
        };
        let snapshot = self.snapshot();
        let c = self.config_context(&snapshot, at);
        let mut checker = Checker {
            c: &c,
            problems: Vec::new(),
        };
        match format {
            Format::Yaml => checker.yaml(),
            Format::Properties => checker.properties(),
        }
        checker.problems
    }

    /// Configuration keys for `${…}` in Java: the typed part, and the names
    /// with their types.
    pub(crate) fn placeholder_keys(&self, at: &Cursor) -> Option<(usize, Vec<(String, String)>)> {
        let offset = byte_offset(&at.text, at.offset);
        let line_start = at.text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let before = &at.text[line_start..offset];
        let open = before.rfind("${")?;
        let typed = &before[open + 2..];
        if !typed
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']'))
        {
            return None;
        }
        let snapshot = self.snapshot();
        let c = self.config_context(&snapshot, at);
        let mut keys: Vec<(String, String)> = c
            .known
            .properties
            .iter()
            .filter(|p| p.deprecation.as_ref().is_none_or(|d| !d.is_error) && fits(typed, &p.name))
            .map(|p| (p.name.clone(), short_type(&p.ty)))
            .collect();
        // What the files set, even if nothing else knows it.
        let mut seen: HashSet<String> = keys.iter().map(|k| relaxed(&k.0)).collect();
        for (path, text) in config_files(&snapshot.index) {
            for (name, _) in all_keys(&text, format_of(&path.to_string_lossy())) {
                if fits(typed, &name) && seen.insert(relaxed(&name)) {
                    keys.push((name, String::new()));
                }
            }
        }
        Some((utf16(&at.text, line_start + open + 2), keys))
    }
}

/// Whether what was typed can stand for a name: its letters in order, case
/// and dashes aside.
fn fits(typed: &str, name: &str) -> bool {
    let mut name = name
        .chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase);
    typed
        .chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .all(|t| name.any(|n| n == t))
}

/// What a key is for, and why it should not be used any more.
fn explained(p: &Property) -> String {
    let reason = p.deprecation.as_ref().map_or("", |d| d.reason.trim());
    match (p.description.trim(), reason) {
        (description, "") => description.to_owned(),
        ("", reason) => reason.to_owned(),
        (description, reason) => format!("{description}\n\n{reason}"),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The key of a configuration file under the cursor, with its whole name.
fn key_at(text: &str, format: Format, offset: usize) -> Option<(String, Range<usize>)> {
    match format {
        Format::Yaml => yaml::entries(text)
            .into_iter()
            .find(|e| e.key.start <= offset && offset <= e.key.end)
            .map(|e| (e.name, e.key)),
        Format::Properties => properties::lines(text)
            .into_iter()
            .find(|l| l.key.start <= offset && offset <= l.key.end)
            .map(|l| (properties::key_name(text, &l), l.key)),
    }
}

/// `${key}` in Java under the cursor.
fn placeholder_at(text: &str, offset: usize) -> Option<(String, Range<usize>)> {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    let line = &text[line_start..line_end];
    code::placeholders(line)
        .into_iter()
        .map(|(key, _)| line_start + key.start..line_start + key.end)
        .find(|key| key.start <= offset && offset <= key.end && !key.is_empty())
        .map(|key| (text[key.clone()].trim().to_owned(), key))
}

/// The configuration files of the project with their texts.
fn config_files(index: &Index) -> Vec<(Arc<Path>, String)> {
    index
        .files()
        .filter(|p| format_of(&p.to_string_lossy()).is_some())
        .filter_map(|p| Some((p.clone(), decode(std::fs::read(p).ok()?)?.0)))
        .collect()
}

/// Every key a text sets, with where it is written.
fn all_keys(text: &str, format: Option<Format>) -> Vec<(String, Range<usize>)> {
    match format {
        Some(Format::Yaml) => yaml::entries(text).into_iter().map(|e| (e.name, e.key)).collect(),
        Some(Format::Properties) => properties::lines(text)
            .into_iter()
            .map(|l| (properties::key_name(text, &l), l.key))
            .collect(),
        None => Vec::new(),
    }
}

/// Where the configuration files set a key.
fn settings_of(index: &Index, name: &str) -> Vec<(Arc<Path>, String, Range<usize>)> {
    let wanted = relaxed(name);
    let mut out = Vec::new();
    for (path, text) in config_files(index) {
        let format = format_of(&path.to_string_lossy());
        for (key, range) in all_keys(&text, format) {
            if relaxed(&key) == wanted {
                out.push((path.clone(), text.clone(), range));
            }
        }
    }
    out
}

/// How a key that ends the line goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Leaf {
    /// `key: `
    Scalar,
    /// A new line below, deeper.
    Map,
    /// A list of objects: `- ` on a new line below.
    Objects,
}

impl Leaf {
    fn suffix(self, indent: usize, unit: usize) -> String {
        match self {
            Leaf::Scalar => " ".to_owned(),
            Leaf::Map => format!("\n{}", " ".repeat(indent + unit)),
            Leaf::Objects => format!("\n{}- ", " ".repeat(indent + unit)),
        }
    }
}

/// A type that is written as one value.
fn is_simple(ty: &str) -> bool {
    ty.starts_with("java.lang.")
        || ty.starts_with("java.time.")
        || ty.starts_with("java.nio.charset.")
        || ty.starts_with("java.net.")
        || ty.starts_with("java.io.File")
        || ty.starts_with("java.nio.file.Path")
        || ty.starts_with("java.util.Locale")
        || ty.starts_with("java.util.TimeZone")
        || ty.starts_with("java.util.regex.")
        || ty.starts_with("java.math.")
        || ty.starts_with("org.springframework.util.unit.")
        || ty.starts_with("org.springframework.core.io.Resource")
        || ty.starts_with("org.springframework.util.MimeType")
        || ty.starts_with("org.springframework.http.MediaType")
        || !ty.contains('.')
}

impl Context<'_> {
    fn view(&self) -> View<'_> {
        View::new(self.snapshot, self.path)
    }

    /// The values an enum has, as Spring would read them: `create-drop`.
    fn enum_values(&self, ty: &str) -> Option<Vec<String>> {
        if !ty.contains('.') || ty.starts_with("java.lang.") || ty.contains('<') {
            return None;
        }
        if let Some(known) = self.enums.borrow().get(ty) {
            return known.clone();
        }
        let found = self.view().find(&ty.replace('$', ".")).and_then(|entry| {
            let constants = entry
                .decl
                .members
                .iter()
                .filter(|m| m.kind == MemberKind::EnumConstant)
                .map(|m| m.name.to_lowercase().replace('_', "-"));
            (entry.decl.kind == TypeKind::Enum).then(|| constants.collect())
        });
        self.enums.borrow_mut().insert(ty.to_owned(), found.clone());
        found
    }

    /// How a key of this type goes on after its colon.
    fn leaf(&self, ty: &str) -> Leaf {
        if is_map(ty) {
            return Leaf::Map;
        }
        match element(ty) {
            Some(e) if !is_simple(e) && self.enum_values(e).is_none() => Leaf::Objects,
            _ => Leaf::Scalar,
        }
    }

    /// Whether there are values to choose from, without listing them.
    fn has_choices(&self, name: &str, ty: &str) -> bool {
        let hint = self.known.hint(name);
        let has_hint = hint.is_some_and(|h| {
            !h.values.is_empty()
                || h.providers.iter().any(|(p, _)| {
                    matches!(
                        p.as_str(),
                        "spring-profile-name" | "class-reference" | "handle-as"
                    )
                })
        });
        let one = element(ty).unwrap_or(ty);
        has_hint
            || matches!(one, "java.lang.Boolean" | "boolean" | "java.nio.charset.Charset")
            || self.enum_values(one).is_some()
    }

    // ---- completion ---------------------------------------------------------

    fn yaml_items(&self, offset: usize) -> (usize, Vec<ConfigItem>) {
        match yaml::place_at(self.text, offset) {
            None => (offset, Vec::new()),
            Some(yaml::Place::Value { name, typed }) => (typed.start, self.values(&name, &self.text[typed])),
            Some(yaml::Place::Key {
                parent,
                typed,
                indent,
                document,
            }) => {
                let line_start = self.text[..offset].rfind('\n').map_or(0, |i| i + 1);
                let line_end = self.text[offset..]
                    .find('\n')
                    .map_or(self.text.len(), |i| offset + i);
                let entries = yaml::entries_without(self.text, line_start);
                // Only the name of a key that is already there changes.
                let renames = self.text[offset..line_end].contains(':');
                let items = self.yaml_keys(
                    &entries,
                    &parent,
                    &self.text[typed.clone()],
                    indent,
                    document,
                    renames,
                );
                (typed.start, items)
            }
        }
    }

    fn yaml_keys(
        &self,
        entries: &[yaml::Entry],
        parent: &str,
        typed: &str,
        indent: usize,
        document: usize,
        renames: bool,
    ) -> Vec<ConfigItem> {
        let unit = yaml::indent_unit(entries);
        let set: HashSet<String> = entries
            .iter()
            .filter(|e| e.document == document)
            .map(|e| relaxed(&e.name))
            .collect();
        // Keys with keys below them, which new keys can go into.
        let blocks: HashMap<String, usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.document == document && e.value.is_none())
            .map(|(i, e)| (relaxed(&e.name), i))
            .collect();
        // Below a map, the keys are whatever the map is for.
        if let Some(map) = self.known.map_of(&format!("{parent}.x")) {
            let value_type = map_value(&map.ty).unwrap_or("").to_owned();
            let has_values = self.has_choices(&format!("{}.values", map.name), &value_type);
            return self
                .map_keys(map)
                .into_iter()
                .filter(|(key, _)| fits(typed, key) && !set.contains(&relaxed(&format!("{parent}.{key}"))))
                .map(|(key, description)| {
                    let insert = if renames { key.clone() } else { format!("{key}: ") };
                    ConfigItem {
                        cursor: units(&insert),
                        label: key,
                        detail: short_type(&value_type),
                        description,
                        default_value: None,
                        deprecated: None,
                        kind: ConfigItemKind::Key,
                        insert,
                        elsewhere: None,
                        has_values: has_values && !renames,
                    }
                })
                .collect();
        }
        let depth = if parent.is_empty() {
            0
        } else {
            relaxed(parent).split('.').count()
        };
        let mut items: Vec<ConfigItem> = self
            .known
            .below(parent)
            .filter(|p| !set.contains(&relaxed(&p.name)))
            .filter_map(|p| {
                let segments: Vec<&str> = p.name.split('.').skip(depth).collect();
                let label = segments.join(".");
                if segments.is_empty() || !fits(typed, &label) {
                    return None;
                }
                let plan = if renames {
                    Plan::here(label.clone())
                } else {
                    let leaf = self.leaf(&p.ty);
                    plan_yaml(self.text, entries, &blocks, parent, &segments, indent, unit, leaf)
                };
                Some(self.key_item(p, label, plan, !renames))
            })
            .collect();
        items.sort_by_key(|i| i.deprecated.is_some());
        items
    }

    fn key_item(&self, p: &Property, label: String, plan: Plan, ask_values: bool) -> ConfigItem {
        ConfigItem {
            label,
            detail: short_type(&p.ty),
            description: explained(p),
            default_value: p.default.clone(),
            deprecated: p.deprecation.as_ref().map(|d| d.replacement.clone()),
            kind: ConfigItemKind::Key,
            insert: plan.insert,
            elsewhere: plan.elsewhere,
            cursor: plan.cursor,
            has_values: ask_values && self.leaf(&p.ty) == Leaf::Scalar && self.has_choices(&p.name, &p.ty),
        }
    }

    fn properties_items(&self, offset: usize) -> (usize, Vec<ConfigItem>) {
        match properties::place_at(self.text, offset) {
            None => (offset, Vec::new()),
            Some(properties::Place::Value { name, typed }) => {
                (typed.start, self.values(&name, &self.text[typed]))
            }
            Some(properties::Place::Key { typed }) => {
                let line_start = self.text[..typed.start].rfind('\n').map_or(0, |i| i + 1);
                let line_end = self.text[offset..]
                    .find('\n')
                    .map_or(self.text.len(), |i| offset + i);
                let set: HashSet<String> = properties::lines(self.text)
                    .iter()
                    .filter(|l| l.key.start < line_start || l.key.start > line_end)
                    .map(|l| relaxed(&properties::key_name(self.text, l)))
                    .collect();
                let typed_text = &self.text[typed.clone()];
                let renames = self.text[offset..line_end].contains(['=', ':']);
                // `logging.level.` goes on with the names of loggers.
                if let Some(map) = self.known.map_of(typed_text) {
                    let has_values =
                        self.has_choices(&format!("{}.values", map.name), map_value(&map.ty).unwrap_or(""));
                    let items = self
                        .map_keys(map)
                        .into_iter()
                        .map(|(key, description)| (format!("{}.{key}", map.name), description))
                        .filter(|(name, _)| fits(typed_text, name) && !set.contains(&relaxed(name)))
                        .map(|(name, description)| {
                            let insert = if renames { name.clone() } else { format!("{name}=") };
                            ConfigItem {
                                cursor: units(&insert),
                                label: name,
                                detail: short_type(map_value(&map.ty).unwrap_or("")),
                                description,
                                default_value: None,
                                deprecated: None,
                                kind: ConfigItemKind::Key,
                                insert,
                                elsewhere: None,
                                has_values: has_values && !renames,
                            }
                        })
                        .collect();
                    return (typed.start, items);
                }
                let mut items: Vec<ConfigItem> = self
                    .known
                    .properties
                    .iter()
                    .filter(|p| !set.contains(&relaxed(&p.name)) && fits(typed_text, &p.name))
                    .map(|p| {
                        let insert = if renames {
                            p.name.clone()
                        } else {
                            format!("{}=", p.name)
                        };
                        self.key_item(p, p.name.clone(), Plan::here(insert), !renames)
                    })
                    .collect();
                items.sort_by_key(|i| i.deprecated.is_some());
                (typed.start, items)
            }
        }
    }

    /// The keys a map can have: from hints, and the names of loggers.
    fn map_keys(&self, map: &Property) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        if let Some(hint) = self.known.hint(&format!("{}.keys", map.name)) {
            out.extend(hint.values.iter().cloned());
            if hint.providers.iter().any(|(name, _)| name == "logger-name") {
                let mut packages: BTreeSet<String> =
                    self.snapshot.index.packages().map(str::to_owned).collect();
                packages.extend(library_packages(
                    &self.snapshot.classes,
                    self.snapshot.reactor.module_of(self.path).map(|m| m.id),
                ));
                out.extend(packages.into_iter().map(|p| (p, String::new())));
            }
        }
        out
    }

    /// Values for a key, with what they mean.
    fn value_choices(&self, name: &str) -> Vec<(String, String)> {
        let map = self.known.map_of(name);
        let property = self.known.property(name);
        let mut ty = match (property, map) {
            (Some(p), _) => p.ty.clone(),
            (None, Some(m)) => map_value(&m.ty).unwrap_or("").to_owned(),
            (None, None) => String::new(),
        };
        let hint = match (property, map) {
            (Some(_), _) => self.known.hint(name),
            (None, Some(m)) => self.known.hint(&format!("{}.values", m.name)),
            (None, None) => None,
        };
        let mut out: Vec<(String, String)> = Vec::new();
        if let Some(hint) = hint {
            out.extend(hint.values.iter().cloned());
            for (provider, target) in &hint.providers {
                match (provider.as_str(), target) {
                    ("handle-as", Some(target)) => ty = target.clone(),
                    ("spring-profile-name", _) => out.extend(
                        profiles(&self.snapshot.index)
                            .into_iter()
                            .map(|p| (p, String::new())),
                    ),
                    ("class-reference", Some(target)) => {
                        out.extend(self.classes(target).into_iter().map(|c| (c, String::new())))
                    }
                    _ => {}
                }
            }
        }
        let ty = element(&ty).unwrap_or(&ty).to_owned();
        match ty.as_str() {
            "java.lang.Boolean" | "boolean" => {
                out.extend(["true", "false"].map(|v| (v.to_owned(), String::new())))
            }
            "java.nio.charset.Charset" => out
                .extend(["UTF-8", "ISO-8859-1", "US-ASCII", "UTF-16"].map(|v| (v.to_owned(), String::new()))),
            _ => out.extend(
                self.enum_values(&ty)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|v| (v, String::new())),
            ),
        }
        let mut seen = HashSet::new();
        out.retain(|(v, _)| seen.insert(v.to_lowercase()));
        out
    }

    fn values(&self, name: &str, typed: &str) -> Vec<ConfigItem> {
        let typed = typed.trim_start_matches(['"', '\'']);
        // In a list, only the last item is being written.
        let typed = typed.rsplit(',').next().unwrap_or(typed).trim_start();
        self.value_choices(name)
            .into_iter()
            .filter(|(value, _)| fits(typed, value))
            .map(|(value, description)| ConfigItem {
                cursor: units(&value),
                insert: value.clone(),
                label: value,
                detail: String::new(),
                description,
                default_value: None,
                deprecated: None,
                kind: ConfigItemKind::Value,
                elsewhere: None,
                has_values: false,
            })
            .collect()
    }

    /// Classes that implement `target`: those a jar offers as a service, and
    /// those of the project.
    fn classes(&self, target: &str) -> Vec<String> {
        let module = self.snapshot.reactor.module_of(self.path).map(|m| m.id);
        let visible = module.and_then(|m| self.snapshot.classes.visible.get(m));
        let service = format!("META-INF/services/{target}");
        let mut out = BTreeSet::new();
        for (i, archive) in self.snapshot.classes.library.archives.iter().enumerate() {
            if visible.is_some_and(|v| !v.contains(&(i as u32)))
                || !archive.notes.iter().any(|n| **n == *service)
            {
                continue;
            }
            let Some(bytes) = archive.entry(&service) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            for line in text.lines() {
                let class = line.split('#').next().unwrap_or("").trim();
                if !class.is_empty() {
                    out.insert(class.to_owned());
                }
            }
        }
        out.extend(
            subtypes(self.snapshot, target)
                .into_iter()
                .map(|t| t.decl.name.clone()),
        );
        out.into_iter().collect()
    }

    // ---- what a key means ---------------------------------------------------

    fn hover(&self, name: &str, span: Span) -> Option<Hover> {
        let source_name = |source: &Source| match source {
            Source::Type(t) => t.rsplit('.').next().unwrap_or(t).to_owned(),
            Source::Code { path, .. } => file_name(path),
            Source::Unknown => String::new(),
        };
        let hover = |signature: String, p: &Property| Hover {
            signature,
            container: source_name(&p.source),
            doc: explained(p),
            span,
            default_value: p.default.clone(),
            deprecated: p.deprecation.as_ref().map(|d| d.replacement.clone()),
        };
        if let Some(p) = self.known.property(name) {
            let ty = short_type(&p.ty);
            let signature = if ty.is_empty() {
                p.name.clone()
            } else {
                format!("{}: {ty}", p.name)
            };
            return Some(hover(signature, p));
        }
        if let Some(map) = self.known.map_of(name) {
            let mut shown = hover(
                format!("{name}: {}", short_type(map_value(&map.ty).unwrap_or(""))),
                map,
            );
            shown.default_value = None;
            return Some(shown);
        }
        let group = self.known.group(name);
        (group.is_some() || self.known.has_below(name)).then(|| Hover {
            signature: name.to_owned(),
            container: group.map(|g| source_name(&g.source)).unwrap_or_default(),
            doc: String::new(),
            span,
            default_value: None,
            deprecated: None,
        })
    }

    /// Where a key is read and declared.
    fn declarations(&self, name: &str) -> Vec<Location> {
        let wanted = relaxed(name);
        let mut sources: Vec<(&Source, String)> = self
            .code
            .usages
            .iter()
            .filter(|(key, _)| relaxed(key) == wanted)
            .map(|(key, source)| (source, key.clone()))
            .collect();
        let declared = self
            .known
            .property(name)
            .or_else(|| self.known.map_of(name))
            .map(|p| (&p.source, p.name.clone()))
            .or_else(|| self.known.group(name).map(|g| (&g.source, g.name.clone())));
        if let Some((source, key)) = declared
            && !sources.iter().any(|(s, _)| *s == source)
        {
            sources.push((source, key));
        }
        sources
            .into_iter()
            .filter_map(|(source, key)| self.location_of(source, &key))
            .collect()
    }

    fn location_of(&self, source: &Source, name: &str) -> Option<Location> {
        match source {
            Source::Code { path, offset, length } => {
                let text = decode(std::fs::read(path).ok()?)?.0;
                Some(Location {
                    path: path.to_string_lossy().into_owned(),
                    library_type: None,
                    span: span_at(&text, *offset, *length),
                    title: name.to_owned(),
                    container: file_name(path),
                })
            }
            Source::Type(ty) => {
                let entry = self.view().find(ty)?;
                // The field or the setter for the last part of the name.
                let last = relaxed(name.rsplit('.').next().unwrap_or(name));
                let setter = format!("set{last}");
                let index = entry
                    .decl
                    .members
                    .iter()
                    .position(|m| m.kind == MemberKind::Field && relaxed(&m.name) == last)
                    .or_else(|| {
                        entry
                            .decl
                            .members
                            .iter()
                            .position(|m| m.kind == MemberKind::Method && m.name.to_lowercase() == setter)
                    });
                Some(match index {
                    Some(index) => self.project.locate_member(&Found {
                        owner: entry,
                        index,
                        generics: Default::default(),
                    }),
                    None => self.project.locate_type(&entry),
                })
            }
            Source::Unknown => None,
        }
    }
}

/// Packages of the jars a module uses, three levels deep, for the names of loggers.
fn library_packages(classes: &Classes, module: Option<usize>) -> BTreeSet<String> {
    let visible = module.and_then(|m| classes.visible.get(m));
    let mut out = BTreeSet::new();
    for (i, archive) in classes.library.archives.iter().enumerate() {
        if visible.is_some_and(|v| !v.contains(&(i as u32)))
            || archive.notes.is_empty() && archive.path.ends_with("modules")
        {
            continue;
        }
        for name in archive.type_names() {
            let parts: Vec<&str> = name
                .split('.')
                .take_while(|p| p.starts_with(char::is_lowercase))
                .take(3)
                .collect();
            if parts.len() >= 2 {
                out.insert(parts.join("."));
            }
        }
    }
    out
}

/// The profiles that have files of their own: `dev` for `application-dev.yml`.
fn profiles(index: &Index) -> BTreeSet<String> {
    index
        .files()
        .filter_map(|p| {
            let path = p.to_string_lossy();
            format_of(&path)?;
            let stem = p.file_stem()?.to_str()?;
            let (_, profile) = stem.split_once('-')?;
            Some(profile.to_owned())
        })
        .collect()
}

/// What choosing a key does.
#[derive(Debug, Clone)]
struct Plan {
    insert: String,
    cursor: usize,
    elsewhere: Option<Addition>,
}

impl Plan {
    fn here(insert: String) -> Plan {
        Plan {
            cursor: units(&insert),
            insert,
            elsewhere: None,
        }
    }
}

/// A key below `parent`, written as YAML: nested, and into the keys above it
/// if they are already in the file, since YAML must not have them twice.
#[allow(clippy::too_many_arguments)]
fn plan_yaml(
    text: &str,
    entries: &[yaml::Entry],
    blocks: &HashMap<String, usize>,
    parent: &str,
    segments: &[&str],
    indent: usize,
    unit: usize,
    leaf: Leaf,
) -> Plan {
    let join = |part: &[&str]| {
        let tail = part.join(".");
        if parent.is_empty() {
            tail
        } else {
            format!("{parent}.{tail}")
        }
    };
    let base = (1..segments.len())
        .rev()
        .find_map(|i| Some((i, *blocks.get(&relaxed(&join(&segments[..i])))?)));
    let Some((i, at)) = base else {
        let mut insert = String::new();
        for (k, segment) in segments.iter().enumerate() {
            if k > 0 {
                insert.push('\n');
                insert.push_str(&" ".repeat(indent + k * unit));
            }
            insert.push_str(segment);
            insert.push(':');
        }
        insert.push_str(&leaf.suffix(indent + (segments.len() - 1) * unit, unit));
        return Plan::here(insert);
    };
    let entry = &entries[at];
    let child = entries
        .iter()
        .find(|e| e.parent == Some(at))
        .map_or(entry.indent + unit, |e| e.indent);
    let mut added = String::new();
    for (k, segment) in segments[i..].iter().enumerate() {
        added.push('\n');
        added.push_str(&" ".repeat(child + k * unit));
        added.push_str(segment);
        added.push(':');
    }
    added.push_str(&leaf.suffix(child + (segments.len() - i - 1) * unit, unit));
    Plan {
        insert: String::new(),
        cursor: units(&added),
        elsewhere: Some(Addition {
            at: utf16(text, entry.end),
            text: added,
        }),
    }
}

// ---- problems ----------------------------------------------------------------

struct Checker<'c, 'a> {
    c: &'c Context<'a>,
    problems: Vec<ConfigProblem>,
}

impl Checker<'_, '_> {
    fn add(
        &mut self,
        range: Range<usize>,
        kind: ConfigProblemKind,
        name: &str,
        detail: String,
        is_error: bool,
    ) {
        let text = self.c.text;
        let line_end = text[range.start..]
            .find('\n')
            .map_or(range.end, |i| (range.start + i).min(range.end));
        self.problems.push(ConfigProblem {
            span: span_at(text, range.start, line_end - range.start),
            kind,
            name: name.to_owned(),
            detail,
            is_error,
        });
    }

    fn yaml(&mut self) {
        let text = self.c.text;
        let entries = yaml::entries(text);
        let mut seen: HashMap<(usize, String), usize> = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            if let Some(&first) = seen.get(&(e.document, e.name.clone())) {
                // The same key in the same place is refused when Spring starts.
                let same = entries[first].parent == e.parent
                    && text[entries[first].key.clone()] == text[e.key.clone()];
                self.add(
                    e.key.clone(),
                    ConfigProblemKind::Duplicate,
                    &e.name,
                    String::new(),
                    same,
                );
                continue;
            }
            seen.insert((e.document, e.name.clone()), i);
            let has_children = entries.get(i + 1).is_some_and(|next| next.parent == Some(i));
            self.key(&e.name, e.key.clone(), e.value.clone(), has_children);
        }
    }

    fn properties(&mut self) {
        let text = self.c.text;
        let mut seen = HashSet::new();
        for line in properties::lines(text) {
            let name = properties::key_name(text, &line);
            if !seen.insert(relaxed(&name)) {
                self.add(
                    line.key.clone(),
                    ConfigProblemKind::Duplicate,
                    &name,
                    String::new(),
                    false,
                );
                continue;
            }
            self.key(&name, line.key.clone(), line.value.clone(), false);
        }
    }

    fn key(&mut self, name: &str, key: Range<usize>, value: Option<Range<usize>>, has_children: bool) {
        let known = self.c.known.clone();
        // A key with keys below it is not the property of the same name.
        if has_children && (known.has_below(name) || known.group(name).is_some()) {
            return;
        }
        if let Some(p) = known.property(name) {
            if let Some(d) = &p.deprecation {
                let kind = if d.is_error {
                    ConfigProblemKind::Removed
                } else {
                    ConfigProblemKind::Deprecated
                };
                self.add(key.clone(), kind, name, d.replacement.clone(), d.is_error);
            }
            if let Some(value) = value {
                self.value(&p.ty.clone(), value);
            }
            return;
        }
        if let Some(map) = known.map_of(name) {
            if let (Some(value), Some(ty)) = (value, map_value(&map.ty)) {
                self.value(ty, value);
            }
            return;
        }
        if has_children || known.has_below(name) || known.group(name).is_some() {
            return;
        }
        let Some((parent, _)) = name.rsplit_once('.') else {
            return;
        };
        if !parent.ends_with(']') && known.group(parent).is_some_and(|g| g.is_closed) {
            self.add(key, ConfigProblemKind::Unknown, name, String::new(), false);
        }
    }

    fn value(&mut self, ty: &str, range: Range<usize>) {
        let written = yaml::unquote(&self.c.text[range.clone()]).trim();
        let is_special = written.starts_with(['|', '>', '&', '*', '!', '[', '{']);
        if written.is_empty() || written.contains("${") || is_special {
            return;
        }
        let (one, items): (&str, Vec<&str>) = match element(ty) {
            Some(e) => (e, written.split(',').map(str::trim).collect()),
            None if is_map(ty) => return,
            None => (ty, vec![written]),
        };
        let is_boolean = |v: &str| {
            matches!(
                v.to_lowercase().as_str(),
                "true" | "false" | "on" | "off" | "yes" | "no" | "y" | "n" | "1" | "0"
            )
        };
        let is_integer = |v: &str| {
            let digits = v.trim_start_matches(['-', '+']);
            let hex = digits
                .strip_prefix("0x")
                .or_else(|| digits.strip_prefix("0X"))
                .or_else(|| digits.strip_prefix('#'));
            match hex {
                Some(h) => !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()),
                None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
            }
        };
        let name = self.c.text[range.clone()].to_owned();
        match one {
            "java.lang.Boolean" | "boolean" => {
                if !items.iter().all(|v| is_boolean(v)) {
                    self.add(range, ConfigProblemKind::NotBoolean, &name, String::new(), true);
                }
            }
            "java.lang.Integer"
            | "int"
            | "java.lang.Long"
            | "long"
            | "java.lang.Short"
            | "short"
            | "java.lang.Byte"
            | "byte"
            | "java.math.BigInteger" => {
                if !items.iter().all(|v| is_integer(v)) {
                    self.add(range, ConfigProblemKind::NotNumber, &name, String::new(), true);
                }
            }
            "java.lang.Double" | "double" | "java.lang.Float" | "float" | "java.math.BigDecimal" => {
                if !items.iter().all(|v| v.parse::<f64>().is_ok()) {
                    self.add(range, ConfigProblemKind::NotNumber, &name, String::new(), true);
                }
            }
            _ => {
                let Some(values) = self.c.enum_values(one).filter(|v| !v.is_empty()) else {
                    return;
                };
                let allowed: HashSet<String> = values.iter().map(|v| relaxed(v)).collect();
                // YAML reads `off` as false, and Spring turns it back into OFF.
                let fits = |v: &&str| allowed.contains(&relaxed(v)) || is_boolean(v);
                if !items.iter().all(fits) {
                    self.add(range, ConfigProblemKind::NotOneOf, &name, values.join(", "), true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_reads_these_files() {
        assert_eq!(
            format_of("a/src/main/resources/application.yml"),
            Some(Format::Yaml)
        );
        assert_eq!(format_of("application-dev.yaml"), Some(Format::Yaml));
        assert_eq!(format_of("C:\\p\\bootstrap.properties"), Some(Format::Properties));
        assert_eq!(format_of("applications.yml"), None);
        assert_eq!(format_of("app.properties"), None);
        assert_eq!(format_of("application.xml"), None);
    }

    #[test]
    fn typed_letters_fit_names() {
        assert!(fits("dsurl", "spring.datasource.url"));
        assert!(fits("maxPool", "maximum-pool-size"));
        assert!(fits("", "x"));
        assert!(!fits("xyz", "spring.datasource.url"));
    }

    #[test]
    fn keys_go_where_their_parents_are() {
        let text = "server:\n  port: 80\nspring:\n  datasource:\n    url: x\n  ";
        let entries = yaml::entries(text);
        let blocks: HashMap<String, usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.value.is_none())
            .map(|(i, e)| (relaxed(&e.name), i))
            .collect();
        let plan = plan_yaml(
            text,
            &entries,
            &blocks,
            "spring",
            &["datasource", "username"],
            2,
            2,
            Leaf::Scalar,
        );
        let added = plan.elsewhere.unwrap();
        assert_eq!(plan.insert, "");
        assert_eq!(added.text, "\n    username: ");
        assert_eq!(
            &text[..added.at],
            "server:\n  port: 80\nspring:\n  datasource:\n    url: x"
        );
        let plan = plan_yaml(
            text,
            &entries,
            &blocks,
            "spring",
            &["redis", "host"],
            2,
            2,
            Leaf::Scalar,
        );
        assert_eq!(plan.insert, "redis:\n    host: ");
        assert!(plan.elsewhere.is_none());
        let plan = plan_yaml(
            text,
            &entries,
            &blocks,
            "",
            &["logging", "level"],
            0,
            2,
            Leaf::Map,
        );
        assert_eq!(plan.insert, "logging:\n  level:\n    ");
        let plan = plan_yaml(
            text,
            &entries,
            &blocks,
            "",
            &["server", "address"],
            0,
            4,
            Leaf::Scalar,
        );
        assert_eq!(plan.elsewhere.unwrap().text, "\n  address: ");
    }

    #[test]
    fn placeholders_in_java() {
        let text = "    @Value(\"${jwt.secret:x}\")\n";
        let at = text.find("secret").unwrap();
        assert_eq!(
            placeholder_at(text, at).map(|p| p.0),
            Some("jwt.secret".to_owned())
        );
        assert_eq!(placeholder_at(text, 3), None);
    }
}
