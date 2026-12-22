//! Mapper SQL as the editor currently shows it. No connection is opened,
//! annotation code is never run, and a preview never executes a statement.
use super::mappers::Tables;
use super::parameters::{Scope, needs_statement, shown};
use super::statements::Units;
use super::strings;
use crate::error::Result;
use crate::files;
use crate::nav::{Cursor, Document, Location, span_at};
use crate::project::{Project, View};
use sampan_database::mapper::preview::{self, MapperChoice, MapperInput, MapperLimit, Rendered};
use sampan_database::mapper::{Mapper, Piece, inspect};
use sampan_database::{Kind, Structure, sql};
use sampan_java::decl::TypeRef;
use sampan_java::types::{Found, Graph};
use serde::Serialize;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use ts_rs::TS;

const MAX_FILE: usize = 1024 * 1024;
const MAX_STATEMENTS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MapperIssueKind {
    Table,
    Column,
    Parameter,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperIssue {
    pub kind: MapperIssueKind,
    pub name: String,
    pub owner: String,
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperStatement {
    pub name: String,
    pub verb: String,
    pub from: u32,
    pub to: u32,
    pub issues: Vec<MapperIssue>,
    /// Statement in XML for a method selected in Java. Issue offsets then refer to the XML.
    pub linked: Option<Location>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperParameter {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperPreview {
    pub sql: String,
    pub choices: Vec<MapperChoice>,
    pub parameters: Vec<MapperParameter>,
    pub ready: bool,
    pub limit: Option<MapperLimit>,
    pub kind: Kind,
    pub source: String,
    pub schema: String,
    pub statement: MapperStatement,
}

struct Query<'a> {
    from: Range<usize>,
    name: String,
    verb: String,
    rendered: Rendered,
    outer: Option<Piece>,
    scope: Option<Scope<'a>>,
}

impl Query<'_> {
    fn issues(&self, units: &mut Units, kind: Kind, structure: &Structure) -> Vec<MapperIssue> {
        let piece = &self.rendered.piece;
        let mut issues = Vec::new();
        let mut report = |kind, name: String, owner: String, at: Range<usize>| {
            if issues.len() >= 64 {
                return;
            }
            let Some(mut range) = piece.origin(&at) else {
                return;
            };
            if let Some(outer) = &self.outer {
                let Some(original) = outer.origin(&range) else {
                    return;
                };
                range = original;
            }
            let (from, to) = units.range(&range);
            issues.push(MapperIssue {
                kind,
                name,
                owner,
                from,
                to,
            });
        };
        if self.rendered.limit.is_some() || piece.text.len() > 128 * 1024 {
            return issues;
        }
        for missing in inspect::missing(&piece.text, kind, structure) {
            let kind = if missing.owner.is_some() {
                MapperIssueKind::Column
            } else {
                MapperIssueKind::Table
            };
            report(kind, missing.name, missing.owner.unwrap_or_default(), missing.at);
        }
        if let Some(scope) = &self.scope {
            for statement in sql::statements(&piece.text, kind).iter().take(1) {
                for p in sql::parameters(&piece.text, statement, kind)
                    .into_iter()
                    .take(256)
                {
                    let token = &piece.text[p.at.clone()];
                    if !token.starts_with("#{") || !token.ends_with('}') || !scope.missing(&p.name) {
                        continue;
                    }
                    if let Some(offset) = token.find(&p.name) {
                        let start = p.at.start + offset;
                        let end = start + p.name.len();
                        report(MapperIssueKind::Parameter, p.name, self.name.clone(), start..end);
                    }
                }
            }
        }
        issues.sort_by_key(|issue| issue.from);
        issues.dedup_by_key(|issue| (issue.from, issue.to));
        issues
    }
}

#[derive(Default)]
struct Reading {
    items: Vec<MapperStatement>,
    preview: Option<MapperPreview>,
}

fn declaration(doc: &Document, method: &Found) -> Option<Range<usize>> {
    let member = method.member();
    if !needs_statement(member) {
        return None;
    }
    let name = member.span.offset as usize;
    let mut node = doc.tree.root_node().descendant_for_byte_range(name, name)?;
    while node.kind() != "method_declaration" {
        node = node.parent()?;
    }
    let declared = node.child_by_field_name("name")?;
    (declared.start_byte() == name && doc.text[declared.byte_range()] == member.name)
        .then(|| node.byte_range())
}

impl Project {
    pub fn mapper_inspect(&self, at: &Cursor, include_xml: bool) -> Result<Vec<MapperStatement>> {
        Ok(self.read_statements(at, None, None, include_xml)?.items)
    }

    pub fn mapper_preview(
        &self,
        at: &Cursor,
        input: &MapperInput,
        source: Option<&str>,
    ) -> Result<Option<MapperPreview>> {
        Ok(self.read_statements(at, Some(input), source, true)?.preview)
    }

    fn read_statements(
        &self,
        at: &Cursor,
        requested: Option<&MapperInput>,
        source: Option<&str>,
        include_xml: bool,
    ) -> Result<Reading> {
        if at.library_type.is_some() || at.text.len() > MAX_FILE {
            return Ok(Reading::default());
        }
        let path = files::resolve(&self.root, &at.path)?;
        let xml = path.extension().is_some_and(|e| e == "xml");
        let java = path.extension().is_some_and(|e| e == "java")
            && (include_xml || at.text.contains("org.apache.ibatis.annotations"));
        if !xml && !java {
            return Ok(Reading::default());
        }
        let snapshot = self.snapshot();
        let default = MapperInput::default();
        let input = requested.unwrap_or(&default);
        let offset = files::byte_offset(&at.text, at.offset);
        let wanted =
            |range: &Range<usize>| requested.is_none() || (range.start <= offset && offset < range.end);
        let mut reading = Reading::default();
        let mut units = Units::new(&at.text);
        let loaded = RefCell::new(HashMap::<String, Option<String>>::new());
        let other = |namespace: &str| {
            let mut loaded = loaded.borrow_mut();
            if let Some(found) = loaded.get(namespace) {
                return found.clone();
            }
            // Cross-file scanning is intentionally bounded. Completion and
            // navigation retain their usual lazy lookup.
            if loaded.len() >= 8 {
                return None;
            }
            let found = self
                .mapper_file(namespace)
                .map(|(_, text)| text)
                .filter(|s| s.len() <= MAX_FILE);
            loaded.insert(namespace.to_owned(), found.clone());
            found
        };
        let inspect = |mapper: &str| self.tables_for(&at.path, mapper, false);
        let alternate = OnceCell::new();
        let mut process = |query: Query, tables: &Tables, kind, linked: Option<(Location, &mut Units)>| {
            let source_id = tables.source.as_ref().map(|s| s.view.id.as_str()).unwrap_or("");
            let same = source.is_none_or(|selected| selected == source_id);
            let fallback = Structure::default();
            let structure = if same {
                &tables.structure
            } else if let Some(id) = source.filter(|s| !s.is_empty()) {
                alternate.get_or_init(|| self.tables_without_connection(id, kind, ""))
            } else {
                &fallback
            };
            let (issues, linked) = match linked {
                None => (query.issues(&mut units, kind, structure), None),
                Some((target, xml)) => (query.issues(xml, kind, structure), Some(target)),
            };
            let (from, to) = units.range(&query.from);
            let item = MapperStatement {
                name: query.name,
                verb: query.verb,
                from,
                to,
                issues,
                linked,
            };
            if requested.is_none() {
                reading.items.push(item);
                return;
            }
            let filled = query.rendered.bind(input, kind);
            let parameters = filled
                .names
                .into_iter()
                .map(|name| {
                    let ty = query
                        .scope
                        .as_ref()
                        .and_then(|scope| scope.find(&name))
                        .map(|found| shown(&found.ty))
                        .unwrap_or_default();
                    MapperParameter { name, ty }
                })
                .collect();
            reading.preview = Some(MapperPreview {
                sql: filled.sql,
                choices: query.rendered.choices,
                parameters,
                ready: filled.ready,
                limit: filled.limit,
                kind,
                source: source.unwrap_or(source_id).to_owned(),
                schema: if same {
                    tables.schema.clone()
                } else {
                    String::new()
                },
                statement: item,
            });
        };
        let override_kind = source
            .filter(|s| !s.is_empty())
            .map(|s| self.source(s).map(|s| s.view.kind))
            .transpose()?;
        if xml {
            let Some(mapper) = Mapper::read(&at.text) else {
                return Ok(reading);
            };
            let tables = inspect(mapper.namespace());
            let kind = override_kind.unwrap_or(tables.kind);
            let view = View::new(&snapshot, &path);
            let graph = Graph { types: &view };
            let ty = TypeRef::new(mapper.namespace());
            for node in mapper
                .root
                .elements()
                .filter(|n| matches!(mapper.name(n), "select" | "insert" | "update" | "delete"))
                .filter(|n| wanted(&n.at))
                .take(MAX_STATEMENTS)
            {
                let name = mapper.attribute(node, "id").unwrap_or("");
                let methods = graph.methods(&ty, name);
                let scope = match methods.as_slice() {
                    [method] => Scope::checked(graph, method),
                    _ => None,
                };
                let rendered = preview::render(&mapper, node, kind, input, &other);
                process(
                    Query {
                        from: node.at.clone(),
                        name: name.to_owned(),
                        verb: mapper.name(node).to_uppercase(),
                        rendered,
                        scope,
                        outer: None,
                    },
                    &tables,
                    kind,
                    None,
                );
            }
        } else {
            let doc = Document::new(&snapshot, Path::new(&at.path), at.text.clone(), true);
            let graph = Graph { types: &doc.view };
            let mut known = HashMap::new();
            for item in strings::annotations(&doc, graph)
                .into_iter()
                .filter(|s| wanted(&s.at))
            {
                let tables = known
                    .entry(item.mapper.clone())
                    .or_insert_with(|| inspect(&item.mapper));
                let kind = override_kind.unwrap_or(tables.kind);
                let scope = item
                    .method
                    .as_ref()
                    .and_then(|method| Scope::checked(graph, method));
                let (mut rendered, outer) = if item.piece.text.trim_start().starts_with("<script") {
                    let script = Mapper::script(&item.piece.text);
                    let mut rendered = Rendered {
                        limit: Some(MapperLimit::Incomplete),
                        ..Default::default()
                    };
                    if let Some(root) = script.root.elements().find(|n| script.name(n) == "script") {
                        rendered = preview::render(&script, root, kind, input, &other);
                        if !item.piece.text[root.at.end..].trim().is_empty() {
                            rendered.limit = Some(MapperLimit::Incomplete);
                        }
                    }
                    (rendered, Some(item.piece))
                } else {
                    (
                        Rendered {
                            piece: item.piece,
                            ..Default::default()
                        },
                        None,
                    )
                };
                if !item.complete {
                    rendered.limit = Some(MapperLimit::Incomplete);
                }
                process(
                    Query {
                        from: item.at,
                        name: item.name,
                        verb: item.verb,
                        rendered,
                        scope,
                        outer,
                    },
                    tables,
                    kind,
                    None,
                );
            }
            // Looking up XML is an explicit action. Background diagnostics for
            // annotations never scan the project for unrelated mapper files.
            if include_xml {
                for class in doc
                    .unit
                    .types
                    .iter()
                    .filter(|c| c.members.iter().any(needs_statement))
                    .take(8)
                {
                    let Some((path, text)) =
                        self.mapper_file(&class.name).filter(|(_, s)| s.len() <= MAX_FILE)
                    else {
                        continue;
                    };
                    let Some(mapper) = Mapper::read(&text) else {
                        continue;
                    };
                    let mut xml = Units::new(&text);
                    let ty = TypeRef::new(&class.name);
                    let tables = known
                        .entry(class.name.clone())
                        .or_insert_with(|| inspect(&class.name));
                    let kind = override_kind.unwrap_or(tables.kind);
                    let mut candidates = std::collections::BTreeMap::new();
                    for node in mapper
                        .root
                        .elements()
                        .filter(|n| matches!(mapper.name(n), "select" | "insert" | "update" | "delete"))
                    {
                        if let Some((id, range)) = mapper.value(node, "id") {
                            candidates
                                .entry(id)
                                .and_modify(|old| *old = None)
                                .or_insert(Some((node, range)));
                        }
                    }
                    for (id, (node, range)) in candidates
                        .into_iter()
                        .filter_map(|(id, pair)| Some((id, pair?)))
                        .take(MAX_STATEMENTS)
                    {
                        let methods = graph.methods(&ty, id);
                        let [method] = methods.as_slice() else { continue };
                        if method.owner.decl.name != class.name {
                            continue;
                        }
                        let Some(from) = declaration(&doc, method).filter(wanted) else {
                            continue;
                        };
                        let linked = Location {
                            path: path.to_string_lossy().into_owned(),
                            library_type: None,
                            title: id.to_owned(),
                            container: class.name.clone(),
                            span: span_at(&text, range.start, range.len()),
                        };
                        let rendered = preview::render(&mapper, node, kind, input, &other);
                        process(
                            Query {
                                from,
                                name: id.to_owned(),
                                verb: mapper.name(node).to_uppercase(),
                                scope: Scope::checked(graph, method),
                                rendered,
                                outer: None,
                            },
                            tables,
                            kind,
                            Some((linked, &mut xml)),
                        );
                    }
                }
                reading.items.sort_by_key(|s| s.from);
            }
        }
        Ok(reading)
    }
}
