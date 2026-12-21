//! Turns what somebody has changed in a table into statements.

use crate::bridge::{Change, How, Value};
use crate::kind::Kind;
use crate::rows::{Sense, types};
use crate::sql::{is_number, text_literal};
use crate::structure::{Column, Table};
use serde::Deserialize;
use ts_rs::TS;

/// A column and what is in it. Nothing is `null`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ColumnValue {
    pub column: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum RowEdit {
    Update {
        /// What tells the row from all others, as it was read.
        key: Vec<ColumnValue>,
        values: Vec<ColumnValue>,
    },
    /// Columns that are not mentioned get what the table gives them.
    Insert {
        values: Vec<ColumnValue>,
    },
    Delete {
        key: Vec<ColumnValue>,
    },
}

/// A change, and the statement as one would write it by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub change: Change,
    pub text: String,
}

/// The columns to find a row by when nothing in the table is unique: all whose
/// values are exact. If two rows are the same, the change is refused later.
pub fn all_exact(columns: &[Column]) -> Vec<String> {
    columns
        .iter()
        .filter(|c| {
            let is_exact = !matches!(c.jdbc_type, types::REAL | types::FLOAT | types::DOUBLE);
            let is_short = !matches!(
                c.jdbc_type,
                types::LONGVARCHAR | types::CLOB | types::NCLOB | types::BLOB | types::LONGVARBINARY
            );
            is_exact && is_short && !matches!(c.sense, Sense::Json | Sense::Binary) && !c.computed
        })
        .map(|c| c.name.clone())
        .collect()
}

/// How a typed value is handed to the driver so that it arrives as it is.
fn bind(kind: Kind, column: Option<&Column>, text: Option<&str>) -> Value {
    let jdbc_type = column.map_or(types::VARCHAR, |c| c.jdbc_type);
    let is_flag = matches!(jdbc_type, types::BIT | types::BOOLEAN);
    if kind.is_postgres() {
        // It knows what the column needs, and refuses to turn one type into another.
        return Value {
            how: How::Any,
            jdbc_type: 0,
            text: text.map(str::to_owned),
        };
    }
    let text = text.map(|t| match t.trim().to_lowercase().as_str() {
        // The flags of MySQL are numbers with a single digit.
        "true" if is_flag && kind.is_mysql() => "1".to_owned(),
        "false" if is_flag && kind.is_mysql() => "0".to_owned(),
        _ => t.to_owned(),
    });
    let how = text.as_deref().map_or(How::Text, |t| {
        let is_plain = is_number(t);
        let keeps_texts = kind.is_mysql() || kind == Kind::Sqlite || kind == Kind::SqlServer;
        match jdbc_type {
            types::TINYINT | types::SMALLINT | types::INTEGER | types::BIGINT | types::BIT
                if t.parse::<i64>().is_ok() =>
            {
                How::Integer
            }
            types::BIGINT | types::DECIMAL | types::NUMERIC if is_plain && kind != Kind::Sqlite => {
                How::Decimal
            }
            types::REAL | types::FLOAT | types::DOUBLE if t.parse::<f64>().is_ok() => How::Real,
            types::BIT | types::BOOLEAN if ["true", "false"].contains(&t.to_lowercase().as_str()) => {
                How::Flag
            }
            // The others only take times in the way that is set for the connection.
            types::DATE if !keeps_texts && is_date(t) && !kind.is_oracle() => How::Date,
            types::DATE | types::TIMESTAMP if !keeps_texts && is_time(t) => How::Timestamp,
            _ => How::Text,
        }
    });
    // A day alone is the moment it begins.
    let text = text.map(|t| {
        if how == How::Timestamp && is_date(&t) {
            format!("{t} 00:00:00")
        } else {
            t
        }
    });
    Value { how, jdbc_type, text }
}

fn has_shape(text: &str, shape: &str) -> bool {
    text.len() == shape.len()
        && text
            .bytes()
            .zip(shape.bytes())
            .all(|(t, s)| if s == b'0' { t.is_ascii_digit() } else { t == s })
}

fn is_date(text: &str) -> bool {
    has_shape(text, "0000-00-00")
}

/// `2024-02-29 08:00:00`, with or without parts of a second.
fn is_time(text: &str) -> bool {
    let (whole, parts) = text.split_once('.').unwrap_or((text, "0"));
    is_date(text)
        || has_shape(whole, "0000-00-00 00:00:00")
            && (1..=9).contains(&parts.len())
            && parts.bytes().all(|b| b.is_ascii_digit())
}

