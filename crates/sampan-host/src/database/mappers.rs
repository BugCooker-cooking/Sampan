//! The SQL that a program gives to MyBatis, in mapper files and in annotations:
//! what can come next in it, what its names stand for, and where its tables are
//! known from.
//!
//! Nobody has to be connected for this. The tables are those of an open
//! connection, or those that were there the last time, or those that the scripts
//! and the classes of the project tell about. Looking at a mapper never opens a
//! connection.

use super::connection::Connection;
use super::mapped::table_name;
use super::parameters::{self, Name, Scope, Shape, shown};
use super::scripts::{OwnTables, PATIENCE};
use super::sources::Source;
use super::statements::{SqlMeaning, Units};
use super::strings;
use crate::files::{byte_offset, decode};
use crate::index::Index;
use crate::nav::{Cursor, Document, Hover, Location, span_at};
use crate::project::{Project, Snapshot, View};
use parking_lot::Mutex;
use rayon::prelude::*;
use sampan_database::complete::{
    Completion, Given, Nearby, Suggestion, SuggestionKind, complete_near, each_of, names_in, writes_small_at,
};
use sampan_database::mapper::{Mapper, Node, Piece, escaped, plain};
use sampan_database::structure::{Column, Table};
use sampan_database::words::letters;
use sampan_database::{Kind, Structure, query, words};
use sampan_java::decl::TypeRef;
use sampan_java::types::{Graph, Types};
use sampan_maven::{Artifact, Module, Reactor};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::Instant;
use ts_rs::TS;

/// Where the tables of a mapper are known from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TablesFrom {
    #[default]
    Nowhere,
    /// Somebody is connected to the database.
    Connection,
    /// They were like this the last time somebody was.
    Memory,
    /// Scripts and classes of the project tell about them.
    Project,
}

/// The tables there are to choose from in a mapper.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperTables {
    /// The database it is for. Empty if nobody knows.
    pub source: String,
    pub name: String,
    pub kind: Kind,
    pub schema: String,
    /// Somebody has chosen the database for this file.
    pub is_chosen: bool,
    pub from: TablesFrom,
    pub count: u32,
    /// The scripts that tell about them.
    pub scripts: Vec<String>,
    /// There are classes that tell about some of them.
    pub has_classes: bool,
}

/// What can come next in a mapper.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperCompletions {
    /// What is replaced, in UTF-16 units.
    pub from: u32,
    pub to: u32,
    pub items: Vec<Suggestion>,
    /// There are more, so it has to be asked again with more letters.
    pub is_cut: bool,
    /// They fit what is typed already, and are in their order.
    pub is_sorted: bool,
}

/// A namespace must belong to exactly one file for a cross-file preview.
/// Keep paths only. Re-read the selected file on each request.
#[derive(Default)]
struct Namespaces {
    index: Weak<Index>,
    paths: HashMap<String, Option<Arc<Path>>>,
}

/// What is known about the mappers of a project for a moment.
#[derive(Default)]
pub struct MapperCache {
    sources: Mutex<Option<(Instant, Arc<Vec<Source>>)>>,
    /// Built on the first cross-file lookup, never at project startup.
    files: Mutex<Namespaces>,
}

impl MapperCache {
    pub(super) fn forget(&self) {
        *self.sources.lock() = None;
    }
}

/// The tables for a mapper, with all that is needed to find more.
pub(super) struct Tables {
    pub source: Option<Source>,
    pub is_chosen: bool,
    pub schema: String,
    pub kind: Kind,
    pub from: TablesFrom,
    pub structure: Structure,
    connection: Option<Arc<Connection>>,
    own: Option<Arc<OwnTables>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Xml,
    /// A string in Java. In one with three quotes, `"` is just that.
    Java {
        is_block: bool,
    },
}

/// A statement somebody is in, and what its program gives to it.
pub(super) struct Written<'a> {
    pub piece: Piece,
    /// What the script is in, if there is a `<script>` in an annotation.
    outer: Option<Piece>,
    form: Form,
    pub scope: Scope<'a>,
    /// The interface it belongs to.
    pub mapper: String,
    /// What that is about: a table, or a name that is close to it.
    pub topic: String,
    /// What it does: `SELECT`, `INSERT`. Nobody knows that of a fragment.
    deed: String,
    /// It is a fragment that no statement includes.
    is_part: bool,
    /// What the `<if>` around it asks for, if nothing is written in it yet.
    tested: Vec<String>,
}

impl Written<'_> {
    /// Where a part of the statement is in the file.
    pub fn origin(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let range = self.piece.origin(range)?;
        match &self.outer {
            Some(outer) => outer.origin(&range),
            None => Some(range),
        }
    }

    /// How something has to be written there. Nothing if it cannot be.
    fn spelled(&self, text: &str, is_markup: bool) -> Option<String> {
        let is_xml = self.form == Form::Xml || self.outer.is_some();
        let is_text = !is_xml || self.piece.is_raw();
        let mut text = match (is_markup, is_text) {
            (true, true) if text.starts_with('<') => return None,
            (false, false) => escaped(text),
            _ => text.to_owned(),
        };
        if self.form == (Form::Java { is_block: false }) {
            if is_markup {
                text = text.replace('"', "'");
            }
            text = text.replace('\\', "\\\\").replace('"', "\\\"");
        }
        Some(text)
    }

    fn spell(&self, mut item: Suggestion) -> Option<Suggestion> {
        let is_markup = item.kind == SuggestionKind::Parameter || item.insert.contains("<foreach");
        let before = byte_offset(&item.insert, item.cursor as usize);
        let cursor = self.spelled(&item.insert[..before], is_markup)?;
        item.insert = self.spelled(&item.insert, is_markup)?;
        item.cursor = cursor.encode_utf16().count() as u32;
        Some(item)
    }
}

