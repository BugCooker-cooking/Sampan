//! The attributes in a mapper file: which names fit them, and where what they
//! name is written.

use super::mapped::{column_for, table_name};
use super::mappers::{
    MapperCompletions, Tables, class_named, names_in_places, names_in_test, scope_in, suggestion, topic_of,
    without_ending, word_at,
};
use super::parameters::{ALIASES, Name, Scope, Shape, class_of, needs_statement, shown};
use super::statements::Units;
use crate::complete::fit;
use crate::files::byte_offset;
use crate::index::source_path;
use crate::nav::{Cursor, Hover, Location, span_at};
use crate::project::{Project, Snapshot, View};
use sampan_database::complete::{Suggestion, SuggestionKind, is_about, names_in};
use sampan_database::mapper::{Inside, Mapper, Node, plain};
use sampan_database::structure::Table;
use sampan_database::words::{self, letters};
use sampan_java::decl::{TypeKind, TypeRef};
use sampan_java::types::{Found, Graph, Origin, TypeEntry};
use std::cmp::Reverse;
use std::ops::Range;
use std::path::Path;

/// Nobody looks at more than these.
const MOST: usize = 200;
const STATEMENTS: [&str; 4] = ["select", "insert", "update", "delete"];

/// What an attribute names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// A condition about what the program gives.
    Test,
    /// Something with several values.
    Collection,
    /// An expression about what the program gives.
    Value,
    /// What one of several is called.
    Item,
    /// An element of the file, by its `id`.
    Element(&'static str),
    /// The method of a statement.
    Method,
    Class,
    Mapper,
    /// A property of the class that the rows become.
    Property,
    /// A property of what the program gives.
    KeyProperty,
    Column,
    /// A name that a fragment leaves open: `${alias}`.
    Open,
}

fn what(element: &str, attribute: &str) -> Option<What> {
    Some(match (element, attribute) {
        ("if" | "when", "test") => What::Test,
        ("foreach", "collection") => What::Collection,
        ("foreach", "item") => What::Item,
        ("bind", "value") => What::Value,
        ("include", "refid") => What::Element("sql"),
        ("resultMap", "extends") | (_, "resultMap") => What::Element("resultMap"),
        ("association" | "collection", "select") => What::Element("select"),
        ("select" | "insert" | "update" | "delete", "id") => What::Method,
        ("mapper", "namespace") => What::Mapper,
        (_, "resultType" | "parameterType" | "ofType" | "javaType") | ("resultMap", "type") => What::Class,
        ("id" | "result" | "association" | "collection", "property") => What::Property,
        ("id" | "result" | "association" | "collection" | "idArg" | "arg" | "discriminator", "column")
        | (_, "keyColumn") => What::Column,
        (_, "keyProperty") => What::KeyProperty,
        ("property", "name") => What::Open,
        _ => return None,
    })
}

/// Collects what fits the letters that are typed.
struct Fitting<'t> {
    typed: &'t str,
    items: Vec<(i32, Suggestion)>,
}

impl Fitting<'_> {
    fn add(&mut self, item: Suggestion) {
        let Some(fit) = fit(self.typed, &item.label) else {
            return;
        };
        self.add_anyway(fit, item);
    }

    fn add_anyway(&mut self, fit: i32, item: Suggestion) {
        let is_known = |(_, i): &(i32, Suggestion)| i.insert == item.insert && i.kind == item.kind;
        if !self.items.iter().any(is_known) {
            self.items.push((fit + item.rank, item));
        }
    }

    fn name(&mut self, kind: SuggestionKind, label: &str, detail: String, rank: i32) {
        self.add(suggestion(kind, label, detail, rank));
    }

    fn sorted(mut self) -> Vec<Suggestion> {
        self.items.sort_by_key(|(score, _)| Reverse(*score));
        self.items.truncate(MOST);
        self.items.into_iter().map(|(_, item)| item).collect()
    }
}

/// Everything around an attribute that says what it can mean.
struct Place<'a, 'm, 't> {
    mapper: &'m Mapper<'t>,
    inside: &'m Inside<'m, 't>,
    graph: Graph<'a>,
    snapshot: &'a Snapshot,
}

impl<'a> Place<'a, '_, '_> {
    fn attribute(&self, node: &Node, name: &str) -> &str {
        self.mapper.attribute(node, name).unwrap_or("")
    }