/// A value as it is written in a statement.
pub fn literal(kind: Kind, sense: Sense, text: Option<&str>) -> String {
    let Some(text) = text else {
        return "NULL".to_owned();
    };
    let is_flag = ["true", "false"].iter().any(|w| text.eq_ignore_ascii_case(w));
    match sense {
        Sense::Number if is_number(text) || text.parse::<f64>().is_ok_and(f64::is_finite) => text.to_owned(),
        Sense::Flag if is_flag && (kind.is_postgres() || kind.is_mysql() || kind == Kind::H2) => {
            text.to_uppercase()
        }
        Sense::Flag if is_number(text) && !kind.is_postgres() => text.to_owned(),
        Sense::Time if kind.is_oracle() && is_time(text) => {
            if is_date(text) {
                format!("DATE '{text}'")
            } else {
                format!("TIMESTAMP '{text}'")
            }
        }
        _ => text_literal(text, kind),
    }
}

/// The statements for changes in one table, in their order.
pub fn plan(kind: Kind, schema: &str, table: &Table, edits: &[RowEdit]) -> Vec<Planned> {
    let target = kind.path(schema, &table.name);
    edits
        .iter()
        .filter_map(|edit| match edit {
            RowEdit::Update { values, .. } if values.is_empty() => None,
            RowEdit::Update { key, values } => {
                let mut out = Statement::new(kind, table, format!("UPDATE {target} SET "));
                out.list(values, ", ", false);
                out.push(" WHERE ");
                out.list(key, " AND ", true);
                Some(out.planned())
            }
            RowEdit::Insert { values } => {
                let mut out = Statement::new(kind, table, format!("INSERT INTO {target} "));
                if values.is_empty() {
                    let nothing = if kind.is_mysql() {
                        "() VALUES ()"
                    } else {
                        "DEFAULT VALUES"
                    };
                    out.push(nothing);
                    return Some(out.planned());
                }
                let names: Vec<String> = values.iter().map(|v| kind.name_of(&v.column)).collect();
                out.push(&format!("({}) VALUES (", names.join(", ")));
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        out.push(", ");
                    }
                    out.value(value);
                }
                out.push(")");
                Some(out.planned())
            }
            RowEdit::Delete { key } => {
                let mut out = Statement::new(kind, table, format!("DELETE FROM {target} WHERE "));
                out.list(key, " AND ", true);
                Some(out.planned())
            }
        })
        .collect()
}

/// Asks for one value of one row, because it was too long to be shown.
pub fn look_up(kind: Kind, schema: &str, table: &Table, column: &str, key: &[ColumnValue]) -> Planned {
    let (path, column) = (kind.path(schema, &table.name), kind.name_of(column));
    let mut out = Statement::new(kind, table, format!("SELECT {column} FROM {path} WHERE "));
    out.list(key, " AND ", true);
    out.planned()
}

/// What follows `WHERE` to find the rows that have these values, or all others.
pub fn condition(kind: Kind, table: &Table, values: &[ColumnValue], is_not: bool) -> String {
    let test = |v: &ColumnValue| {
        let sense = table.column(&v.column).map(|c| c.sense).unwrap_or_default();
        let test = match (v.value.as_deref(), is_not) {
            (None, false) => "IS NULL".to_owned(),
            (None, true) => "IS NOT NULL".to_owned(),
            (text, false) => format!("= {}", literal(kind, sense, text)),
            (text, true) => format!("<> {}", literal(kind, sense, text)),
        };
        format!("{} {test}", kind.small_name_of(&v.column))
    };
    let tests: Vec<String> = values.iter().map(test).collect();
    tests.join(if is_not { " OR " } else { " AND " })
}

struct Statement<'t> {
    kind: Kind,
    table: &'t Table,
    /// With question marks for the driver, and with values for people.
    sql: String,
    text: String,
    values: Vec<Value>,
}

impl<'t> Statement<'t> {
    fn new(kind: Kind, table: &'t Table, start: String) -> Self {
        Statement {
            kind,
            table,
            sql: start.clone(),
            text: start,
            values: Vec::new(),
        }
    }

    fn push(&mut self, part: &str) {
        self.sql.push_str(part);
        self.text.push_str(part);
    }

    fn value(&mut self, value: &ColumnValue) {
        let column = self.table.column(&value.column);
        let text = value.value.as_deref();
        self.sql.push('?');
        let sense = column.map(|c| c.sense).unwrap_or_default();
        self.text.push_str(&literal(self.kind, sense, text));
        self.values.push(bind(self.kind, column, text));
    }

    /// `a = 1, b = 2`, or conditions that a row has to meet.
    fn list(&mut self, values: &[ColumnValue], between: &str, is_condition: bool) {
        // Without any condition, all rows would be hit.
        if is_condition && values.is_empty() {
            self.push("1 = 0");
        }
        for (i, value) in values.iter().enumerate() {
            if i > 0 {
                self.push(between);
            }
            self.push(&self.kind.name_of(&value.column));
            if is_condition && value.value.is_none() {
                self.push(" IS NULL");
            } else {
                self.push(" = ");
                self.value(value);
            }
        }
    }