// ---- which database --------------------------------------------------------

/// How close a database of the configuration is to a module.
fn closeness(reactor: &Reactor, own: Option<&Module>, source: &Source) -> u8 {
    let uses = |user: &Module, used: usize| {
        let is_it = |a: &Artifact| matches!(a, Artifact::Module { id, .. } if *id == used);
        user.resolution.dependencies.iter().any(|d| is_it(&d.artifact))
    };
    match (own, source.module) {
        (Some(own), Some(theirs)) if own.id == theirs => 3,
        (Some(own), Some(theirs)) => {
            let Some(module) = reactor.modules.get(theirs) else {
                return 0;
            };
            if uses(module, own.id) || uses(own, theirs) {
                2
            } else {
                0
            }
        }
        // Somebody has added it, so it is of some use.
        _ if source.view.origin.is_none() => 1,
        _ => 1,
    }
}

/// The only kind of database that there are drivers for.
fn kind_on_class_path(reactor: &Reactor, own: Option<&Module>) -> Option<Kind> {
    let kinds_of = |module: &Module| {
        let mut kinds: Vec<Kind> = Vec::new();
        for dependency in &module.resolution.dependencies {
            let Artifact::File(_) = &dependency.artifact else {
                continue;
            };
            let (group, name) = (
                dependency.coordinates.group_id.as_str(),
                dependency.coordinates.artifact_id.as_str(),
            );
            let of = |k: &Kind| k.artifacts().contains(&(group, name));
            if let Some(kind) = sampan_database::kind::ALL.into_iter().find(of)
                && !kinds.contains(&kind)
            {
                kinds.push(kind);
            }
        }
        kinds
    };
    let only = |mut kinds: Vec<Kind>| {
        // Tests often run on another one.
        if kinds.len() > 1 {
            kinds.retain(|k| !matches!(k, Kind::H2 | Kind::Hsqldb | Kind::Derby | Kind::Sqlite));
        }
        (kinds.len() == 1).then(|| kinds[0])
    };
    own.and_then(|m| only(kinds_of(m))).or_else(|| {
        let mut all: Vec<Kind> = reactor.modules.iter().flat_map(kinds_of).collect();
        all.sort_by_key(|k| *k as u8);
        all.dedup();
        only(all)
    })
}

impl Project {
    /// All databases, as they were a moment ago. With every letter this is
    /// asked for again.
    fn sources_lately(&self) -> Arc<Vec<Source>> {
        let mut known = self.databases.mappers.sources.lock();
        if let Some((looked, sources)) = &*known
            && looked.elapsed() < PATIENCE
        {
            return sources.clone();
        }
        let sources = Arc::new(self.sources());
        *known = Some((Instant::now(), sources.clone()));
        sources
    }

    /// The database that the statements of a file are for, and whether somebody
    /// has said so.
    fn database_for(&self, path: &str, mapper: &str, snapshot: &Snapshot) -> Option<(Source, bool)> {
        let sources = self.sources_lately();
        let target = self.file_target(path);
        if let Some(chosen) = sources.iter().find(|s| s.view.id == target.source) {
            return Some((chosen.clone(), true));
        }
        let path = Path::new(path);
        let reactor = &snapshot.reactor;
        let own = reactor.module_of(path);
        let is_test = own.is_some_and(|m| {
            let resources = m.test_resources.iter().map(|r| &r.dir);
            m.test_sources
                .iter()
                .chain(resources)
                .any(|d| path.starts_with(d))
        });
        // `@DS("slave")` of dynamic-datasource
        let named = snapshot.index.named(mapper).first().and_then(|class| {
            let name = class.decl.annotation("DS")?.arg("value")?;
            Some(format!(".{}.", name.trim().strip_prefix('"')?.strip_suffix('"')?))
        });
        let is_for_tests = |s: &Source| s.view.origin.as_ref().is_some_and(|o| o.is_for_tests);
        let fitting = || sources.iter().filter(|s| is_test || !is_for_tests(s));
        let is_single = fitting().count() == 1;
        let best = fitting()
            .enumerate()
            .map(|(i, source)| {
                let origin = source.view.origin.as_ref();
                let is_named = named
                    .as_ref()
                    .is_some_and(|n| origin.is_some_and(|o| o.key.contains(n.as_str())));
                let key = (
                    is_named,
                    closeness(reactor, own, source),
                    self.databases.get(&source.view.id).is_ok(),
                    origin.is_none_or(|o| o.is_active),
                    Reverse(i),
                );
                (key, source)
            })
            .max_by_key(|(key, _)| *key);
        // What another program uses says nothing about this one.
        best.filter(|((is_named, close, ..), _)| *is_named || *close > 0 || is_single)
            .map(|(_, source)| (source.clone(), false))
    }