    /// The names of all classes of the project.
    fn classes(&self) -> Vec<&'a str> {
        let types = self.snapshot.index.types();
        types.map(|t| t.decl.name.as_str()).collect()
    }

    fn class_named(&self, name: &str) -> Option<String> {
        if name.is_empty() {
            return None;
        }
        class_named(self.graph.types, &self.classes(), name)
    }

    /// The class whose properties are set there.
    fn class(&self) -> Option<TypeRef> {
        let mut class: Option<TypeRef> = None;
        let scope = Scope::empty(self.graph);
        for node in &self.inside.around {
            let named = |name: &str| self.class_named(self.attribute(node, name)).map(TypeRef::new);
            let property = || {
                let all = scope.properties(class.as_ref()?);
                let name = self.attribute(node, "property");
                all.into_iter().find(|p| p.name == name).map(|p| p.ty)
            };
            class = match self.mapper.name(node) {
                "resultMap" => named("type"),
                "association" => named("javaType").or_else(property),
                "collection" => named("ofType").or_else(|| match scope.shape(&property()?) {
                    Shape::List(one) => Some(one),
                    _ => None,
                }),
                "case" => named("resultType").or(class),
                _ => class,
            };
        }
        class
    }

    /// The statement the attribute is in or belongs to.
    fn statement(&self) -> Option<&Node> {
        let all = self.inside.around.iter().copied().chain([self.inside.node]);
        all.into_iter()
            .find(|n| STATEMENTS.contains(&self.mapper.name(n)))
    }

    /// What the program gives there. A fragment gets what the first statement
    /// that includes it gets.
    fn scope(&self) -> Scope<'a> {
        let (node, around) = (self.inside.node, &self.inside.around);
        let offset = node.at.start;
        if let Some(statement) = self.statement() {
            return scope_in(self.mapper, self.graph, statement, around, offset);
        }
        let piece = self.mapper.statement_at(node.inner.start, &|_| None);
        let statement = piece.and_then(|p| self.mapper.element(&p.statement));
        match statement {
            Some(statement) => scope_in(self.mapper, self.graph, statement, around, offset),
            None => Scope::empty(self.graph),
        }
    }

    /// Elements like this one, next to it.
    fn others(&self) -> impl Iterator<Item = &Node> {
        let parent = self.inside.around.last();
        let own = &self.inside.node.at;
        parent
            .into_iter()
            .flat_map(|p| p.elements())
            .filter(move |n| n.at != *own)
    }

    /// Short names are only understood if the project is set up for them. The
    /// one that is being typed says nothing.
    fn writes_short_names(&self) -> bool {
        let mut all = self.mapper.below(&self.mapper.root);
        all.retain(|n| n.at != self.inside.node.at);
        let named = all
            .iter()
            .flat_map(|n| ["type", "resultType", "parameterType", "ofType"].map(|a| self.attribute(n, a)));
        let is_short = |name: &str| {
            let is_alias = ALIASES.iter().any(|(alias, _)| alias.eq_ignore_ascii_case(name));
            !name.is_empty() && !name.contains('.') && !is_alias
        };
        named.into_iter().any(is_short)
    }

    fn find(&self, found: &str) -> Option<(TypeRef, TypeEntry)> {
        Some((TypeRef::new(found), self.graph.types.find(found)?))
    }

    /// The class that belongs there, if the Java code says so: one of those that
    /// the method returns, the one it takes, or that of the property.
    fn expected(&self) -> Option<String> {
        let (node, scope) = (self.inside.node, Scope::empty(self.graph));
        let method = || {
            let mapper = TypeRef::new(self.mapper.namespace());
            let all = self.graph.methods(&mapper, self.attribute(node, "id"));
            all.into_iter().next()
        };
        let ty = match self.inside.name {
            "ofType" | "javaType" => {
                let name = self.attribute(node, "property");
                let all = scope.properties(&self.class()?);
                all.into_iter().find(|p| p.name == name)?.ty
            }
            "resultType" if self.mapper.name(node) == "selectKey" => {
                self.scope().find(self.attribute(node, "keyProperty"))?.ty
            }
            "resultType" => {
                let found = method()?;
                self.graph.member_type(&found, &found.member().ty)
            }
            "parameterType" => {
                let found = method()?;
                let [only] = &found.member().params[..] else {
                    return None;
                };
                self.graph.member_type(&found, &only.ty)
            }
            _ => return None,
        };
        let is_row = matches!(self.inside.name, "ofType" | "resultType");
        let simple = ty.name.rsplit('.').next().unwrap_or(&ty.name);
        let one = match scope.shape(&ty) {
            Shape::List(one) if is_row => one,
            // `@MapKey("id") Map<Long, Order> all()`
            Shape::Map(_, value) if is_row && matches!(scope.shape(&value), Shape::Bean) => value,
            _ if is_row && matches!(simple, "Optional" | "IPage" | "Page") => ty.args.first()?.clone(),
            _ => ty,
        };
        let is_known = one.dims == 0 && !one.is_unknown();
        is_known.then(|| class_of(&one.name).to_owned())
    }

    /// The classes whose rows this file is about: `OrderMapper extends
    /// BaseMapper<Order>`, or only its name says so.
    fn is_own(&self, class: &TypeEntry, parents: &[TypeRef]) -> bool {
        let name = &class.decl.name;
        parents.iter().flat_map(|p| &p.args).any(|a| a.name == *name)
            || class.decl.simple_name() == without_ending(self.mapper.namespace())
    }

    /// Nothing but tests can use the classes of tests.
    fn is_for_tests(&self, class: &TypeEntry) -> bool {
        let Some(path) = source_path(class).filter(|p| p.to_string_lossy().contains("test")) else {
            return false;
        };
        let module = self.snapshot.reactor.module_of(path);
        module.is_some_and(|m| m.test_sources.iter().any(|s| path.starts_with(s)))
    }
}