    fn planned(self) -> Planned {
        Planned {
            change: Change {
                sql: self.sql,
                values: self.values,
            },
            text: self.text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> Table {
        let column = |name: &str, jdbc_type, type_name: &str| Column {
            name: name.to_owned(),
            jdbc_type,
            type_name: type_name.to_owned(),
            sense: Sense::of(jdbc_type, type_name),
            ..Column::default()
        };
        Table {
            name: "t_user".to_owned(),
            columns: vec![
                column("id", types::BIGINT, "bigint unsigned"),
                column("name", types::VARCHAR, "varchar(20)"),
                column("balance", types::DECIMAL, "decimal(10,2)"),
                column("ok", types::BIT, "bit(1)"),
                column("born", types::DATE, "date"),
                column("seen", types::TIMESTAMP, "datetime"),
                column("ratio", types::DOUBLE, "double"),
            ],
            ..Table::default()
        }
    }

    fn values(values: &[(&str, Option<&str>)]) -> Vec<ColumnValue> {
        values
            .iter()
            .map(|(column, value)| ColumnValue {
                column: (*column).to_owned(),
                value: value.map(str::to_owned),
            })
            .collect()
    }

    #[test]
    fn values_become_conditions() {
        let found = |v: &[(&str, Option<&str>)], is_not| condition(Kind::Mysql, &user(), &values(v), is_not);
        assert_eq!(
            found(&[("id", Some("7")), ("name", Some("O'Neil"))], false),
            "id = 7 AND name = 'O''Neil'"
        );
        assert_eq!(found(&[("born", None)], false), "born IS NULL");
        assert_eq!(found(&[("born", None)], true), "born IS NOT NULL");
        assert_eq!(found(&[("ratio", Some("1.5"))], true), "ratio <> 1.5");
    }

    #[test]
    fn changes_become_statements() {
        let edits = [
            RowEdit::Update {
                key: values(&[("id", Some("18446744073709551615")), ("name", None)]),
                values: values(&[
                    ("name", Some("O'Neil \\ 1")),
                    ("ok", Some("true")),
                    ("seen", None),
                ]),
            },
            RowEdit::Insert {
                values: values(&[("name", Some("007")), ("balance", Some("1.50"))]),
            },
            RowEdit::Delete {
                key: values(&[("id", Some("3"))]),
            },
            RowEdit::Insert { values: Vec::new() },
        ];
        let planned = plan(Kind::Mysql, "shop", &user(), &edits);
        let texts: Vec<&str> = planned.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "UPDATE shop.t_user SET name = 'O''Neil \\\\ 1', ok = TRUE, seen = NULL WHERE id = 18446744073709551615 AND name IS NULL",
                "INSERT INTO shop.t_user (name, balance) VALUES ('007', 1.50)",
                "DELETE FROM shop.t_user WHERE id = 3",
                "INSERT INTO shop.t_user () VALUES ()",
            ]
        );
        let update = &planned[0].change;
        assert_eq!(
            update.sql,
            "UPDATE shop.t_user SET name = ?, ok = ?, seen = ? WHERE id = ? AND name IS NULL"
        );
        let hows: Vec<How> = update.values.iter().map(|v| v.how).collect();
        assert_eq!(hows, [How::Text, How::Integer, How::Text, How::Decimal]);
        assert_eq!(update.values[1].text.as_deref(), Some("1"));
        let nobody = plan(Kind::Mysql, "", &user(), &[RowEdit::Delete { key: Vec::new() }]);
        assert_eq!(nobody[0].text, "DELETE FROM t_user WHERE 1 = 0");
    }

    #[test]
    fn each_database_gets_values_in_its_way() {
        let table = user();
        let how = |kind, name: &str, text: &str| {
            let value = bind(kind, table.column(name), Some(text));
            (value.how, value.text.unwrap())
        };
        assert_eq!(how(Kind::Postgres, "id", "1").0, How::Any);
        assert_eq!(how(Kind::Mysql, "seen", "2024-01-01 00:00:00").0, How::Text);
        assert_eq!(
            how(Kind::Dameng, "seen", "2024-01-01 00:00:00.5").0,
            How::Timestamp
        );
        assert_eq!(
            how(Kind::Oracle, "born", "2024-01-01"),
            (How::Timestamp, "2024-01-01 00:00:00".to_owned())
        );
        assert_eq!(how(Kind::H2, "born", "2024-01-01").0, How::Date);
        assert_eq!(
            how(Kind::H2, "born", "tomorrow").0,
            How::Text,
            "the database will say why"
        );
        assert_eq!(how(Kind::Sqlite, "balance", "1.5").0, How::Text);
        assert_eq!(how(Kind::SqlServer, "ok", "true").0, How::Flag);
        assert_eq!(
            all_exact(&table.columns),
            ["id", "name", "balance", "ok", "born", "seen"]
        );
        assert_eq!(
            literal(Kind::Oracle, Sense::Time, Some("2024-01-01 00:00:00")),
            "TIMESTAMP '2024-01-01 00:00:00'"
        );
        assert_eq!(literal(Kind::Mysql, Sense::Number, Some("1e20")), "1e20");
        assert_eq!(literal(Kind::Mysql, Sense::Number, Some("NaN")), "'NaN'");
    }
}
