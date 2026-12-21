//! Schemas, tables and columns: what there is in a database.

use crate::bridge::{Bridge, Question, Result};
use crate::kind::Kind;
use crate::rows::{Named, Rows, Sense, types};
use crate::sql::{self, Sort, text_literal};
use crate::words;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TableKind {
    #[default]
    Table,
    View,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "DatabaseTable")]
pub struct Table {
    pub name: String,
    pub kind: TableKind,
    pub comment: String,
    /// Empty until somebody has asked for them.
    pub columns: Vec<Column>,
}

impl Table {
    /// Adds what only another description of the table says. Tells whether
    /// there was anything.
    pub fn add(&mut self, other: &Table) -> bool {
        let mut is_new = self.comment.is_empty() && !other.comment.is_empty();
        if is_new {
            self.comment.clone_from(&other.comment);
        }
        for column in &other.columns {
            let name = words::letters(&column.name);
            match self.columns.iter_mut().find(|c| words::letters(&c.name) == name) {
                Some(known) if known.comment.is_empty() && !column.comment.is_empty() => {
                    known.comment.clone_from(&column.comment);
                    is_new = true;
                }
                Some(_) => {}
                None => {
                    self.columns.push(column.clone());
                    is_new = true;
                }
            }
        }
        is_new
    }

    pub fn column(&self, name: &str) -> Option<&Column> {
        let exact = self.columns.iter().find(|c| c.name == name);
        exact.or_else(|| self.columns.iter().find(|c| c.name.eq_ignore_ascii_case(name)))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "TableColumn")]
pub struct Column {
    pub name: String,
    /// As one would write it: `varchar(64)`.
    pub type_name: String,
    #[serde(skip)]
    pub jdbc_type: i32,
    pub sense: Sense,
    pub nullable: bool,
    /// The value it gets by itself, as the database writes it.
    pub default: Option<String>,
    pub comment: String,
    /// It counts up.
    pub counts: bool,
    /// It is computed from others, so nobody can write to it.
    pub computed: bool,
    /// Part of the primary key.
    pub key: bool,
}

impl Column {
    /// The values it can have, if it is an `enum('a','b')`.
    pub fn choices(&self) -> Vec<String> {
        let lower = self.type_name.to_lowercase();
        if !lower.starts_with("enum(") && !lower.starts_with("set(") {
            return Vec::new();
        }
        sql::tokens(&self.type_name, Kind::Other)
            .iter()
            .filter(|t| t.sort == Sort::Text && !t.is_open)
            .map(|t| t.name_of_text(&self.type_name))
            .collect()
    }
}

/// What ties the rows of a table together, and to those of others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "TableKeys")]
pub struct Keys {
    /// The columns of the primary key, in its order.
    pub primary: Vec<String>,
    pub indexes: Vec<Index>,
    pub foreign: Vec<Foreign>,
    /// The foreign keys of other tables that lead here.
    pub referring: Vec<Foreign>,
}

impl Keys {
    /// The columns that tell one row from all others: the primary key, or else
    /// an index that is unique and whose columns always have a value.
    pub fn identity(&self, columns: &[Column]) -> Vec<String> {
        if !self.primary.is_empty() {
            return self.primary.clone();
        }
        let is_there = |name: &String| columns.iter().any(|c| c.name == *name && !c.nullable);
        self.indexes
            .iter()
            .filter(|i| i.unique && !i.columns.is_empty() && i.columns.iter().all(is_there))
            .min_by_key(|i| i.columns.len())
            .map(|i| i.columns.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "TableIndex")]
pub struct Index {
    pub name: String,
    pub unique: bool,
    pub columns: Vec<String>,
}

/// A foreign key: `columns` of one table have the values of `to` in `table`.
/// Among those that lead here, `table` is the other table, and `columns` are its.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "ForeignKey")]
pub struct Foreign {
    pub name: String,
    pub columns: Vec<String>,
    pub schema: String,
    pub table: String,
    pub to: Vec<String>,
}

/// A foreign key and the table that has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub table: String,
    pub key: Foreign,
}

/// Asks a database about its structure.
pub struct Inspector<'b> {
    pub bridge: &'b Bridge,
    pub session: &'b str,
    pub kind: Kind,
    /// The database that is connected to, where that is not the schema.
    pub catalog: &'b str,
}

