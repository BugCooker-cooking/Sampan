//! Statements in an editor: what they do, running them, and what can come next
//! while one types them.

use super::connection::{Connection, Errand, Trouble};
use super::tables::TableName;
use crate::error::{ErrorCode, HostError, Result};
use crate::files::byte_offset;
use crate::project::Project;
use crate::refactor::code::TextEdit;
use sampan_database::bridge::Query;
use sampan_database::complete::{Suggestion, SuggestionKind, complete};
use sampan_database::rows::{Answer, Outcome};
use sampan_database::sql::{self, Danger, Deed, Statement};
use sampan_database::structure::{Column, Table};
use sampan_database::words::fits_condition;
use sampan_database::{Kind, Why, fault, query};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use ts_rs::TS;

/// Longer values are cut. They can be looked at one by one.
pub(super) const LONGEST_TEXT: u32 = 20_000;
/// The same for what is no text. One sees that there is something.
pub(super) const FIRST_BYTES: u32 = 4096;
/// So many characters in all, and then no more rows.
pub(super) const MOST_TEXT: u32 = 16_000_000;

/// A statement as the editor has to know it before it runs it. Offsets are
/// counted in UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SqlStatement {
    pub from: u32,
    pub to: u32,
    pub deed: Deed,
    /// Why one should think twice.
    pub danger: Option<Danger>,
    /// The table it is dangerous for.
    pub target: String,
    /// The names of its open places, each one once.
    pub parameters: Vec<String>,
}

/// Counts in UTF-16 units, as editors do. It is fast for offsets in their order.
pub(super) struct Units<'t> {
    text: &'t str,
    byte: usize,
    units: usize,
}

impl<'t> Units<'t> {
    pub fn new(text: &'t str) -> Self {
        Units {
            text,
            byte: 0,
            units: 0,
        }
    }

    pub fn at(&mut self, byte: usize) -> u32 {
        if byte < self.byte {
            (self.byte, self.units) = (0, 0);
        }
        self.units += self.text[self.byte..byte].encode_utf16().count();
        self.byte = byte;
        self.units as u32
    }

    pub fn range(&mut self, range: &Range<usize>) -> (u32, u32) {
        (self.at(range.start), self.at(range.end))
    }
}

/// All statements of a text.
pub fn statements(text: &str, kind: Kind) -> Vec<SqlStatement> {
    let mut units = Units::new(text);
    sql::statements(text, kind)
        .into_iter()
        .map(|s| {
            let mut parameters: Vec<String> = Vec::new();
            for p in sql::parameters(text, &s, kind) {
                if !parameters.contains(&p.name) {
                    parameters.push(p.name);
                }
            }
            let (from, to) = units.range(&s.at);
            SqlStatement {
                from,
                to,
                deed: s.deed,
                danger: s.danger,
                target: s.target,
                parameters,
            }
        })
        .collect()
}

/// What puts the statements in a part of a text in order, and all of them if
/// nothing is selected.
pub fn format(text: &str, kind: Kind, from: usize, to: usize) -> Vec<TextEdit> {
    let part = if from == to {
        0..text.len()
    } else {
        byte_offset(text, from)..byte_offset(text, to)
    };
    let mut units = Units::new(text);
    sampan_database::format::format(text, kind, &part)
        .into_iter()
        .map(|edit| {
            let (from, to) = units.range(&edit.at);
            TextEdit {
                from: from as usize,
                to: to as usize,
                text: edit.text,
            }
        })
        .collect()
}

/// A statement that somebody wants to run.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SqlRequest {
    pub source: String,
    /// The path of the file it is in. Each one has its own connection, and with
    /// it its own transaction.
    pub console: String,
    pub schema: String,
    pub sql: String,
    /// What to put in its open places.
    pub values: HashMap<String, String>,
    /// No more rows than these.
    pub rows: u32,
    /// Only say how it would be done.
    pub explain: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SqlError {
    pub message: String,
    /// The number and the SQLSTATE that the database has for it.
    pub code: i32,
    pub state: String,
    pub is_cancelled: bool,
    /// The word that is wrong, counted from the start of the statement.
    pub at: Option<(u32, u32)>,
}

/// What has come of a statement.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SqlRun {
    pub outcome: Option<Outcome>,
    pub error: Option<SqlError>,
    /// What was sent, with values in the open places.
    pub sql: String,
    /// What names without a schema mean now.
    pub schema: String,
    pub is_manual: bool,
    /// There are changes that nobody has committed.
    pub has_changes: bool,
    /// The table whose rows these are, if they can be changed there.
    pub table: Option<TableName>,
}