    /// The tables there are for a file. `waits` is for those who need the
    /// columns, and not only a first impression.
    pub(super) fn tables_for(&self, path: &str, mapper: &str, waits: bool) -> Tables {
        let snapshot = self.snapshot();
        let (source, is_chosen) = match self.database_for(path, mapper, &snapshot) {
            Some((source, is_chosen)) => (Some(source), is_chosen),
            None => (None, false),
        };
        let schema = if is_chosen {
            self.file_target(path).schema
        } else {
            String::new()
        };
        let known = source.as_ref().map(|s| s.view.kind).filter(|k| *k != Kind::Other);
        let own = snapshot.reactor.module_of(Path::new(path));
        let kind = known
            .or_else(|| kind_on_class_path(&snapshot.reactor, own))
            .unwrap_or_default();
        let mut tables = Tables {
            source,
            is_chosen,
            schema,
            kind,
            from: TablesFrom::Nowhere,
            structure: Structure::default(),
            connection: None,
            own: None,
        };
        self.fill(&mut tables, waits);
        tables
    }

    fn fill(&self, tables: &mut Tables, waits: bool) {
        let has_tables = |s: &Structure| !s.home_tables().is_empty();
        if let Some(source) = &tables.source {
            let remembered = self.remembered(source).map(|known| {
                let mut structure = (*known).clone();
                if !tables.schema.is_empty() && structure.home != tables.schema {
                    structure.home.clone_from(&tables.schema);
                    structure.links = Arc::default();
                }
                structure
            });
            let remembered = remembered.filter(has_tables);
            if let Ok(connection) = self.databases.get(&source.view.id) {
                let home = match tables.schema.as_str() {
                    "" => connection.about.home.clone(),
                    schema => schema.to_owned(),
                };
                // The first moment after connecting, there are no columns yet.
                if connection.has_columns(&home) || remembered.is_none() && waits {
                    connection.expect_columns(self, &home, home == connection.about.home);
                }
                let structure = connection.structure_at(&home);
                if has_tables(&structure) && (connection.has_columns(&home) || remembered.is_none()) {
                    tables.from = TablesFrom::Connection;
                    tables.structure = structure;
                }
                tables.connection = Some(connection);
            }
            if tables.from == TablesFrom::Nowhere
                && let Some(structure) = remembered
            {
                tables.from = TablesFrom::Memory;
                tables.structure = structure;
            }
        }
        if tables.from == TablesFrom::Nowhere {
            let own = self.own_tables(tables.kind);
            if has_tables(&own.structure) {
                tables.from = TablesFrom::Project;
                tables.structure = own.structure.clone();
            }
            tables.own = Some(own);
        }
    }

    /// What is known about a database that nobody is connected to.
    pub(super) fn tables_without_connection(&self, id: &str, kind: Kind, schema: &str) -> Structure {
        let sources = self.sources_lately();
        let mut tables = Tables {
            source: sources.iter().find(|s| s.view.id == id).cloned(),
            is_chosen: true,
            schema: schema.to_owned(),
            kind,
            from: TablesFrom::Nowhere,
            structure: Structure::default(),
            connection: None,
            own: None,
        };
        self.fill(&mut tables, false);
        tables.structure
    }

    /// What there is to choose from in a file, for those who look at it.
    pub fn mapper_tables(&self, path: &str, text: &str) -> MapperTables {
        let tables = self.tables_for(path, &self.interface_of(path, text), false);
        let own = tables.own.as_ref().filter(|_| tables.from == TablesFrom::Project);
        MapperTables {
            source: tables
                .source
                .as_ref()
                .map(|s| s.view.id.clone())
                .unwrap_or_default(),
            name: tables
                .source
                .as_ref()
                .map(|s| s.view.name.clone())
                .unwrap_or_default(),
            kind: tables.kind,
            schema: tables.structure.home.clone(),
            is_chosen: tables.is_chosen,
            from: tables.from,
            count: tables.structure.home_tables().len() as u32,
            scripts: own
                .map(|o| o.files())
                .unwrap_or_default()
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            has_classes: own.is_some_and(|o| o.has_classes),
        }
    }

    /// The interface a mapper file is for.
    fn interface_of(&self, path: &str, text: &str) -> String {
        if path.ends_with(".xml") {
            return Mapper::read(text).map_or(String::new(), |m| m.namespace().to_owned());
        }
        let snapshot = self.snapshot();
        let unit = snapshot.index.unit(Path::new(path));
        unit.and_then(|u| u.types.first())
            .map_or(String::new(), |t| t.name.clone())
    }

    /// The file of another mapper, and what is in it.
    pub(crate) fn mapper_file(&self, namespace: &str) -> Option<(Arc<Path>, String)> {
        let read = |path: &Path| {
            let path = crate::files::resolve(&self.root, path.to_str()?).ok()?;
            if std::fs::metadata(&path).ok()?.len() > crate::files::MAX_TEXT {
                return None;
            }
            decode(std::fs::read(path).ok()?).map(|(text, _)| text)
        };
        let snapshot = self.snapshot();
        let index = Arc::downgrade(&snapshot.index);
        let mut files = self.databases.mappers.files.lock();
        if !Weak::ptr_eq(&files.index, &index) {
            let paths: Vec<_> = snapshot
                .index
                .files()
                .filter(|p| p.extension().is_some_and(|e| e == "xml"))
                .collect();
            let mappings: Vec<_> = paths
                .into_par_iter()
                .filter_map(|path| {
                    let text = read(path)?;
                    let mapper = Mapper::read(&text)?;
                    let name = mapper.namespace();
                    (!name.is_empty()).then(|| (name.to_owned(), path.clone()))
                })
                .collect();
            files.paths.clear();
            for (name, path) in mappings {
                files
                    .paths
                    .entry(name)
                    .and_modify(|p| *p = None)
                    .or_insert(Some(path));
            }
            files.index = index;
        }
        let path = files.paths.get(namespace)?.clone()?;
        drop(files);
        let text = read(&path)?;
        (Mapper::read(&text)?.namespace() == namespace).then_some((path, text))
    }
}

