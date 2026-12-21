//! What is in a database: its schemas, its tables, and their rows.

use super::connection::{Connection, Errand, Trouble};
use super::statements::{FIRST_BYTES, LONGEST_TEXT, MOST_TEXT};
use crate::error::{ErrorCode, HostError, Result};
use crate::project::Project;
use sampan_database::bridge::{Bridge, Failure, Query};
use sampan_database::edit::{self, ColumnValue, RowEdit};
use sampan_database::rows::{Answer, Cell, Outcome, Rows};
use sampan_database::sql::{self, text_literal};
use sampan_database::structure::{Keys, Table, TableKind};
use sampan_database::template::{Template, template};
use sampan_database::{Kind, Why, ddl};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use ts_rs::TS;

/// The sessions for rows, and for what can take long.
pub(super) const DATA: &str = "data";
const COUNT: &str = "count";
/// A picture or a document that one looks at. Twice as many letters are sent for it.
const MOST_BYTES: u32 = 12_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TableName {
    pub schema: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SchemaInfo {
    /// Empty for a database that has none.
    pub name: String,
    /// It belongs to the database itself.
    pub is_system: bool,
    /// Names without a schema are looked up here.
    pub is_home: bool,
    /// Somebody wants to see it, or it is the one that is connected to.
    pub is_shown: bool,
}

/// Everything about one table.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TableDetail {
    /// With its columns.
    pub table: Table,
    pub keys: Keys,
    /// The columns that tell one row from all others. Without a key, these are
    /// all that can be compared.
    pub identity: Vec<String>,
    /// Whether that is sure, because of a key.
    pub is_unique: bool,
    /// Rows can be changed here.
    pub is_editable: bool,
}

#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SortBy {
    pub column: String,
    pub descending: bool,
}

/// One page of a table.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RowsRequest {
    pub source: String,
    pub schema: String,
    pub table: String,
    /// What follows `WHERE`.
    pub filter: String,
    pub sort: Vec<SortBy>,
    #[ts(type = "number")]
    pub offset: u64,
    /// No more rows than these. 0 is all.
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TableRows {
    pub set: Rows,
    /// The statement they come from.
    pub sql: String,
    /// How long the database has worked on it, in microseconds.
    #[ts(type = "number")]
    pub micros: u64,
}

/// Changes of rows in one table.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditRequest {
    pub source: String,
    pub schema: String,
    pub table: String,
    pub edits: Vec<RowEdit>,
    /// Only say which statements that would be.
    pub preview: bool,
}

/// One value of one row.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ValueRequest {
    pub source: String,
    pub schema: String,
    pub table: String,
    pub column: String,
    /// What tells the row from all others.
    pub key: Vec<ColumnValue>,
}

impl RowsRequest {
    /// The statement without a limit, and whether it says in which order.
    pub(super) fn query(&self, kind: Kind, primary: &[String]) -> Result<(String, bool)> {
        let mut sql = format!("SELECT * FROM {}", kind.path(&self.schema, &self.table));
        let filter = self.filter.trim().trim_end_matches(';').trim_end();
        if !filter.is_empty() {
            if !sql::is_condition(filter, kind) {
                return Err(HostError::invalid("the condition is not complete"));
            }
            sql = format!("{sql} WHERE {filter}");
        }
        let chosen = self.sort.iter().map(|s| {
            let name = kind.name_of(&s.column);
            if s.descending {
                format!("{name} DESC")
            } else {
                name
            }
        });
        let mut order: Vec<String> = chosen.collect();
        // Otherwise rows would jump around after they were changed. With a
        // condition, this can keep the database from using a better index.
        if order.is_empty() && filter.is_empty() {
            order = primary.iter().map(|c| kind.name_of(c)).collect();
        }
        if !order.is_empty() {
            sql = format!("{sql} ORDER BY {}", order.join(", "));
        }
        Ok((sql, !order.is_empty()))
    }
}

pub(super) fn first_rows(outcome: Outcome) -> Rows {
    outcome
        .answers
        .into_iter()
        .find_map(|a| match a {
            Answer::Rows(rows) => Some(rows),
            Answer::Count { .. } => None,
        })
        .unwrap_or_default()
}