/// Code in an editor, for a database.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SqlCursor {
    /// Empty if the file belongs to none.
    pub source: String,
    pub kind: Kind,
    pub schema: String,
    pub text: String,
    /// In UTF-16 units.
    pub offset: usize,
    /// The text is only what follows `WHERE` for this table.
    pub table: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SqlCompletions {
    /// What is replaced, in UTF-16 units.
    pub from: u32,
    pub to: u32,
    pub items: Vec<Suggestion>,
    /// There are more, so it has to be asked again with more letters.
    pub is_cut: bool,
}

/// The table or column a name stands for.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SqlMeaning {
    /// Where the name is, in UTF-16 units.
    pub from: u32,
    pub to: u32,
    pub schema: String,
    /// With its columns.
    pub table: Table,
    /// The column, if it is one.
    pub column: Option<Column>,
}

/// Whether a connection that only reads can run it.
fn only_reads(deed: Deed) -> bool {
    matches!(deed, Deed::Query | Deed::Session)
}

impl Project {
    /// Runs one statement. What the database has against it is an answer too.
    pub fn execute_sql(self: &Arc<Self>, request: &SqlRequest) -> Result<SqlRun> {
        let connection = self.databases.get(&request.source)?;
        let kind = connection.kind;
        let all = sql::statements(&request.sql, kind);
        let statement = all
            .first()
            .ok_or_else(|| HostError::invalid("there is no statement"))?;
        if connection.read_only && !only_reads(statement.deed) {
            return Err(HostError::new(ErrorCode::ReadOnly, "the connection only reads"));
        }
        let mut sent = sql::fill(&request.sql, statement, &request.values, kind)
            .map_err(|name| HostError::invalid(format!("{name} has no value")))?;
        if request.explain {
            let explain = kind
                .explain()
                .ok_or_else(|| HostError::invalid("there are no plans"))?;
            sent.insert_str(0, explain);
        }
        let is_query = statement.deed == Deed::Query;
        let query = Query {
            sql: sent.clone(),
            rows: request.rows,
            text: LONGEST_TEXT,
            bytes: FIRST_BYTES,
            total: MOST_TEXT,
            fetch: kind.first_rows(),
            is_query,
            ..Query::default()
        };
        let errand = Errand {
            session: &request.console,
            schema: &request.schema,
            is_repeatable: is_query,
        };
        let done = connection.run(self, &errand, |bridge, session| bridge.execute(session, &query));
        let mut run = SqlRun::default();
        match done {
            Ok(outcome) => {
                self.statement_done(&connection, request, statement, &sent);
                let rows = outcome
                    .answers
                    .iter()
                    .filter(|a| matches!(a, Answer::Rows(_)))
                    .count();
                if is_query && !request.explain && rows == 1 {
                    let structure = connection.structure_at(&request.schema);
                    run.table = query::only_table(&request.sql, statement, kind, &structure)
                        .map(|(schema, name)| TableName { schema, name });
                }
                run.outcome = Some(outcome);
            }
            Err(Trouble::Host(e)) => return Err(e),
            Err(Trouble::Database(failure)) => {
                // With other text in it, places are no longer where they were.
                let is_same = sent == request.sql[statement.at.clone()];
                let at = is_same
                    .then(|| fault::place(&sent, kind, &failure))
                    .flatten()
                    .map(|at| Units::new(&sent).range(&at));
                run.error = Some(SqlError {
                    message: failure.to_string(),
                    code: failure.code,
                    state: failure.state.clone(),
                    is_cancelled: failure.why == Why::Cancelled,
                    at,
                });
            }
        }
        let standing = connection.standing(&request.console);
        run.sql = sent;
        run.schema = standing.schema;
        run.is_manual = standing.is_manual;
        run.has_changes = standing.has_changes;
        Ok(run)
    }