// ---- where somebody is -----------------------------------------------------

/// What the interface is about: the table of its entity, or else its name.
pub(super) fn topic_of(graph: Graph, mapper: &str) -> String {
    let parents = graph.supertypes(&TypeRef::new(mapper));
    let entities = parents.iter().flat_map(|p| &p.args);
    // `OrderMapper extends BaseMapper<Order>`, with `@TableName("t_order") class Order`
    let mut tables = entities.filter_map(|e| table_name(&graph.types.find(&e.name)?.decl));
    tables.next().unwrap_or_else(|| without_ending(mapper).to_owned())
}

/// `Order` for `com.acme.OrderMapper`.
pub(super) fn without_ending(mapper: &str) -> &str {
    let name = mapper.rsplit('.').next().unwrap_or(mapper);
    let ends = ["Mapper", "Dao", "DAO", "Repository"];
    ends.iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name)
}

/// The names that a condition such as `id != null and query.name != ''` asks for.
pub(super) fn names_in_test(test: &str) -> Vec<String> {
    const WORDS: [&str; 18] = [
        "and",
        "or",
        "not",
        "null",
        "true",
        "false",
        "eq",
        "neq",
        "lt",
        "lte",
        "gt",
        "gte",
        "in",
        "instanceof",
        "new",
        "band",
        "bor",
        "xor",
    ];
    let test = plain(test);
    let mut names: Vec<String> = Vec::new();
    let mut quote = None;
    let mut rest = test.as_str();
    while let Some(c) = rest.chars().next() {
        let is_start = c.is_alphabetic() || c == '_';
        let length = match quote {
            Some(open) => {
                if c == open {
                    quote = None;
                }
                c.len_utf8()
            }
            None if matches!(c, '\'' | '"') => {
                quote = Some(c);
                1
            }
            None if is_start => {
                let is_path = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '$');
                let length = rest.find(|c| !is_path(c)).unwrap_or(rest.len());
                let mut path = rest[..length].trim_end_matches('.');
                // What comes before `(` is a method.
                if rest[length..].trim_start().starts_with('(') {
                    path = path.rsplit_once('.').map_or("", |(owner, _)| owner);
                }
                let is_new = !path.is_empty() && !WORDS.contains(&path) && !names.iter().any(|n| n == path);
                if is_new && !path.starts_with("_") {
                    names.push(path.to_owned());
                }
                length
            }
            // `@com.acme.Util@isEmpty(name)` and numbers
            None if c == '@' || c.is_ascii_digit() => {
                let is_rest = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '@');
                rest.find(|c| !is_rest(c)).unwrap_or(rest.len())
            }
            None => c.len_utf8(),
        };
        rest = &rest[length..];
    }
    names
}

/// The names between `#{` and `}` in a text.
pub(super) fn names_in_places(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (at, _) in text.match_indices('{') {
        if !text[..at].ends_with(['#', '$']) {
            continue;
        }
        let rest = &text[at + 1..];
        let Some(end) = rest.find(['}', ',', '\n', '<']) else {
            continue;
        };
        let name = rest[..end].trim();
        let is_name = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$'));
        if is_name && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// What a statement in a mapper file gets: from its method, from the tags around
/// the place, and whatever else is used in it.
pub(super) fn scope_in<'a>(
    mapper: &Mapper,
    graph: Graph<'a>,
    statement: &Node,
    around: &[&Node],
    offset: usize,
) -> Scope<'a> {
    let attribute = |node: &Node, name: &str| mapper.attribute(node, name).unwrap_or("").to_owned();
    let method = Scope::of_method(graph, mapper.namespace(), &attribute(statement, "id"));
    let mut scope = method.unwrap_or_else(|| match attribute(statement, "parameterType").as_str() {
        "" => Scope::empty(graph),
        name => {
            let class = class_named(graph.types, &[], name);
            Scope::of_type(graph, class.as_ref().map_or(name, |c| c.as_str()))
        }
    });
    let inside = mapper.below(statement);
    for bind in inside
        .iter()
        .filter(|n| mapper.name(n) == "bind" && n.at.end <= offset)
    {
        if let Some((name, at)) = mapper.value(bind, "name") {
            scope.add_tag(name, TypeRef::unknown(), at);
        }
    }
    for node in around.iter().filter(|n| mapper.name(n) == "foreach") {
        let of = |name: &str| mapper.value(node, name).unwrap_or(("", 0..0));
        scope.add_loop(&attribute(node, "collection"), of("item"), of("index"));
    }
    // A map can have anything in it. What is used elsewhere is there for sure.
    let is_loop = |n: &&&Node| mapper.name(n) == "foreach";
    let in_loops: Vec<String> = inside
        .iter()
        .filter(is_loop)
        .flat_map(|n| [attribute(n, "item"), attribute(n, "index")])
        .collect();
    let tests = inside.iter().flat_map(|n| names_in_test(&attribute(n, "test")));
    for name in tests.chain(names_in_places(&mapper.text[statement.inner.clone()])) {
        let first = name.split('.').next().unwrap_or(&name);
        let is_known = scope.find(&name).is_some() || scope.names.iter().any(|n| n.name == first);
        if !is_known && !in_loops.iter().any(|l| l == first) {
            scope.add_used(&name);
        }
    }
    scope
}