fn first_text(rows: &Rows) -> Option<String> {
    rows.rows.first()?.last()?.text().map(str::to_owned)
}

impl Connection {
    /// Asks for something that changes nothing.
    fn ask<T>(
        &self,
        project: &Project,
        session: &str,
        work: impl Fn(&Bridge, &str) -> std::result::Result<T, Failure>,
    ) -> std::result::Result<T, Trouble> {
        let errand = Errand {
            session,
            schema: "",
            is_repeatable: true,
        };
        self.run(project, &errand, work)
    }

    /// Whether rows can be changed one by one.
    fn is_editable(&self, table: &Table) -> bool {
        // ClickHouse changes whole blocks of rows, and later.
        !self.read_only && table.kind == TableKind::Table && self.kind != Kind::ClickHouse
    }
}

impl Project {
    pub fn database_schemas(&self, source: &str) -> Result<Vec<SchemaInfo>> {
        let connection = self.databases.get(source)?;
        let saved = self.database_settings();
        let chosen = saved
            .sources
            .iter()
            .find(|s| s.id == source)
            .map(|s| s.schemas.clone())
            .unwrap_or_default();
        let home = &connection.about.home;
        let structure = connection.structure.read();
        let info = |name: &String| {
            let is_system = connection.kind.is_system_schema(name);
            let is_home = name == home;
            let is_shown = if chosen.is_empty() {
                // Without a place to start from, everything is interesting.
                is_home || home.is_empty() && !is_system
            } else {
                chosen.contains(name)
            };
            SchemaInfo {
                name: name.clone(),
                is_system,
                is_home,
                is_shown,
            }
        };
        Ok(structure.schemas.iter().map(info).collect())
    }

    pub fn show_schemas(&self, source: &str, schemas: Vec<String>) -> Result<()> {
        self.change_databases(|d| match d.sources.iter_mut().find(|s| s.id == source) {
            Some(saved) => saved.schemas = schemas,
            None => d.sources.push(super::sources::SourceSettings {
                id: source.to_owned(),
                schemas,
                ..Default::default()
            }),
        })
    }

    /// The tables of a schema, without their columns.
    pub fn database_tables(
        self: &Arc<Self>,
        source: &str,
        schema: &str,
        refresh: bool,
    ) -> Result<Vec<Table>> {
        let connection = self.databases.get(source)?;
        if refresh {
            connection.forget(Some(schema));
        }
        let is_new = !connection.structure.read().tables.contains_key(schema);
        let tables = connection.tables(self, schema)?;
        if is_new && (refresh || schema == connection.about.home) {
            self.read_structure(&connection, schema);
        }
        let without_columns = |t: &Table| Table {
            name: t.name.clone(),
            kind: t.kind,
            comment: t.comment.clone(),
            columns: Vec::new(),
        };
        Ok(tables.iter().map(without_columns).collect())
    }

    pub fn table_detail(&self, source: &str, schema: &str, name: &str) -> Result<TableDetail> {
        let connection = self.databases.get(source)?;
        let table = connection.table(self, schema, name)?;
        let keys = connection.keys(self, schema, name)?.as_ref().clone();
        let by_key = keys.identity(&table.columns);
        let is_unique = !by_key.is_empty();
        Ok(TableDetail {
            identity: if is_unique {
                by_key
            } else {
                edit::all_exact(&table.columns)
            },
            is_unique,
            is_editable: connection.is_editable(&table),
            table,
            keys,
        })
    }

    pub fn table_rows(&self, request: &RowsRequest) -> Result<TableRows> {
        let connection = self.databases.get(&request.source)?;
        let kind = connection.kind;
        let primary = match connection.keys(self, &request.schema, &request.table) {
            Ok(keys) => keys.primary.clone(),
            Err(_) => Vec::new(),
        };
        let (whole, has_order) = request.query(kind, &primary)?;
        let page = |limit: u32| {
            if request.limit == 0 {
                whole.clone()
            } else {
                kind.page(&whole, has_order, limit, request.offset)
            }
        };
        let query = Query {
            // One more tells whether there are more.
            sql: page(request.limit.saturating_add(1)),
            rows: request.limit,
            text: LONGEST_TEXT,
            bytes: FIRST_BYTES,
            total: MOST_TEXT,
            fetch: kind.first_rows(),
            is_query: true,
            ..Query::default()
        };
        let outcome = connection.ask(self, DATA, |bridge, session| bridge.execute(session, &query))?;
        let micros = outcome.micros;
        let mut set = first_rows(outcome);
        if request.limit > 0 && kind.counts_rows(request.offset) {
            set.fields.pop();
            for row in &mut set.rows {
                row.pop();
            }
        }
        Ok(TableRows {
            set,
            sql: page(request.limit),
            micros,
        })
    }