impl Inspector<'_> {
    /// The names of all schemas. One without a name stands for a database that
    /// has none.
    pub fn schemas(&self) -> Result<Vec<String>> {
        if self.kind == Kind::Sqlite {
            return Ok(vec![String::new()]);
        }
        let (what, label) = if self.kind.uses_catalogs() {
            ("catalogs", "TABLE_CAT")
        } else {
            ("schemas", "TABLE_SCHEM")
        };
        let found = self.bridge.describe(
            self.session,
            Question {
                what,
                ..Question::default()
            },
        )?;
        let mut names: Vec<String> = found
            .by_name()
            .filter(|r| {
                // SQL Server has those of the other databases as well.
                let catalog = r.get("TABLE_CATALOG").unwrap_or_default();
                self.kind != Kind::SqlServer || catalog.is_empty() || catalog == self.catalog
            })
            .map(|r| r.text(label))
            .filter(|n| !n.is_empty())
            .collect();
        names.sort_by_key(|n| (n.to_lowercase(), n.clone()));
        names.dedup();
        if names.is_empty() {
            names.push(String::new());
        }
        Ok(names)
    }

    fn ask(&self, what: &str, schema: &str, name: Option<&str>, kinds: &[&str]) -> Result<Rows> {
        let schema = (!schema.is_empty()).then_some(schema);
        let question = if self.kind.uses_catalogs() {
            Question {
                what,
                catalog: schema,
                schema: None,
                name,
                kinds,
            }
        } else {
            let catalog = (self.kind == Kind::SqlServer && !self.catalog.is_empty()).then_some(self.catalog);
            Question {
                what,
                catalog,
                schema,
                name,
                kinds,
            }
        };
        self.bridge.describe(self.session, question)
    }

    fn text(&self, text: &str) -> String {
        text_literal(text, self.kind)
    }

    /// The tables and views of a schema, without their columns.
    pub fn tables(&self, schema: &str) -> Result<Vec<Table>> {
        let mut tables: Vec<Table> = if self.kind.is_mysql() {
            let sql = format!(
                "SELECT TABLE_NAME, TABLE_TYPE, TABLE_COMMENT FROM information_schema.TABLES WHERE TABLE_SCHEMA = {}",
                self.text(schema)
            );
            let found = self.bridge.rows(self.session, &sql)?;
            found.by_name().map(|r| table(r, "TABLE_COMMENT")).collect()
        } else if self.kind == Kind::Sqlite {
            let sql = format!(
                "SELECT m.name AS TABLE_NAME, m.type AS TABLE_TYPE FROM sqlite_master m WHERE {SQLITE_OWN}"
            );
            let found = self.bridge.rows(self.session, &sql)?;
            found.by_name().map(|r| table(r, "REMARKS")).collect()
        } else {
            const KINDS: [&str; 6] = [
                "TABLE",
                "BASE TABLE",
                "VIEW",
                "MATERIALIZED VIEW",
                "PARTITIONED TABLE",
                "FOREIGN TABLE",
            ];
            let found = self.ask("tables", schema, Some("%"), &KINDS)?;
            found.by_name().map(|r| table(r, "REMARKS")).collect()
        };
        tables.retain(|t| !t.name.is_empty());
        tables.sort_by_key(|t| (t.kind == TableKind::View, t.name.to_lowercase()));
        tables.dedup_by(|a, b| a.name == b.name);
        Ok(tables)
    }

    /// The columns of one table, or of all tables in a schema, by table.
    pub fn columns(&self, schema: &str, name: Option<&str>) -> Result<HashMap<String, Vec<Column>>> {
        let mut all: HashMap<String, Vec<Column>> = HashMap::new();
        if self.kind.is_mysql() {
            let only = name.map_or_else(String::new, |n| format!(" AND TABLE_NAME = {}", self.text(n)));
            let sql = format!(
                "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY, EXTRA, COLUMN_COMMENT \
                 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = {}{only} ORDER BY TABLE_NAME, ORDINAL_POSITION",
                self.text(schema)
            );
            for row in self.bridge.rows(self.session, &sql)?.by_name() {
                all.entry(row.text("TABLE_NAME"))
                    .or_default()
                    .push(mysql_column(row));
            }
            return Ok(all);
        }
        if self.kind == Kind::Sqlite {
            let only = name.map_or_else(String::new, |n| format!(" AND m.name = {}", self.text(n)));
            let sql = format!(
                "SELECT m.name AS TABLE_NAME, m.sql AS SOURCE, p.* FROM sqlite_master m \
                 JOIN pragma_table_xinfo(m.name) p WHERE {SQLITE_OWN}{only} ORDER BY m.name, p.cid"
            );
            for row in self.bridge.rows(self.session, &sql)?.by_name() {
                let columns = all.entry(row.text("TABLE_NAME")).or_default();
                columns.push(sqlite_column(row));
            }
            return Ok(all);
        }
        // An underscore in the name stands for any character, so others can be
        // in the answer too.
        let found = self.ask("columns", schema, Some(name.unwrap_or("%")), &[])?;
        for row in found.by_name() {
            let table = row.text("TABLE_NAME");
            if name.is_none_or(|n| n == table) {
                all.entry(table).or_default().push(column(row));
            }
        }
        if let Some(name) = name
            && let Some(columns) = all.get_mut(name)
        {
            let primary = self.primary(schema, name).unwrap_or_default();
            for column in columns {
                column.key = primary.contains(&column.name);
            }
        }
        Ok(all)
    }

    fn primary(&self, schema: &str, table: &str) -> Result<Vec<String>> {
        let found = self.ask("primary", schema, Some(table), &[])?;
        let mut columns: Vec<(i64, String)> = found
            .by_name()
            .map(|r| (r.number("KEY_SEQ").unwrap_or(0), r.text("COLUMN_NAME")))
            .collect();
        columns.sort();
        Ok(columns.into_iter().map(|(_, name)| name).collect())
    }

    pub fn keys(&self, schema: &str, table: &str) -> Result<Keys> {
        if self.kind.is_mysql() {
            return self.mysql_keys(schema, table);
        }
        let primary = self.primary(schema, table)?;
        // Views have none of these, and some drivers call that a mistake.
        let maybe = |what: &str| self.ask(what, schema, Some(table), &[]).unwrap_or_default();
        let indexes = indexes(&maybe("indexes"), "INDEX_NAME", "ORDINAL_POSITION");
        let foreign = foreign(
            &maybe("foreign"),
            [
                "FK_NAME",
                "FKCOLUMN_NAME",
                "PKTABLE_SCHEM",
                "PKTABLE_NAME",
                "PKCOLUMN_NAME",
            ],
        );
        let referring = self::foreign(
            &maybe("referring"),
            [
                "FK_NAME",
                "FKCOLUMN_NAME",
                "FKTABLE_SCHEM",
                "FKTABLE_NAME",
                "PKCOLUMN_NAME",
            ],
        );
        Ok(Keys {
            primary,
            indexes,
            foreign,
            referring,
        })
    }

    /// All foreign keys of a schema. Where they can only be had table by table,
    /// there are none.
    pub fn links(&self, schema: &str) -> Vec<Link> {
        const JDBC: [&str; 5] = [
            "FK_NAME",
            "FKCOLUMN_NAME",
            "PKTABLE_SCHEM",
            "PKTABLE_NAME",
            "PKCOLUMN_NAME",
        ];
        let (found, table, names) = if self.kind.is_mysql() {
            let of_schema = format!(
                "TABLE_SCHEMA = {} AND REFERENCED_TABLE_NAME IS NOT NULL",
                self.text(schema)
            );
            let found = self.bridge.rows(self.session, &mysql_links(&of_schema));
            (found, "TABLE_NAME", MYSQL_AWAY)
        } else if self.kind == Kind::Sqlite {
            let sql = format!(
                "SELECT m.name AS OWNER, m.name || f.id AS NAME, f.*, '' AS HOME FROM sqlite_master m \
                 JOIN pragma_foreign_key_list(m.name) f WHERE {SQLITE_OWN} ORDER BY m.name, f.id, f.seq"
            );
            let names = ["NAME", "from", "HOME", "table", "to"];
            (self.bridge.rows(self.session, &sql), "OWNER", names)
        } else if self.kind.is_postgres() || self.kind.is_oracle() {
            (self.ask("foreign", schema, None, &[]), "FKTABLE_NAME", JDBC)
        } else {
            return Vec::new();
        };
        let found = found.unwrap_or_default();
        let mut links: Vec<Link> = Vec::new();
        // The keys of different tables can have the same name.
        let mut start = 0;
        let owners: Vec<String> = found.by_name().map(|r| r.text(table)).collect();
        for end in 1..=owners.len() {
            if end < owners.len() && owners[end] == owners[start] {
                continue;
            }
            let own = Rows {
                fields: found.fields.clone(),
                rows: found.rows[start..end].to_vec(),
                more: false,
            };
            links.extend(foreign(&own, names).into_iter().map(|key| Link {
                table: owners[start].clone(),
                key,
            }));
            start = end;
        }
        links
    }

    fn mysql_keys(&self, schema: &str, table: &str) -> Result<Keys> {
        let (schema, table) = (self.text(schema), self.text(table));
        let sql = format!(
            "SELECT INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = {schema} AND TABLE_NAME = {table} ORDER BY INDEX_NAME, SEQ_IN_INDEX"
        );
        let mut indexes = indexes(
            &self.bridge.rows(self.session, &sql)?,
            "INDEX_NAME",
            "SEQ_IN_INDEX",
        );
        let primary = indexes.iter().position(|i| i.name == "PRIMARY");
        let primary = primary.map_or_else(Vec::new, |i| indexes.remove(i).columns);
        let away =
            format!("TABLE_SCHEMA = {schema} AND TABLE_NAME = {table} AND REFERENCED_TABLE_NAME IS NOT NULL");
        let here = format!("REFERENCED_TABLE_SCHEMA = {schema} AND REFERENCED_TABLE_NAME = {table}");
        let foreign = foreign(&self.bridge.rows(self.session, &mysql_links(&away))?, MYSQL_AWAY);
        let referring = self::foreign(
            &self.bridge.rows(self.session, &mysql_links(&here))?,
            [
                "CONSTRAINT_NAME",
                "COLUMN_NAME",
                "TABLE_SCHEMA",
                "TABLE_NAME",
                "REFERENCED_COLUMN_NAME",
            ],
        );
        Ok(Keys {
            primary,
            indexes,
            foreign,
            referring,
        })
    }
}