/// The class that a mapper file means with a name: all of it, an alias, or only
/// the last part if there is just one class that is called like this.
pub(super) fn class_named(types: &dyn Types, all: &[&str], name: &str) -> Option<String> {
    let name = parameters::class_of(name.trim()).replace('$', ".");
    if types.find(&name).is_some() {
        return Some(name);
    }
    if name.contains('.') {
        return None;
    }
    let mut fitting = all.iter().filter(|n| {
        let simple = n.rsplit('.').next().unwrap_or(n);
        simple.eq_ignore_ascii_case(&name)
    });
    let only = fitting.next()?;
    fitting.next().is_none().then(|| (*only).to_owned())
}

impl Project {
    /// Does something with the statement around a place. Nothing if there is none.
    pub(super) fn with_statement<R>(
        &self,
        at: &Cursor,
        work: impl FnOnce(&Written) -> Option<R>,
    ) -> Option<R> {
        let offset = byte_offset(&at.text, at.offset);
        let others = |namespace: &str| self.mapper_file(namespace).map(|(_, text)| text);
        let snapshot = self.snapshot();
        let path = Path::new(&at.path);
        if at.path.ends_with(".xml") {
            let mapper = Mapper::read(&at.text)?;
            let piece = mapper.statement_at(offset, &others)?;
            let statement = mapper.element(&piece.statement)?;
            let view = View::new(&snapshot, path);
            let graph = Graph { types: &view };
            let around = mapper.around(offset);
            let scope = scope_in(&mapper, graph, statement, &around, offset);
            return work(&Written {
                tested: tested(&mapper, &around, offset),
                deed: match mapper.name(statement) {
                    "sql" => String::new(),
                    "selectKey" => "SELECT".to_owned(),
                    name => name.to_uppercase(),
                },
                is_part: mapper.name(statement) == "sql",
                topic: topic_of(graph, mapper.namespace()),
                mapper: mapper.namespace().to_owned(),
                form: Form::Xml,
                outer: None,
                piece,
                scope,
            });
        }
        // Most files have nothing to do with it, and parsing takes a moment.
        if !at.text.contains("org.apache.ibatis.annotations") {
            return None;
        }
        let document = Document::new(&snapshot, path, at.text.clone(), true);
        let graph = Graph {
            types: &document.view,
        };
        let found = strings::statement_at(&document, graph, offset)?;
        let mut scope = match &found.method {
            Some(method) => Scope::of_found(graph, method),
            None => Scope::empty(graph),
        };
        let (form, topic) = (
            Form::Java {
                is_block: found.is_block,
            },
            topic_of(graph, &found.mapper),
        );
        let mut written = Written {
            piece: found.piece,
            outer: None,
            form,
            scope: Scope::empty(graph),
            mapper: found.mapper,
            topic,
            deed: found.deed,
            is_part: false,
            tested: Vec::new(),
        };
        if written.piece.text.trim_start().starts_with("<script>") {
            let outer = written.piece;
            let script = Mapper::script(&outer.text);
            written.piece = script.script_at(outer.cursor, &others)?;
            let around = script.around(outer.cursor);
            written.tested = tested(&script, &around, outer.cursor);
            let of = |node: &Node, name: &str| script.attribute(node, name).unwrap_or("").to_owned();
            for node in around.iter().filter(|n| script.name(n) == "foreach") {
                let item = (of(node, "item"), of(node, "index"));
                scope.add_loop(&of(node, "collection"), (&item.0, 0..0), (&item.1, 0..0));
            }
            written.outer = Some(outer.clone());
        }
        written.scope = scope;
        work(&written)
    }
}

/// What the `<if>` around a place asks for, as long as nothing is written in it.
fn tested(mapper: &Mapper, around: &[&Node], offset: usize) -> Vec<String> {
    let Some(node) = around.last().filter(|n| matches!(mapper.name(n), "if" | "when")) else {
        return Vec::new();
    };
    let written = mapper.text[node.inner.start..offset].trim_start();
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
    if !written.chars().all(is_word) {
        return Vec::new();
    }
    names_in_test(mapper.attribute(node, "test").unwrap_or(""))
}

// ---- what can come next ----------------------------------------------------

/// Where the text between `#{` and the cursor begins, if somebody is there.
pub(super) fn place_before(piece: &Piece) -> Option<usize> {
    let before = &piece.text[..piece.cursor];
    let at = before.rfind("#{").max(before.rfind("${"))?;
    let is_open = !before[at + 2..].contains(['}', '\n', '<', '\'', '"', '#', '$']);
    is_open.then_some(at)
}

/// The name around a place in a path, and what is in front of it: `query` and
/// the place of `name` in `query.name`.
pub(super) fn word_at(text: &str, start: usize, cursor: usize) -> (String, Range<usize>) {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let is_path = |c: char| is_word(c) || matches!(c, '.' | '[' | ']');
    let length = |text: &str, fits: &dyn Fn(char) -> bool| -> usize {
        text.chars()
            .rev()
            .take_while(|c| fits(*c))
            .map(char::len_utf8)
            .sum()
    };
    let before = &text[start..cursor];
    let from = cursor - length(before, &is_word);
    let path = cursor - length(before, &is_path);
    let rest = text[cursor..]
        .find(|c| !is_word(c))
        .unwrap_or(text.len() - cursor);
    let owner = text[path..from].trim_end_matches('.').to_owned();
    (owner, from..cursor + rest)
}