/// Classes that do something. They hold no rows.
const WORKERS: [&str; 10] = [
    "Service",
    "Component",
    "Controller",
    "RestController",
    "Configuration",
    "SpringBootApplication",
    "ControllerAdvice",
    "RestControllerAdvice",
    "Repository",
    "Aspect",
];

/// Frameworks that write the statements of their interfaces themselves.
const WRITTEN_FOR_US: [&str; 4] = ["com.baomidou.", "com.mybatisflex.", "tk.mybatis.", "io.mybatis."];

/// What one would write to ask whether there is something.
fn condition(name: &str, shape: &Shape, ty: &TypeRef) -> String {
    let is_text = matches!(ty.name.as_str(), "java.lang.String" | "String");
    match shape {
        Shape::List(_) if ty.dims > 0 => format!("{name} != null and {name}.length > 0"),
        Shape::List(_) => format!("{name} != null and {name}.size() > 0"),
        _ if is_text && ty.dims == 0 => format!("{name} != null and {name} != ''"),
        _ => format!("{name} != null"),
    }
}

impl Project {
    /// What fits an attribute.
    pub(super) fn complete_attribute(
        &self,
        at: &Cursor,
        mapper: &Mapper,
        inside: &Inside,
    ) -> Option<MapperCompletions> {
        let what = what(mapper.name(inside.node), inside.name)?;
        let offset = byte_offset(&at.text, at.offset);
        let snapshot = self.snapshot();
        let view = View::new(&snapshot, Path::new(&at.path));
        let place = Place {
            mapper,
            inside,
            graph: Graph { types: &view },
            snapshot: &snapshot,
        };
        let is_path = matches!(
            what,
            What::Test | What::Collection | What::Value | What::KeyProperty
        );
        let (owner, word) = if is_path {
            word_at(&at.text, inside.value.start, offset)
        } else {
            (String::new(), inside.value.clone())
        };
        let word = word.start..word.end.min(inside.value.end);
        let before = &at.text[inside.value.start..word.start];
        if is_path && (before.matches('\'').count() % 2 == 1 || before.matches('"').count() % 2 == 1) {
            return None;
        }
        let mut out = Fitting {
            typed: &at.text[word.start..offset],
            items: Vec::new(),
        };
        match what {
            What::Test | What::Collection | What::Value => add_names(&place, what, &owner, before, &mut out),
            What::Item => {
                let one = words::one_of(place.attribute(inside.node, "collection"));
                out.name(SuggestionKind::Property, &one, String::new(), 50);
                out.name(SuggestionKind::Property, "item", String::new(), 40);
            }
            What::Element(name) => {
                let own = place.attribute(inside.node, "id");
                for node in mapper.named(name) {
                    let id = place.attribute(node, "id");
                    if !id.is_empty() && (inside.name != "extends" || id != own) {
                        let type_name = place.attribute(node, "type").rsplit('.').next().unwrap_or("");
                        out.name(SuggestionKind::Fragment, id, type_name.to_owned(), 40);
                    }
                }
            }
            What::Method => add_methods(&place, &mut out),
            What::Class => add_classes(&place, &mut out),
            What::Mapper => add_mappers(&place, &mut out),
            What::Property => {
                let wanted = letters(place.attribute(inside.node, "column"));
                let mapped: Vec<&str> = place.others().map(|n| place.attribute(n, "property")).collect();
                for property in Scope::empty(place.graph).properties(&place.class()?) {
                    let rank = match () {
                        () if letters(&property.name) == wanted => 60,
                        () if mapped.contains(&property.name.as_str()) => 10,
                        () => 40,
                    };
                    out.name(
                        SuggestionKind::Property,
                        &property.name,
                        shown(&property.ty),
                        rank,
                    );
                }
            }
            What::KeyProperty => {
                for name in place.scope().below(&owner) {
                    let is_id = name.name == "id";
                    let rank = if is_id { 50 } else { 40 };
                    out.name(SuggestionKind::Property, &name.name, shown(&name.ty), rank);
                }
            }
            What::Column => {
                let tables = self.tables_for(&at.path, mapper.namespace(), true);
                add_columns(&place, &tables, &at.text, &mut out);
            }
            What::Open => {
                let fragment = inside.around.last().filter(|n| mapper.name(n) == "include")?;
                let fragment = mapper.fragment(place.attribute(fragment, "refid"))?;
                for name in names_in_places(&at.text[fragment.inner.clone()]) {
                    if at.text[fragment.inner.clone()].contains(&format!("${{{name}}}")) {
                        out.name(SuggestionKind::Parameter, &name, String::new(), 40);
                    }
                }
            }
        }
        let (from, to) = Units::new(&at.text).range(&word);
        Some(MapperCompletions {
            from,
            to,
            items: out.sorted(),
            is_cut: true,
            is_sorted: true,
        })
    }
}