/// What tells where a foreign key of MySQL leads, see [`foreign`].
const MYSQL_AWAY: [&str; 5] = [
    "CONSTRAINT_NAME",
    "COLUMN_NAME",
    "REFERENCED_TABLE_SCHEMA",
    "REFERENCED_TABLE_NAME",
    "REFERENCED_COLUMN_NAME",
];

fn mysql_links(wanted: &str) -> String {
    format!(
        "SELECT CONSTRAINT_NAME, TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, \
         REFERENCED_COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE WHERE {wanted} \
         ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION"
    )
}

fn table(row: Named, comment: &str) -> Table {
    let kind = if row.text("TABLE_TYPE").to_uppercase().contains("VIEW") {
        TableKind::View
    } else {
        TableKind::Table
    };
    let comment = row.text(comment);
    Table {
        name: row.text("TABLE_NAME"),
        kind,
        // MySQL says this about every view.
        comment: if comment == "VIEW" { String::new() } else { comment },
        columns: Vec::new(),
    }
}

fn mysql_column(row: Named) -> Column {
    let (type_name, data_type) = (row.text("COLUMN_TYPE"), row.text("DATA_TYPE"));
    let extra = row.text("EXTRA").to_uppercase();
    let jdbc_type = mysql_type(&data_type);
    let default = row.get("COLUMN_DEFAULT").map(|d| {
        let is_text = matches!(Sense::of(jdbc_type, &data_type), Sense::Text | Sense::Time)
            && !extra.contains("DEFAULT_GENERATED")
            && !d.to_uppercase().starts_with("CURRENT_TIMESTAMP")
            && !d.starts_with('\'')
            && d != "NULL";
        if is_text { format!("'{d}'") } else { d.to_owned() }
    });
    Column {
        name: row.text("COLUMN_NAME"),
        sense: Sense::of(jdbc_type, &data_type),
        type_name,
        jdbc_type,
        nullable: row.text("IS_NULLABLE").eq_ignore_ascii_case("YES"),
        // MariaDB writes the absence of a value as a word.
        default: default.filter(|d| d != "NULL"),
        comment: row.text("COLUMN_COMMENT"),
        counts: extra.contains("AUTO_INCREMENT"),
        computed: extra.contains("VIRTUAL GENERATED") || extra.contains("STORED GENERATED"),
        key: row.text("COLUMN_KEY") == "PRI",
    }
}