pub(super) fn suggestion(kind: SuggestionKind, label: &str, detail: String, rank: i32) -> Suggestion {
    Suggestion {
        label: label.to_owned(),
        kind,
        detail,
        comment: String::new(),
        insert: label.to_owned(),
        cursor: label.encode_utf16().count() as u32,
        rank,
    }
}

/// What can follow a comma in `#{id, jdbcType=BIGINT}`.
const OPTIONS: &str = "jdbcType=, javaType=, typeHandler=, mode=, numericScale=, resultMap=";
pub(super) const JDBC_TYPES: &str = "VARCHAR, BIGINT, INTEGER, DECIMAL, TIMESTAMP, DATE, TINYINT, BIT, CHAR, LONGVARCHAR, \
     DOUBLE, NUMERIC, SMALLINT, BOOLEAN, TIME, FLOAT, REAL, NVARCHAR, NCHAR, CLOB, BLOB, LONGVARBINARY, VARBINARY, \
     BINARY, NULL, OTHER, CURSOR, ARRAY";

impl Project {
    /// What can come next in a mapper. Nothing wherever somebody else knows better.
    pub fn mapper_complete(&self, at: &Cursor) -> MapperCompletions {
        let here = at.offset as u32;
        let nothing = MapperCompletions {
            from: here,
            to: here,
            ..MapperCompletions::default()
        };
        if at.path.ends_with(".xml")
            && let Some(mapper) = Mapper::read(&at.text)
            && let Some(inside) = mapper.attribute_at(byte_offset(&at.text, at.offset))
        {
            return self.complete_attribute(at, &mapper, &inside).unwrap_or(nothing);
        }
        let found = self.with_statement(at, |written| {
            let tables = self.tables_for(&at.path, &written.mapper, true);
            let found = match place_before(&written.piece) {
                Some(start) => self.complete_place(&tables, written, &at.text, start),
                None => self.complete_statement(&tables, written, &at.text),
            }?;
            let range = written.origin(&found.at)?;
            let (from, to) = Units::new(&at.text).range(&range);
            Some(MapperCompletions {
                from,
                to,
                items: found.items.into_iter().filter_map(|i| written.spell(i)).collect(),
                is_cut: found.is_cut,
                is_sorted: false,
            })
        });
        found.unwrap_or(nothing)
    }

    /// What fits a place of a statement. Other schemas are only read once
    /// somebody names them.
    fn ask(&self, tables: &Tables, text: &str, offset: usize, nearby: &Nearby) -> Completion {
        let found = complete_near(text, offset, tables.kind, &tables.structure, nearby);
        let Some(connection) = tables.connection.as_ref().filter(|_| !found.missing.is_empty()) else {
            return found;
        };
        for schema in found.missing.iter().take(3) {
            connection.expect_columns(self, schema, false);
        }
        let structure = connection.structure_at(&tables.structure.home);
        complete_near(text, offset, tables.kind, &structure, nearby)
    }

    fn nearby(&self, written: &Written, file: &str, kind: Kind) -> Nearby {
        let Piece { text, cursor, .. } = &written.piece;
        // A `<where>` becomes a `WHERE` that nobody has written.
        let is_written = |at: &Range<usize>| written.origin(at).is_some();
        let is_small = writes_small_at(text, *cursor, kind, &is_written)
            .unwrap_or_else(|| file.matches("from ").count() >= file.matches("FROM ").count());
        // Behind a tag, or in a string, everything stays in that line.
        let line = written
            .origin(&(*cursor..*cursor))
            .and_then(|at| file[..at.start].rsplit('\n').next());
        Nearby {
            is_small: Some(is_small),
            is_wide: line.is_some_and(|l| !l.contains(['<', '"'])),
            names: names_in(file),
            topic: written.topic.clone(),
            begins: written.deed.clone(),
            is_part: written.is_part,
            is_alone: true,
            parameters: written.scope.given(),
        }
    }

    fn complete_statement(&self, tables: &Tables, written: &Written, file: &str) -> Option<Completion> {
        let piece = &written.piece;
        let nearby = self.nearby(written, file, tables.kind);
        let mut found = self.ask(tables, &piece.text, piece.cursor, &nearby);
        if !written.tested.is_empty() {
            let more = self.conditions(tables, written, &nearby, &found.at);
            found.items.splice(0..0, more);
        }
        Some(found)
    }