/// What the program gives, for a condition or a loop.
fn add_names(place: &Place, what: What, owner: &str, before: &str, out: &mut Fitting) {
    let scope = place.scope();
    let kind = SuggestionKind::Property;
    if !owner.is_empty() {
        for name in scope.below(owner) {
            let is_list = matches!(scope.shape(&name.ty), Shape::List(_));
            let rank = if (what == What::Collection) == is_list {
                40
            } else {
                20
            };
            out.name(kind, &name.name, shown(&name.ty), rank);
        }
        let shape = scope.find(owner).map(|n| (scope.shape(&n.ty), n.ty));
        let methods: &[&str] = match shape {
            Some((Shape::List(_), ty)) if ty.dims == 0 => &["size()", "isEmpty()"],
            Some((Shape::Map(..), _)) => &["size()", "isEmpty()"],
            Some((_, ty)) if ty.name == "java.lang.String" && ty.dims == 0 => {
                &["length()", "isEmpty()", "trim()"]
            }
            _ => &[],
        };
        for method in methods.iter().filter(|_| what != What::Collection) {
            out.name(SuggestionKind::Function, method, String::new(), 10);
        }
        return;
    }
    let names = scope.given();
    if what == What::Collection {
        for name in names.iter().filter(|n| n.is_list) {
            out.name(kind, &name.name, name.type_name.clone(), 60);
        }
        for name in &scope.names {
            if !matches!(scope.shape(&name.ty), Shape::Single) {
                out.name(kind, &name.name, shown(&name.ty), 20);
            }
        }
        return;
    }
    // Most conditions are about what is used right below them, and are written
    // only once.
    let (mapper, node) = (place.mapper, place.inside.node);
    let used = names_in_places(&mapper.text[node.inner.clone()]);
    let mut asked: Vec<String> = Vec::new();
    if let Some(statement) = place.statement() {
        for other in mapper.below(statement).iter().filter(|n| n.at != node.at) {
            asked.extend(names_in_test(place.attribute(other, "test")));
        }
    }
    let is_start =
        before.trim().is_empty() || before.trim_end().ends_with(" and") || before.trim_end().ends_with(" or");
    for name in &names {
        let found = scope.find(&name.name);
        let rank = match () {
            () if used.contains(&name.name) => 30,
            () if asked.contains(&name.name) => -30,
            () => 0,
        };
        let ty = found.map_or_else(TypeRef::unknown, |n| n.ty);
        let is_flag = matches!(ty.name.as_str(), "boolean" | "java.lang.Boolean") && ty.dims == 0;
        if what == What::Test && is_start && !is_flag {
            let text = condition(&name.name, &scope.shape(&ty), &ty);
            out.name(
                SuggestionKind::Condition,
                &text,
                name.type_name.clone(),
                50 + rank,
            );
        }
        out.name(
            kind,
            &name.name,
            name.type_name.clone(),
            40 + rank + i32::from(is_flag) * 15,
        );
    }
    for name in &scope.names {
        out.name(kind, &name.name, shown(&name.ty), 10);
    }
    if what == What::Test && !is_start {
        let words = ["and", "or", "null", "not", "true", "false"];
        for (i, word) in words.iter().enumerate() {
            out.name(SuggestionKind::Word, word, String::new(), 5 - i as i32);
        }
    }
}

