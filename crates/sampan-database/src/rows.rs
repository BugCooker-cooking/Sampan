//! Rows as a database returns them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The numbers JDBC has for types, `java.sql.Types`.
pub mod types {
    pub const BIT: i32 = -7;
    pub const TINYINT: i32 = -6;
    pub const BIGINT: i32 = -5;
    pub const LONGVARBINARY: i32 = -4;
    pub const VARBINARY: i32 = -3;
    pub const BINARY: i32 = -2;
    pub const LONGVARCHAR: i32 = -1;
    pub const NUMERIC: i32 = 2;
    pub const DECIMAL: i32 = 3;
    pub const INTEGER: i32 = 4;
    pub const SMALLINT: i32 = 5;
    pub const FLOAT: i32 = 6;
    pub const REAL: i32 = 7;
    pub const DOUBLE: i32 = 8;
    pub const VARCHAR: i32 = 12;
    pub const BOOLEAN: i32 = 16;
    pub const DATE: i32 = 91;
    pub const TIME: i32 = 92;
    pub const TIMESTAMP: i32 = 93;
    pub const BLOB: i32 = 2004;
    pub const CLOB: i32 = 2005;
    pub const NCLOB: i32 = 2011;
    pub const TIME_WITH_ZONE: i32 = 2013;
    pub const TIMESTAMP_WITH_ZONE: i32 = 2014;
}

/// What the values of a column are, as far as it matters for showing them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Sense {
    #[default]
    Text,
    Number,
    Time,
    Flag,
    Json,
    Binary,
}

impl Sense {
    pub fn of(jdbc_type: i32, name: &str) -> Self {
        use types::*;
        let name = name.to_lowercase();
        match jdbc_type {
            _ if name.starts_with("json") => Sense::Json,
            TINYINT | SMALLINT | INTEGER | BIGINT | FLOAT | REAL | DOUBLE | NUMERIC | DECIMAL => {
                Sense::Number
            }
            // Oracle has numbers of its own for times with a zone.
            DATE | TIME | TIMESTAMP | TIME_WITH_ZONE | TIMESTAMP_WITH_ZONE | -101 | -102 => Sense::Time,
            BIT | BOOLEAN => Sense::Flag,
            BINARY | VARBINARY | LONGVARBINARY | BLOB => Sense::Binary,
            _ => Sense::Text,
        }
    }
}

/// A column of a result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "RowField")]
pub struct Field {
    /// What it is called in the result.
    pub label: String,
    /// The column it comes from, and its table, if the driver knows.
    pub name: String,
    pub table: String,
    pub schema: String,
    #[serde(skip)]
    pub jdbc_type: i32,
    pub type_name: String,
    #[serde(skip)]
    pub precision: i32,
    #[serde(skip)]
    pub scale: i32,
    pub sense: Sense,
}

/// One value. Texts are just that, and nothing is `null`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum Cell {
    #[default]
    Nothing,
    Text(String),
    /// The start of a text that is too long to show.
    Cut {
        text: String,
        #[ts(type = "number | null")]
        length: Option<u64>,
    },
    Binary {
        /// How it starts.
        hex: String,
        #[ts(type = "number")]
        size: u64,
    },
    /// The driver cannot read it, and this is why.
    Bad {
        error: String,
    },
}

impl Cell {
    /// The text, as far as it is known.
    pub fn text(&self) -> Option<&str> {
        match self {
            Cell::Text(text) | Cell::Cut { text, .. } => Some(text),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "RowSet")]
pub struct Rows {
    pub fields: Vec<Field>,
    pub rows: Vec<Vec<Cell>>,
    /// There are more than these.
    pub more: bool,
}

impl Rows {
    /// Reads the rows by the names of their columns.
    pub fn by_name(&self) -> impl Iterator<Item = Named<'_>> {
        self.rows.iter().map(|row| Named {
            fields: &self.fields,
            row,
        })
    }
}

/// A row whose values are looked up by name. JDBC writes the names of its own
/// results in capitals, but not every driver does.
#[derive(Clone, Copy)]
pub struct Named<'r> {
    fields: &'r [Field],
    row: &'r [Cell],
}

impl<'r> Named<'r> {
    pub fn get(&self, name: &str) -> Option<&'r str> {
        let at = self
            .fields
            .iter()
            .position(|f| f.label.eq_ignore_ascii_case(name))?;
        self.row.get(at)?.text()
    }

    pub fn text(&self, name: &str) -> String {
        self.get(name).unwrap_or_default().to_owned()
    }

    pub fn number(&self, name: &str) -> Option<i64> {
        self.get(name)?.trim().parse().ok()
    }
}

/// What a statement has led to. Procedures can return several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, rename = "SqlAnswer")]
pub enum Answer {
    Rows(Rows),
    /// So many rows were changed.
    Count {
        #[ts(type = "number")]
        count: u64,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "SqlOutcome")]
pub struct Outcome {
    pub answers: Vec<Answer>,
    /// What the database has to say besides.
    pub notes: Vec<String>,
    /// How long the database has worked on it, in microseconds.
    #[ts(type = "number")]
    pub micros: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_survive_the_way_to_the_screen_and_back() {
        let cells = vec![
            Cell::Nothing,
            Cell::Text("a".to_owned()),
            Cell::Cut {
                text: "long".to_owned(),
                length: Some(9000),
            },
            Cell::Binary {
                hex: "0A".to_owned(),
                size: 1,
            },
            Cell::Bad {
                error: "no".to_owned(),
            },
        ];
        let json = serde_json::to_string(&cells).unwrap();
        assert!(
            json.starts_with(r#"[null,"a",{"text":"long","length":9000}"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Vec<Cell>>(&json).unwrap(), cells);
    }
}