    /// What an `<if test="status != null">` is made for most of the time:
    /// `AND status = #{status}`, `status = #{status},` and the like.
    fn conditions(
        &self,
        tables: &Tables,
        written: &Written,
        nearby: &Nearby,
        word: &Range<usize>,
    ) -> Vec<Suggestion> {
        let text = &written.piece.text;
        let (before, after) = (&text[..word.start], &text[word.end..]);
        // As everywhere, the letters that are typed already decide about this.
        let typed = &text[word.start..written.piece.cursor];
        let is_small = match typed.is_empty() {
            true => nearby.is_small.unwrap_or(true),
            false => !typed.contains(char::is_uppercase),
        };
        let cased = |word: &str| {
            if is_small {
                word.to_lowercase()
            } else {
                word.to_owned()
            }
        };
        let has = |word: &str| {
            let mut words = before.split(|c: char| !c.is_alphanumeric());
            words.any(|w| w.eq_ignore_ascii_case(word))
        };
        let first = before.split_whitespace().next().unwrap_or("").to_uppercase();
        let is_insert = matches!(first.as_str(), "INSERT" | "REPLACE");
        let is_set = first == "UPDATE" && !has("WHERE");
        let joint = if is_insert || is_set { "" } else { "AND " };
        let asked = format!("{before}{joint}{after}");
        let found = self.ask(tables, &asked, before.len() + joint.len(), nearby);
        let mut out = Vec::new();
        for path in &written.tested {
            let name = written.scope.find(path);
            let is_list = name
                .as_ref()
                .is_some_and(|n| matches!(written.scope.shape(&n.ty), Shape::List(_)));
            let last = path.rsplit('.').next().unwrap_or(path);
            let one = words::one_of(last);
            let wanted = letters(if is_list { &one } else { last });
            let value = format!("#{{{path}}}");
            // In an INSERT, the columns and the values are in lists of their own.
            let is_value = |i: &&Suggestion| i.kind == SuggestionKind::Parameter && i.insert == value;
            if is_insert && found.items.iter().any(|i| is_value(&i)) {
                out.push(suggestion(
                    SuggestionKind::Condition,
                    &format!("{value},"),
                    String::new(),
                    95,
                ));
                continue;
            }
            let is_it = |i: &&Suggestion| i.kind == SuggestionKind::Column && letters(&i.label) == wanted;
            let Some(column) = found.items.iter().find(is_it) else {
                continue;
            };
            let insert = &column.insert;
            let line = match () {
                () if is_insert => format!("{insert},"),
                () if is_set => format!("{insert} = {value},"),
                () if is_list => format!(
                    "{}{insert} {}{}{}",
                    cased("AND "),
                    cased("IN"),
                    if nearby.is_wide { "\n" } else { " " },
                    each_of(path, &one, nearby.is_wide)
                ),
                () => format!("{}{insert} = {value}", cased("AND ")),
            };
            let label = match is_list && !is_insert && !is_set {
                true => format!("{}{insert} {} foreach {path}", cased("AND "), cased("IN")),
                false => line.clone(),
            };
            out.push(Suggestion {
                cursor: line.encode_utf16().count() as u32,
                insert: line,
                ..suggestion(SuggestionKind::Condition, &label, column.comment.clone(), 95)
            });
        }
        out
    }

    /// What can be written between `#{` and `}`.
    fn complete_place(
        &self,
        tables: &Tables,
        written: &Written,
        file: &str,
        start: usize,
    ) -> Option<Completion> {
        let Piece { text, cursor, .. } = &written.piece;
        let inner = start + 2;
        let rest = &text[*cursor..];
        let end = rest.find(['}', '\n', '<', '#', '$', '\'', '"']);
        let is_closed = end.is_some_and(|e| rest[e..].starts_with('}'));
        let close = |mut item: Suggestion| {
            if !is_closed {
                item.insert.push('}');
                item.cursor += 1;
            }
            item
        };
        // Behind a comma there are options.
        if let Some(comma) = text[inner..*cursor].rfind(',') {
            let option = inner + comma + 1;
            let typed = text[option..*cursor].trim_start();
            let (at, list) = match typed.split_once('=') {
                Some(("jdbcType", value)) => (cursor - value.len(), JDBC_TYPES),
                Some(_) => return None,
                None => (cursor - typed.len(), OPTIONS),
            };
            let items = list.split(", ").enumerate().map(|(i, word)| {
                let item = suggestion(SuggestionKind::Word, word, String::new(), 40 - i as i32);
                if word.ends_with('=') { item } else { close(item) }
            });
            let (_, word) = word_at(text, at, *cursor);
            return Some(Completion {
                at: word,
                items: items.collect(),
                ..Completion::default()
            });
        }
        let (owner, word) = word_at(text, inner, *cursor);
        let mut items: Vec<Suggestion> = Vec::new();
        if owner.is_empty() {
            // The place where it is says which of them is the most likely.
            let end = end.map_or(word.end, |e| if is_closed { cursor + e + 1 } else { word.end });
            let without = format!("{} {}", &text[..start], &text[end.max(word.end)..]);
            let around = self.ask(tables, &without, start, &self.nearby(written, file, tables.kind));
            let rank_of = |name: &str| {
                let written = format!("#{{{name}}}");
                let found = around.items.iter().find(|i| i.insert == written);
                found.map_or(40, |i| i.rank)
            };
            for Given {
                name,
                type_name,
                is_list,
            } in written.scope.given()
            {
                let rank = if is_list { 20 } else { rank_of(&name) };
                items.push(suggestion(SuggestionKind::Parameter, &name, type_name, rank));
            }
        }
        for Name { name, ty, .. } in written.scope.below(&owner) {
            if !items.iter().any(|i| i.label == name) {
                items.push(suggestion(SuggestionKind::Parameter, &name, shown(&ty), 10));
            }
        }
        items.sort_by_key(|i| Reverse(i.rank));
        Some(Completion {
            at: word,
            items: items.into_iter().map(close).collect(),
            ..Completion::default()
        })
    }
}

// ---- what a name stands for ------------------------------------------------