/// The methods of the interface that have no statement yet.
fn add_methods(place: &Place, out: &mut Fitting) {
    const BEGINNINGS: [(&str, &[&str]); 4] = [
        (
            "select",
            &[
                "select", "get", "find", "list", "query", "count", "page", "search", "load", "exist", "sum",
                "is",
            ],
        ),
        (
            "insert",
            &[
                "insert",
                "add",
                "save",
                "create",
                "batchInsert",
                "batchAdd",
                "batchSave",
            ],
        ),
        (
            "update",
            &[
                "update",
                "modify",
                "set",
                "change",
                "edit",
                "batchUpdate",
                "incr",
                "decr",
                "increase",
                "decrease",
            ],
        ),
        (
            "delete",
            &["delete", "remove", "clear", "batchDelete", "batchRemove"],
        ),
    ];
    let Mapper { root, .. } = place.mapper;
    let own = place.mapper.name(place.inside.node);
    let written: Vec<&str> = root
        .elements()
        .filter(|n| n.at != place.inside.node.at && STATEMENTS.contains(&place.mapper.name(n)))
        .map(|n| place.attribute(n, "id"))
        .collect();
    for found in place.graph.members(&TypeRef::new(place.mapper.namespace())) {
        let method = found.member();
        let owner = &found.owner;
        let is_far = matches!(owner.origin, Origin::Library { .. });
        let is_done = is_far && WRITTEN_FOR_US.iter().any(|p| owner.decl.name.starts_with(p));
        if !needs_statement(method) || is_done || written.contains(&method.name.as_str()) {
            continue;
        }
        let begins = |words: &[&str]| words.iter().any(|w| method.name.starts_with(w));
        let meant = BEGINNINGS
            .iter()
            .find(|(_, words)| begins(words))
            .map(|(name, _)| *name);
        let rank = match meant {
            Some(name) if name == own => 60,
            Some(_) => 10,
            None => 40,
        };
        let rank = if is_far { rank - 30 } else { rank };
        let returned = place.graph.member_type(&found, &method.ty);
        let mut item = suggestion(SuggestionKind::Method, &method.name, shown(&returned), rank);
        item.comment = method.signature().split_off(method.name.len());
        out.add(item);
    }
}

/// The classes for parameters and rows, and the short names MyBatis has for some.
fn add_classes(place: &Place, out: &mut Fitting) {
    let is_short = place.writes_short_names();
    let is_result = place.inside.name != "parameterType";
    let typed = out.typed.to_lowercase();
    let expected = place.expected();
    let is_expected = |class: &str| expected.as_deref() == Some(class);
    let parents = place.graph.supertypes(&TypeRef::new(place.mapper.namespace()));
    let mut others = place.mapper.below(&place.mapper.root);
    others.retain(|n| n.at != place.inside.node.at);
    let used: Vec<&str> = others
        .iter()
        .flat_map(|n| ["type", "resultType", "parameterType", "ofType"].map(|a| place.attribute(n, a)))
        .filter(|name| !name.is_empty())
        .collect();
    for class in place.snapshot.index.types() {
        let is_value = matches!(
            class.decl.kind,
            TypeKind::Class | TypeKind::Record | TypeKind::Enum
        );
        if !is_value || WORKERS.iter().any(|w| class.decl.annotation(w).is_some()) {
            continue;
        }
        let name = &class.decl.name;
        let simple = class.decl.simple_name();
        let package = class.unit().map_or("", |u| u.package.as_str());
        let inner = name.strip_prefix(package).unwrap_or(name).trim_start_matches('.');
        // Some type the package as well.
        let fitting = fit(out.typed, simple).or_else(|| {
            let is_path = typed.contains('.') && name.to_lowercase().starts_with(&typed);
            is_path.then_some(70)
        });
        let Some(fitting) = fitting.filter(|_| !place.is_for_tests(class)) else {
            continue;
        };
        let is_entity = table_name(&class.decl).is_some();
        let last = package.rsplit('.').next().unwrap_or("");
        let is_for_rows = matches!(
            last,
            "entity" | "entities" | "domain" | "model" | "po" | "vo" | "dto" | "bo" | "pojo"
        );
        let is_used = used.iter().any(|u| *u == simple || u == name);
        let rank = match () {
            () if is_expected(name) => 90,
            () => {
                20 + i32::from(is_entity && is_result) * 10
                    + i32::from(is_for_rows) * 10
                    + i32::from(is_used) * 10
                    + i32::from(place.is_own(class, &parents)) * 25
            }
        };
        let full = match package {
            "" => inner.replace('.', "$"),
            package => format!("{package}.{}", inner.replace('.', "$")),
        };
        let insert = if is_short && inner == simple {
            simple.to_owned()
        } else {
            full
        };
        let cursor = insert.encode_utf16().count() as u32;
        out.add_anyway(
            fitting,
            Suggestion {
                insert,
                cursor,
                ..suggestion(SuggestionKind::Class, simple, package.to_owned(), rank)
            },
        );
    }
    if place.inside.name != "type" {
        for (i, (alias, class)) in ALIASES.iter().enumerate() {
            let rank = match () {
                () if is_expected(class) => 90,
                () if out.typed.is_empty() => 60,
                () => 30,
            };
            out.name(SuggestionKind::Word, alias, (*class).to_owned(), rank - i as i32);
        }
    }
}