    /// Takes note of what a statement has changed besides rows.
    fn statement_done(
        self: &Arc<Self>,
        connection: &Arc<Connection>,
        request: &SqlRequest,
        statement: &Statement,
        sent: &str,
    ) {
        if request.explain {
            return;
        }
        let text = &request.sql;
        let is = |word: &str| statement.tokens.first().is_some_and(|t| t.is(text, word));
        let ends = is("COMMIT") || is("ROLLBACK");
        let entered = sql::entered_schema(text, statement).map(|name| {
            let structure = connection.structure.read();
            structure.schema(&name).map_or(name.clone(), str::to_owned)
        });
        connection.note(&request.console, |session| {
            session.has_changes = !ends && (session.has_changes || !only_reads(statement.deed));
            // `USE` can be repeated in a new session, and so can nothing.
            session.is_special |= statement.deed == Deed::Session && entered.is_none() && !ends
                || text.to_uppercase().contains("TEMPORARY");
            session.schema = entered;
        });
        if statement.deed == Deed::Structure {
            // Statements can be about other schemas than the one they are in.
            let mut changed = vec![connection.standing(&request.console).schema];
            let structure = connection.structure.read().clone();
            for token in sql::tokens(sent, connection.kind) {
                if let Some(name) = structure.schema(&token.name(sent))
                    && structure.tables.contains_key(name)
                    && !changed.iter().any(|c| c == name)
                {
                    changed.push(name.to_owned());
                }
            }
            self.structure_changed(connection, changed);
        }
    }

    /// What can come next at the cursor.
    pub fn complete_sql(&self, at: &SqlCursor) -> SqlCompletions {
        // A condition is written as a part of the statement it belongs to.
        let start = match at.table.as_str() {
            "" => String::new(),
            table => format!("select * from {} where ", at.kind.path(&at.schema, table)),
        };
        let offset = start.len() + byte_offset(&at.text, at.offset);
        let text = start.clone() + &at.text;
        let mut found = match self.databases.get(&at.source) {
            Err(_) => {
                let known = self.tables_without_connection(&at.source, at.kind, &at.schema);
                complete(&text, offset, at.kind, &known)
            }
            Ok(connection) => {
                let home = if at.schema.is_empty() {
                    connection.about.home.clone()
                } else {
                    at.schema.clone()
                };
                connection.expect_columns(self, &home, home == connection.about.home);
                let found = complete(&text, offset, connection.kind, &connection.structure_at(&home));
                // Other schemas are only read once somebody names them.
                let unknown: Vec<&String> = found.missing.iter().take(3).collect();
                if unknown.is_empty() {
                    found
                } else {
                    for schema in unknown {
                        connection.expect_columns(self, schema, false);
                    }
                    complete(&text, offset, connection.kind, &connection.structure_at(&home))
                }
            }
        };
        if !at.table.is_empty() {
            found
                .items
                .retain(|i| i.kind != SuggestionKind::Word || fits_condition(&i.label));
        }
        let before = start.encode_utf16().count() as u32;
        let (from, to) = Units::new(&text).range(&found.at);
        SqlCompletions {
            from: from.saturating_sub(before),
            to: to.saturating_sub(before),
            items: found.items,
            is_cut: found.is_cut,
        }
    }

    /// The table or column that the name at the cursor stands for.
    pub fn sql_meaning(&self, at: &SqlCursor) -> Option<SqlMeaning> {
        let connection = self.databases.get(&at.source).ok();
        let offset = byte_offset(&at.text, at.offset);
        let (kind, structure) = match &connection {
            Some(connection) => (connection.kind, connection.structure_at(&at.schema)),
            None => {
                let known = self.tables_without_connection(&at.source, at.kind, &at.schema);
                (at.kind, known)
            }
        };
        let found = query::meaning(&at.text, offset, kind, &structure)?;
        let table = match &connection {
            Some(connection) => connection.table(self, &found.schema, &found.table).ok()?,
            None => structure.table(Some(&found.schema), &found.table)?.clone(),
        };
        let column = found.column.and_then(|name| table.column(&name).cloned());
        let (from, to) = Units::new(&at.text).range(&found.at);
        Some(SqlMeaning {
            from,
            to,
            schema: found.schema,
            table,
            column,
        })
    }

    pub fn change_transaction(&self, source: &str, console: &str, what: &str) -> Result<()> {
        let connection = self.databases.get(source)?;
        Ok(connection.transaction(self, console, what)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_are_counted_as_the_editor_counts() {
        let text = "select '😀订单' from a where id = :id and x = :id;\n\nupdate t set a = 1";
        let all = statements(text, Kind::Mysql);
        let units: Vec<u16> = text.encode_utf16().collect();
        let shown: Vec<String> = all
            .iter()
            .map(|s| String::from_utf16(&units[s.from as usize..s.to as usize]).unwrap())
            .collect();
        assert_eq!(
            shown,
            [
                "select '😀订单' from a where id = :id and x = :id",
                "update t set a = 1"
            ]
        );
        assert_eq!(all[0].parameters, ["id"]);
        assert_eq!(all[1].danger, Some(Danger::UpdatesAll));
        assert_eq!(all[1].target, "t");
    }
}