/// The tables and views that somebody has made, not those that SQLite needs.
const SQLITE_OWN: &str = r"m.type IN ('table', 'view') AND m.name NOT LIKE 'sqlite\_%' ESCAPE '\'";

fn sqlite_column(row: Named) -> Column {
    let type_name = row.text("type");
    let jdbc_type = sqlite_type(&type_name);
    let is_key = row.number("pk").is_some_and(|n| n > 0);
    // Such a column is another name for the number every row has anyway.
    let is_row_number = is_key && type_name.eq_ignore_ascii_case("INTEGER");
    Column {
        name: row.text("name"),
        sense: Sense::of(jdbc_type, &type_name),
        jdbc_type,
        nullable: row.number("notnull") != Some(1) && !is_row_number,
        default: row.get("dflt_value").map(str::to_owned),
        comment: String::new(),
        counts: is_row_number && row.text("SOURCE").to_uppercase().matches("PRIMARY KEY").count() == 1,
        // 2 and 3 are for those that are computed when read, or when written.
        computed: row.number("hidden").is_some_and(|n| n >= 2),
        key: is_key,
        type_name,
    }
}

/// SQLite takes any name for a type, and looks for a few parts in it.
fn sqlite_type(name: &str) -> i32 {
    let name = name.to_uppercase();
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    if has(&["INT"]) {
        types::BIGINT
    } else if has(&["CHAR", "CLOB", "TEXT"]) {
        types::VARCHAR
    } else if has(&["BLOB"]) {
        types::BLOB
    } else if has(&["REAL", "FLOA", "DOUB"]) {
        types::DOUBLE
    } else if has(&["DATE", "TIME"]) {
        types::TIMESTAMP
    } else if has(&["DEC", "NUM", "BOOL"]) {
        types::DECIMAL
    } else {
        types::VARCHAR
    }
}