/// The interfaces that a file can be for.
fn add_mappers(place: &Place, out: &mut Fitting) {
    let typed = out.typed.to_lowercase();
    for class in place.snapshot.index.types() {
        if class.decl.kind != TypeKind::Interface || place.is_for_tests(class) {
            continue;
        }
        let simple = class.decl.simple_name();
        let is_mapper = ["Mapper", "Dao", "DAO"].iter().any(|end| simple.ends_with(end));
        let name = &class.decl.name;
        let is_path = typed.contains('.') && name.to_lowercase().starts_with(&typed);
        let Some(fitting) = fit(out.typed, simple).or(is_path.then_some(70)) else {
            continue;
        };
        if !is_mapper && out.typed.is_empty() {
            continue;
        }
        let package = name.rsplit_once('.').map_or("", |(package, _)| package);
        out.add_anyway(
            fitting,
            Suggestion {
                insert: name.clone(),
                cursor: name.encode_utf16().count() as u32,
                ..suggestion(
                    SuggestionKind::Class,
                    simple,
                    package.to_owned(),
                    if is_mapper { 40 } else { 10 },
                )
            },
        );
    }
}

/// The table whose rows become objects of a class.
fn table_of<'s>(place: &Place, tables: &'s Tables, class: Option<&TypeRef>) -> Option<&'s Table> {
    let all = tables.structure.home_tables();
    let about = |topic: &str| all.iter().find(|t| is_about(&t.name, topic));
    let class = class.and_then(|c| place.find(&c.name));
    let by_class = class.and_then(|(_, entry)| {
        let named = table_name(&entry.decl).and_then(|name| tables.structure.table(None, &name));
        named.or_else(|| about(entry.decl.simple_name()))
    });
    by_class.or_else(|| about(&topic_of(place.graph, place.mapper.namespace())))
}

fn add_columns(place: &Place, tables: &Tables, file: &str, out: &mut Fitting) {
    let class = place.class();
    let table = table_of(place, tables, class.as_ref());
    let property = place.attribute(place.inside.node, "property");
    // `@TableField("nick")` says which one it is.
    let fitting = class
        .as_ref()
        .and_then(|class| {
            let field = place.graph.field(class, property)?;
            column_for(&field, place.graph)
        })
        .map_or_else(|| letters(property), |name| letters(&name));
    let mapped: Vec<&str> = place.others().map(|n| place.attribute(n, "column")).collect();
    let names = names_in(file);
    let is_used = |t: &&Table| names.contains(&t.name.to_lowercase());
    let others = tables.structure.home_tables().iter().filter(is_used);
    let others = others
        .filter(|t| table.is_none_or(|m| m.name != t.name))
        .map(|t| (t, 0));
    for (table, rank) in table.into_iter().map(|t| (t, 30)).chain(others) {
        for column in &table.columns {
            let rank = match () {
                () if !fitting.is_empty() && letters(&column.name) == fitting => rank + 40,
                () if mapped.iter().any(|m| m.eq_ignore_ascii_case(&column.name)) => rank - 20,
                () => rank,
            };
            // The name is enough here, and needs no quotes.
            let mut item = suggestion(
                SuggestionKind::Column,
                &column.name,
                column.type_name.clone(),
                rank,
            );
            item.comment.clone_from(&column.comment);
            if rank < 20 {
                item.detail = format!("{} {}", table.name, column.type_name);
            }
            out.add(item);
        }
    }
}