    /// How many rows there are: in a table, or in what a query returns.
    pub fn count_rows(&self, request: &RowsRequest, query: &str) -> Result<u64> {
        let connection = self.databases.get(&request.source)?;
        let rows = if query.trim().is_empty() {
            let unsorted = RowsRequest {
                sort: Vec::new(),
                ..request.clone()
            };
            unsorted.query(connection.kind, &[])?.0
        } else {
            query.trim().trim_end_matches(';').to_owned()
        };
        let sql = format!("SELECT COUNT(*) FROM (\n{rows}\n) T__");
        let errand = Errand {
            session: COUNT,
            schema: if query.is_empty() { "" } else { &request.schema },
            is_repeatable: true,
        };
        let found = connection.run(self, &errand, |bridge, session| bridge.rows(session, &sql))?;
        first_text(&found)
            .and_then(|n| n.trim().parse().ok())
            .ok_or_else(|| HostError::new(ErrorCode::Database, "there is no number"))
    }

    /// The statements for changes of rows. They are run unless only a preview
    /// is wanted, all of them or none.
    pub fn edit_rows(&self, request: &EditRequest) -> Result<Vec<String>> {
        let connection = self.databases.get(&request.source)?;
        let table = connection.table(self, &request.schema, &request.table)?;
        if !connection.is_editable(&table) {
            return Err(HostError::new(ErrorCode::ReadOnly, "the connection only reads"));
        }
        let planned = edit::plan(connection.kind, &request.schema, &table, &request.edits);
        let texts = planned.iter().map(|p| p.text.clone()).collect();
        if request.preview || planned.is_empty() {
            return Ok(texts);
        }
        let changes: Vec<_> = planned.into_iter().map(|p| p.change).collect();
        let errand = Errand {
            session: DATA,
            schema: "",
            // If the connection breaks in between, nobody knows what was done.
            is_repeatable: false,
        };
        let done = connection.run(self, &errand, |bridge, session| bridge.change(session, &changes));
        match done {
            Ok(()) => Ok(texts),
            Err(Trouble::Database(f)) if f.why == Why::Count => {
                Err(HostError::new(ErrorCode::NotOneRow, f.code.to_string()))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// A value that was too long to be shown with the others.
    pub fn table_value(&self, request: &ValueRequest) -> Result<Cell> {
        let connection = self.databases.get(&request.source)?;
        let table = connection.table(self, &request.schema, &request.table)?;
        let planned = edit::look_up(
            connection.kind,
            &request.schema,
            &table,
            &request.column,
            &request.key,
        );
        let query = Query {
            sql: planned.change.sql,
            values: planned.change.values,
            rows: 1,
            text: MOST_TEXT,
            bytes: MOST_BYTES,
            total: MOST_TEXT,
            is_query: true,
            ..Query::default()
        };
        let found = connection.ask(self, DATA, |bridge, session| bridge.execute(session, &query))?;
        let mut rows = first_rows(found).rows.into_iter();
        rows.next()
            .and_then(|mut row| row.pop())
            .ok_or_else(|| HostError::not_found("the row"))
    }

    /// The condition that rows with these values meet, or all others.
    pub fn condition_for(
        &self,
        source: &str,
        schema: &str,
        table: &str,
        values: &[ColumnValue],
        is_not: bool,
    ) -> Result<String> {
        let connection = self.databases.get(source)?;
        let table = connection.table(self, schema, table)?;
        Ok(edit::condition(connection.kind, &table, values, is_not))
    }

    /// A statement about a table to begin with. Where names mean those in
    /// `home`, the schema is left out.
    pub fn statement_for(
        &self,
        source: &str,
        schema: &str,
        name: &str,
        home: &str,
        what: Template,
    ) -> Result<String> {
        let TableDetail {
            table,
            identity,
            is_unique,
            ..
        } = self.table_detail(source, schema, name)?;
        let connection = self.databases.get(source)?;
        let kind = connection.kind;
        let home = if home.is_empty() {
            &connection.about.home
        } else {
            home
        };
        let path = if schema.is_empty() || schema == home {
            kind.small_name_of(name)
        } else {
            format!("{}.{}", kind.small_name_of(schema), kind.small_name_of(name))
        };
        let key = if is_unique { identity } else { Vec::new() };
        Ok(template(kind, &path, &table, &key, what))
    }

    /// The statement that makes a table or a view.
    pub fn table_definition(&self, source: &str, schema: &str, name: &str) -> Result<String> {
        let connection = self.databases.get(source)?;
        let kind = connection.kind;
        let table = connection.table(self, schema, name)?;
        let is_view = table.kind == TableKind::View;
        let path = kind.path(schema, name);
        let text = |text: &str| text_literal(text, kind);
        let own = match kind {
            k if k.is_mysql() => {
                let what = if is_view { "VIEW" } else { "TABLE" };
                Some(format!("SHOW CREATE {what} {path}"))
            }
            Kind::Sqlite => Some(format!(
                "SELECT group_concat(sql, ';' || char(10) || char(10)) FROM (SELECT sql FROM sqlite_master WHERE tbl_name = {} AND sql IS NOT NULL ORDER BY type DESC)",
                text(name)
            )),
            k if k.is_oracle() => {
                let what = if is_view { "VIEW" } else { "TABLE" };
                Some(format!(
                    "SELECT DBMS_METADATA.GET_DDL('{what}', {}, {}) FROM DUAL",
                    text(name),
                    text(schema)
                ))
            }
            k if k.is_postgres() && is_view => Some(format!(
                "SELECT 'CREATE VIEW {} AS' || chr(10) || pg_get_viewdef({}::regclass, true)",
                path.replace('\'', "''"),
                text(&path)
            )),
            Kind::ClickHouse => Some(format!("SHOW CREATE TABLE {path}")),
            _ => None,
        };
        if let Some(sql) = own {
            let found = connection.ask(self, DATA, |bridge, session| bridge.rows(session, &sql));
            // `SHOW CREATE VIEW` has more columns, and the second one counts.
            let told = found.ok().and_then(|rows| {
                let row = rows.rows.first()?;
                let at = if kind.is_mysql() { 1 } else { row.len() - 1 };
                row.get(at)?.text().map(|t| t.trim().to_owned())
            });
            if let Some(told) = told.filter(|t| !t.is_empty()) {
                let end = if told.ends_with(';') { "\n" } else { ";\n" };
                return Ok(told + end);
            }
        }
        let keys = connection.keys(self, schema, name)?;
        Ok(ddl::create(kind, schema, &table, &keys))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_ordered_by_the_key_unless_there_is_a_condition() {
        let sql = |filter: &str, sort: &[(&str, bool)]| {
            let request = RowsRequest {
                schema: "shop".to_owned(),
                table: "order".to_owned(),
                filter: filter.to_owned(),
                sort: sort
                    .iter()
                    .map(|(column, descending)| SortBy {
                        column: (*column).to_owned(),
                        descending: *descending,
                    })
                    .collect(),
                ..RowsRequest::default()
            };
            request.query(Kind::Mysql, &["id".to_owned()]).map(|(sql, _)| sql)
        };
        assert_eq!(sql("", &[]).unwrap(), "SELECT * FROM shop.`order` ORDER BY id");
        assert_eq!(
            sql("status = 1;", &[]).unwrap(),
            "SELECT * FROM shop.`order` WHERE status = 1"
        );
        assert_eq!(
            sql("", &[("desc", true), ("id", false)]).unwrap(),
            "SELECT * FROM shop.`order` ORDER BY `desc` DESC, id"
        );
        assert!(sql("1 = 1; drop table x", &[]).is_err());
    }
}