/// The number JDBC has for a type of MySQL.
fn mysql_type(name: &str) -> i32 {
    match name.to_lowercase().as_str() {
        "tinyint" => types::TINYINT,
        "smallint" | "year" => types::SMALLINT,
        "mediumint" | "int" | "integer" => types::INTEGER,
        "bigint" => types::BIGINT,
        "decimal" | "numeric" => types::DECIMAL,
        "float" => types::REAL,
        "double" => types::DOUBLE,
        "bit" => types::BIT,
        "date" => types::DATE,
        "time" => types::TIME,
        "datetime" | "timestamp" => types::TIMESTAMP,
        "binary" | "varbinary" => types::VARBINARY,
        "tinyblob" | "blob" | "mediumblob" | "longblob" | "geometry" => types::BLOB,
        "tinytext" | "text" | "mediumtext" | "longtext" => types::LONGVARCHAR,
        _ => types::VARCHAR,
    }
}

fn is_yes(text: Option<&str>) -> bool {
    text.is_some_and(|t| {
        ["YES", "TRUE", "1", "Y"]
            .iter()
            .any(|y| t.eq_ignore_ascii_case(y))
    })
}

fn column(row: Named) -> Column {
    let type_name = row.text("TYPE_NAME");
    let jdbc_type = row.number("DATA_TYPE").unwrap_or(0) as i32;
    let sense = Sense::of(jdbc_type, &type_name);
    let size = row.number("COLUMN_SIZE").unwrap_or(0);
    let digits = row.number("DECIMAL_DIGITS").unwrap_or(0);
    let default = row.text("COLUMN_DEF").trim().to_owned();
    let counts = is_yes(row.get("IS_AUTOINCREMENT"));
    Column {
        name: row.text("COLUMN_NAME"),
        type_name: full_type(&type_name, jdbc_type, size, digits),
        jdbc_type,
        sense,
        // 0 is the only answer that promises a value.
        nullable: row.number("NULLABLE") != Some(0),
        // That of PostgreSQL only says where the next number comes from.
        default: (!default.is_empty() && !default.eq_ignore_ascii_case("null") && !counts).then_some(default),
        comment: row.text("REMARKS"),
        counts,
        computed: is_yes(row.get("IS_GENERATEDCOLUMN")),
        key: false,
    }
}