// ---- where it is written ---------------------------------------------------

/// What an attribute names.
enum Named {
    Name(Name),
    Class(sampan_java::types::TypeEntry),
    Method(Found),
    /// An element of this file.
    Element(Range<usize>),
    /// An element of another one: its namespace and its id.
    Far(String, String),
    Column(String, String),
}

fn named(project: &Project, at: &Cursor, place: &Place, offset: usize) -> Option<Named> {
    let Place {
        mapper,
        inside,
        graph,
        ..
    } = place;
    let value = at.text.get(inside.value.clone())?.trim();
    let element = mapper.name(inside.node);
    let Some(what) = what(element, inside.name) else {
        // On `<sql id>` itself, the places that use it.
        return None;
    };
    let find = |name: &str| graph.types.find(name);
    match what {
        What::Test | What::Collection | What::Value | What::KeyProperty => {
            let (owner, word) = word_at(&at.text, inside.value.start, offset);
            let name = &at.text[word.start..word.end.min(inside.value.end)];
            let path = if owner.is_empty() {
                name.to_owned()
            } else {
                format!("{owner}.{name}")
            };
            place.scope().find(&path).map(Named::Name)
        }
        What::Element(kind) => {
            let found = mapper
                .named(kind)
                .find(|n| mapper.attribute(n, "id") == Some(value));
            if let Some(found) = found {
                return Some(Named::Element(mapper.value(found, "id")?.1));
            }
            let (namespace, id) = value.rsplit_once('.')?;
            if namespace == mapper.namespace() {
                let found = mapper
                    .named(kind)
                    .find(|n| mapper.attribute(n, "id") == Some(id))?;
                return Some(Named::Element(mapper.value(found, "id")?.1));
            }
            Some(Named::Far(namespace.to_owned(), id.to_owned()))
        }
        What::Method => {
            let methods = graph.methods(&TypeRef::new(mapper.namespace()), value);
            methods.into_iter().next().map(Named::Method)
        }
        What::Class | What::Mapper => find(&place.class_named(value)?).map(Named::Class),
        What::Property => {
            let properties = Scope::empty(*graph).properties(&place.class()?);
            properties.into_iter().find(|p| p.name == value).map(Named::Name)
        }
        What::Column => {
            let tables = project.tables_for(&at.path, mapper.namespace(), true);
            let table = table_of(place, &tables, place.class().as_ref())?;
            let column = table.column(value)?;
            Some(Named::Column(table.name.clone(), column.name.clone()))
        }
        What::Item | What::Open => None,
    }
}

/// The first lines of a fragment, for those who only want to know what is in it.
fn first_lines(text: &str) -> String {
    let lines: Vec<&str> = text.trim_matches(['\n', '\r']).trim_end().lines().collect();
    let indent = |l: &&str| l.len() - l.trim_start().len();
    let least = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(indent)
        .min()
        .unwrap_or(0);
    let mut shown: Vec<&str> = lines
        .iter()
        .take(12)
        .map(|l| l.get(least..).unwrap_or(""))
        .collect();
    if lines.len() > 12 {
        shown.push("…");
    }
    shown.join("\n")
}

impl Project {
    fn in_attribute<R>(&self, at: &Cursor, work: impl FnOnce(&Place, usize) -> Option<R>) -> Option<R> {
        let mapper = Mapper::read(&at.text)?;
        let offset = byte_offset(&at.text, at.offset);
        let inside = mapper.attribute_at(offset)?;
        let snapshot = self.snapshot();
        let view = View::new(&snapshot, Path::new(&at.path));
        let place = Place {
            mapper: &mapper,
            inside: &inside,
            graph: Graph { types: &view },
            snapshot: &snapshot,
        };
        work(&place, offset)
    }