impl Project {
    /// The table or column that the name at a place stands for.
    pub fn mapper_meaning(&self, at: &Cursor) -> Option<SqlMeaning> {
        self.with_statement(at, |written| {
            let tables = self.tables_for(&at.path, &written.mapper, true);
            let (found, range) = meaning(&tables, written)?;
            let known = tables.structure.table(Some(&found.schema), &found.table);
            let table: Table = match &tables.connection {
                Some(connection) if tables.from == TablesFrom::Connection => {
                    connection.table(self, &found.schema, &found.table).ok()?
                }
                _ => known?.clone(),
            };
            let column: Option<Column> = found.column.and_then(|name| table.column(&name).cloned());
            let (from, to) = Units::new(&at.text).range(&range);
            Some(SqlMeaning {
                from,
                to,
                schema: found.schema,
                table,
                column,
            })
        })
    }

    /// Where the name at a place in a statement is declared: a parameter in the
    /// code, or a table in a script.
    pub(crate) fn statement_definition(&self, at: &Cursor) -> Option<Location> {
        self.with_statement(at, |written| {
            if place_before(&written.piece).is_some() {
                let (path, _) = self.name_at(written)?;
                return self.name_location(at, &written.scope.find(&path)?);
            }
            let tables = self.tables_for(&at.path, &written.mapper, true);
            // Somebody who is connected wants to see the rows.
            if tables.from == TablesFrom::Connection {
                return None;
            }
            let (found, _) = meaning(&tables, written)?;
            let own = tables.own.clone().unwrap_or_else(|| self.own_tables(tables.kind));
            own.place(self, &found.table, found.column.as_deref())
        })
    }

    /// The path between `#{` and the end of the name at the cursor, and where
    /// that name is.
    fn name_at(&self, written: &Written) -> Option<(String, Range<usize>)> {
        let start = place_before(&written.piece)?;
        let text = &written.piece.text;
        let (owner, word) = word_at(text, start + 2, written.piece.cursor);
        let name = text.get(word.clone()).filter(|n| !n.is_empty())?;
        let path = match owner.as_str() {
            "" => name.to_owned(),
            owner => format!("{owner}.{name}"),
        };
        Some((path, word))
    }

    pub(super) fn name_location(&self, at: &Cursor, name: &Name) -> Option<Location> {
        match &name.source {
            parameters::Source::Member(found) | parameters::Source::Parameter(found) => {
                Some(self.locate_member(found))
            }
            parameters::Source::Tag(range) if !range.is_empty() => Some(Location {
                path: at.path.clone(),
                library_type: None,
                span: span_at(&at.text, range.start, range.len()),
                title: name.name.clone(),
                container: String::new(),
            }),
            parameters::Source::Tag(_) | parameters::Source::Used => None,
        }
    }

    /// What is known about a name that the program gives to a statement.
    pub(super) fn explain_name(&self, name: &Name, text: &str, range: &Range<usize>) -> Hover {
        let (container, doc) = match &name.source {
            parameters::Source::Member(found) => {
                let doc = self.javadoc(&found.owner, Some(found.member()));
                (found.owner.decl.name.clone(), doc.unwrap_or_default())
            }
            parameters::Source::Parameter(found) => {
                let owner = found.owner.decl.simple_name();
                (format!("{owner}.{}", found.member().signature()), String::new())
            }
            _ => Default::default(),
        };
        Hover {
            signature: format!("{} {}", shown(&name.ty), name.name).trim().to_owned(),
            container,
            doc,
            span: span_at(text, range.start, range.len()),
            default_value: None,
            deprecated: None,
        }
    }

    /// What is known about the name at a place in a statement, if the program
    /// gives it.
    pub(crate) fn statement_hover(&self, at: &Cursor) -> Option<Hover> {
        self.with_statement(at, |written| {
            let (path, word) = self.name_at(written)?;
            let name = written.scope.find(&path)?;
            Some(self.explain_name(&name, &at.text, &written.origin(&word)?))
        })
    }
}

/// The table or column at the cursor, and where its name is in the file.
fn meaning(tables: &Tables, written: &Written) -> Option<(query::Meaning, Range<usize>)> {
    let Piece { text, cursor, .. } = &written.piece;
    let found = query::meaning(text, *cursor, tables.kind, &tables.structure)?;
    let range = written.origin(&found.at)?;
    Some((found, range))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_ask_for_names() {
        let names = |test: &str| names_in_test(test).join(" ");
        assert_eq!(names("id != null and query.name != ''"), "id query.name");
        assert_eq!(names("ids != null and ids.size() &gt; 0"), "ids");
        assert_eq!(
            names("type == 'a or b' || type == \"c\" or not done"),
            "type done"
        );
        assert_eq!(
            names("@com.acme.Util@isEmpty(name) and _parameter != null"),
            "name"
        );
        assert_eq!(names("list.size &gt; 10"), "list.size");
        assert_eq!(names(""), "");
    }

    #[test]
    fn places_have_names() {
        let names =
            names_in_places("a = #{id} and b = ${query.name} and c = #{ id , jdbcType=BIGINT} {x} #{");
        assert_eq!(names, ["id", "query.name"]);
    }

    #[test]
    fn words_belong_to_a_path() {
        let at = |text: &str| {
            let cursor = text.find('|').unwrap();
            let text = text.replacen('|', "", 1);
            let (owner, word) = word_at(&text, 2, cursor);
            (owner, text[word].to_owned())
        };
        assert_eq!(at("#{que|ry.name}"), (String::new(), "query".into()));
        assert_eq!(at("#{query.na|me}"), ("query".into(), "name".into()));
        assert_eq!(at("#{a.b[0].|}"), ("a.b[0]".into(), String::new()));
        assert_eq!(at("#{|}"), (String::new(), String::new()));
    }
}