/// `VARCHAR` and 64 become `VARCHAR(64)`.
fn full_type(name: &str, jdbc_type: i32, size: i64, digits: i64) -> String {
    let lower = name.to_lowercase();
    // What drivers say for "as long as you like".
    let is_limit = (1..100_000_000).contains(&size);
    let has_length = lower.contains("char") || lower.starts_with("varbinary") || lower == "raw";
    if name.contains('(') || !is_limit {
        return name.to_owned();
    }
    match jdbc_type {
        _ if has_length => format!("{name}({size})"),
        types::DECIMAL | types::NUMERIC if digits > 0 => format!("{name}({size},{digits})"),
        // Without a scale, Oracle has numbers of any size.
        types::DECIMAL | types::NUMERIC if digits == 0 && size < 38 => format!("{name}({size})"),
        _ => name.to_owned(),
    }
}

/// Groups rows, one for each column of an index.
fn indexes(rows: &Rows, name: &str, position: &str) -> Vec<Index> {
    let mut found: Vec<(Index, Vec<(i64, String)>)> = Vec::new();
    for row in rows.by_name() {
        let (index, column) = (row.text(name), row.text("COLUMN_NAME"));
        // Some drivers put statistics in between.
        if index.is_empty() {
            continue;
        }
        let place = (row.number(position).unwrap_or(0), column);
        match found.iter_mut().find(|(i, _)| i.name == index) {
            Some((_, columns)) => columns.push(place),
            None => {
                let unique = !is_yes(row.get("NON_UNIQUE"));
                let index = Index {
                    name: index,
                    unique,
                    columns: Vec::new(),
                };
                found.push((index, vec![place]));
            }
        }
    }
    found
        .into_iter()
        .map(|(mut index, mut columns)| {
            columns.sort();
            index.columns = columns.into_iter().map(|(_, c)| c).collect();
            index
        })
        .collect()
}

/// Groups rows, one for each pair of columns. The names are those of the key,
/// its column, the schema and the table at the other end, and the column there.
fn foreign(rows: &Rows, names: [&str; 5]) -> Vec<Foreign> {
    let mut found: Vec<Foreign> = Vec::new();
    let [key, column, schema, table, to] = names;
    let mut last_position = 0;
    for row in rows.by_name() {
        let (name, other) = (row.text(key), row.text(table));
        // Without names, the counting starts again with each key.
        let position = row.number("KEY_SEQ").unwrap_or(i64::from(name.is_empty()));
        let goes_on = found.last().is_some_and(|f| {
            f.name == name && f.table == other && (!name.is_empty() || position > last_position)
        });
        last_position = position;
        if !goes_on {
            let mut other_schema = row.text(schema);
            if other_schema.is_empty() {
                other_schema = row.text(&schema.replace("_SCHEM", "_CAT"));
            }
            found.push(Foreign {
                name,
                table: other,
                schema: other_schema,
                ..Foreign::default()
            });
        }
        if let Some(last) = found.last_mut() {
            last.columns.push(row.text(column));
            last.to.push(row.text(to));
        }
    }
    found
}

/// What is known about a database so far.
#[derive(Debug, Clone, Default)]
pub struct Structure {
    /// Where names without a schema are looked up.
    pub home: String,
    pub schemas: Vec<String>,
    /// The tables of the schemas that somebody has looked at.
    pub tables: HashMap<String, Arc<Vec<Table>>>,
    /// The foreign keys of the tables at home.
    pub links: Arc<Vec<Link>>,
}

impl Structure {
    pub fn home_tables(&self) -> &[Table] {
        self.tables.get(&self.home).map_or(&[], |t| t)
    }

    /// The schema a name means, whatever its case.
    pub fn schema(&self, name: &str) -> Option<&str> {
        let exact = self.schemas.iter().find(|s| *s == name);
        exact
            .or_else(|| self.schemas.iter().find(|s| s.eq_ignore_ascii_case(name)))
            .map(String::as_str)
    }

    pub fn in_schema(&self, name: &str) -> &[Table] {
        let tables = self.schema(name).and_then(|s| self.tables.get(s));
        tables.map_or(&[], |t| t)
    }