    /// From a place in a mapper file to what is named there.
    pub(crate) fn mapper_definition(&self, at: &Cursor) -> Vec<Location> {
        let in_file = |path: &str, text: &str, range: &Range<usize>, title: &str| Location {
            path: path.to_owned(),
            library_type: None,
            span: span_at(text, range.start, range.len()),
            title: title.to_owned(),
            container: Path::new(path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        };
        let found = self.in_attribute(at, |place, offset| {
            let mapper = place.mapper;
            let Some(named) = named(self, at, place, offset) else {
                return Some(
                    users(place)
                        .iter()
                        .map(|r| in_file(&at.path, &at.text, r, &at.text[r.clone()]))
                        .collect(),
                );
            };
            let location = match named {
                Named::Name(name) => self.name_location(at, &name)?,
                Named::Class(class) => self.locate_type(&class),
                Named::Method(method) => self.locate_member(&method),
                Named::Element(range) => in_file(&at.path, &at.text, &range, &at.text[range.clone()]),
                Named::Far(namespace, id) => {
                    let (path, text) = self.mapper_file(&namespace)?;
                    let other = Mapper::read(&text)?;
                    let is_it = |n: &&Node| other.attribute(n, "id") == Some(&id);
                    let is_kind = |n: &&Node| match place.inside.name {
                        "refid" => other.name(n) == "sql",
                        "select" => other.name(n) == "select",
                        _ => other.name(n) == "resultMap",
                    };
                    let node = other.root.elements().find(|n| is_kind(n) && is_it(n))?;
                    in_file(&path.to_string_lossy(), &text, &other.value(node, "id")?.1, &id)
                }
                Named::Column(table, column) => {
                    let tables = self.tables_for(&at.path, mapper.namespace(), false);
                    self.own_tables(tables.kind).place(self, &table, Some(&column))?
                }
            };
            Some(vec![location])
        });
        found.unwrap_or_else(|| self.statement_definition(at).into_iter().collect())
    }

    /// What is known about the name at a place in a mapper file.
    pub(crate) fn mapper_hover(&self, at: &Cursor) -> Option<Hover> {
        let found = self.in_attribute(at, |place, offset| {
            let range = &place.inside.value;
            let hover = |signature: String, container: String, doc: String| Hover {
                signature,
                container,
                doc,
                span: span_at(&at.text, range.start, range.len()),
                default_value: None,
                deprecated: None,
            };
            Some(match named(self, at, place, offset)? {
                Named::Name(name) => {
                    let (_, word) = word_at(&at.text, range.start, offset);
                    self.explain_name(&name, &at.text, &(word.start..word.end.min(range.end)))
                }
                Named::Method(method) => {
                    let returned = place.graph.member_type(&method, &method.member().ty);
                    let doc = self.javadoc(&method.owner, Some(method.member()));
                    hover(
                        format!("{} {}", returned.display(), method.member().signature()),
                        method.owner.decl.name.clone(),
                        doc.unwrap_or_default(),
                    )
                }
                Named::Class(class) => {
                    let name = class.decl.simple_name().to_owned();
                    let package = class.decl.name.rsplit_once('.').map_or("", |(p, _)| p);
                    let doc = self.javadoc(&class, None);
                    hover(name, package.to_owned(), doc.unwrap_or_default())
                }
                Named::Element(id) => {
                    let all = place.mapper.root.elements();
                    let node = all
                        .into_iter()
                        .find(|n| n.at.start <= id.start && id.end <= n.at.end)?;
                    let text = first_lines(&at.text[node.inner.clone()]);
                    hover(
                        format!("<{} id=\"{}\">", place.mapper.name(node), &at.text[id]),
                        String::new(),
                        text,
                    )
                }
                Named::Far(..) | Named::Column(..) => return None,
            })
        });
        found.or_else(|| self.statement_hover(at))
    }
}

/// The places in the file that use a `<sql id>` or a `<resultMap id>`.
fn users(place: &Place) -> Vec<Range<usize>> {
    let Place { mapper, inside, .. } = place;
    let attributes: &[&str] = match (mapper.name(inside.node), inside.name) {
        ("sql", "id") => &["refid"],
        ("resultMap", "id") => &["resultMap", "extends"],
        _ => return Vec::new(),
    };
    let id = plain(place.attribute(inside.node, "id"));
    let all = mapper.below(&mapper.root);
    let values = all
        .iter()
        .flat_map(|n| attributes.iter().filter_map(|a| mapper.value(n, a)));
    let full = format!("{}.{id}", mapper.namespace());
    let mut found: Vec<Range<usize>> = values
        .filter(|(value, _)| *value == id || *value == full)
        .map(|(_, at)| at)
        .collect();
    found.sort_by_key(|r| r.start);
    found
}