    /// The table a name means, whatever its case. Scripts do not tell which
    /// schema their tables are in, and then any will do.
    pub fn table(&self, schema: Option<&str>, name: &str) -> Option<&Table> {
        let tables = match schema.filter(|_| !self.schemas.is_empty()) {
            Some(schema) => self.in_schema(schema),
            None => self.home_tables(),
        };
        let exact = tables.iter().find(|t| t.name == name);
        exact.or_else(|| tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{Cell, Field};

    fn rows(labels: &[&str], rows: &[&[&str]]) -> Rows {
        let field = |label: &&str| Field {
            label: (*label).to_owned(),
            ..Field::default()
        };
        let cell = |text: &&str| match *text {
            "-" => Cell::Nothing,
            text => Cell::Text(text.to_owned()),
        };
        Rows {
            fields: labels.iter().map(field).collect(),
            rows: rows.iter().map(|r| r.iter().map(cell).collect()).collect(),
            more: false,
        }
    }

    #[test]
    fn types_are_written_as_in_a_statement() {
        let full = |name, jdbc, size, digits| full_type(name, jdbc, size, digits);
        assert_eq!(full("VARCHAR", types::VARCHAR, 64, 0), "VARCHAR(64)");
        assert_eq!(full("varchar", types::VARCHAR, 2_147_483_647, 0), "varchar");
        assert_eq!(full("NUMBER", types::DECIMAL, 10, 2), "NUMBER(10,2)");
        assert_eq!(full("NUMBER", types::DECIMAL, 38, -127), "NUMBER");
        assert_eq!(full("int4", types::INTEGER, 10, 0), "int4");
        assert_eq!(full("TIMESTAMP(6)", types::TIMESTAMP, 11, 6), "TIMESTAMP(6)");
    }

    #[test]
    fn keys_of_several_columns_stay_together() {
        let labels = ["INDEX_NAME", "NON_UNIQUE", "ORDINAL_POSITION", "COLUMN_NAME"];
        let found = indexes(
            &rows(
                &labels,
                &[
                    &["-", "true", "0", "-"],
                    &["b", "true", "2", "y"],
                    &["b", "true", "1", "x"],
                    &["a", "false", "1", "id"],
                ],
            ),
            "INDEX_NAME",
            "ORDINAL_POSITION",
        );
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].columns.join(","), found[0].unique),
            ("x,y".to_owned(), false)
        );
        assert!(found[1].unique);

        let labels = [
            "FK_NAME",
            "FKCOLUMN_NAME",
            "PKTABLE_SCHEM",
            "PKTABLE_NAME",
            "PKCOLUMN_NAME",
            "KEY_SEQ",
        ];
        let links = foreign(
            &rows(
                &labels,
                &[
                    &["-", "a", "-", "t", "x", "1"],
                    &["-", "b", "-", "t", "y", "2"],
                    &["-", "c", "-", "t", "x", "1"],
                ],
            ),
            [
                "FK_NAME",
                "FKCOLUMN_NAME",
                "PKTABLE_SCHEM",
                "PKTABLE_NAME",
                "PKCOLUMN_NAME",
            ],
        );
        let columns: Vec<_> = links.iter().map(|f| f.columns.join(",")).collect();
        assert_eq!(columns, ["a,b", "c"], "SQLite has no names for them");
    }

    #[test]
    fn some_columns_have_few_values() {
        let column = |type_name: &str| Column {
            type_name: type_name.to_owned(),
            ..Column::default()
        };
        assert_eq!(column("enum('it''s','b')").choices(), ["it's", "b"]);
        assert!(column("varchar(20)").choices().is_empty());
    }

    #[test]
    fn a_unique_index_can_stand_in_for_the_primary_key() {
        let column = |name: &str, nullable| Column {
            name: name.to_owned(),
            nullable,
            ..Column::default()
        };
        let index = |name: &str, unique, columns: &[&str]| Index {
            name: name.to_owned(),
            unique,
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        };
        let columns = [column("a", false), column("b", false), column("c", true)];
        let mut keys = Keys {
            indexes: vec![
                index("1", false, &["a"]),
                index("2", true, &["c"]),
                index("3", true, &["a", "b"]),
            ],
            ..Keys::default()
        };
        assert_eq!(keys.identity(&columns), ["a", "b"]);
        keys.indexes.pop();
        assert!(keys.identity(&columns).is_empty());
        keys.primary = vec!["c".to_owned()];
        assert_eq!(keys.identity(&columns), ["c"]);
    }
}
