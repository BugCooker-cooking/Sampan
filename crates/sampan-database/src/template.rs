//! Statements about a table to begin with, with `:name` where a value goes.

use crate::kind::Kind;
use crate::sql::{Sort, tokens};
use crate::structure::Table;
use serde::Deserialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Template {
    /// All columns of all rows.
    All,
    Select,
    Insert,
    Update,
    Delete,
}

/// A value that is asked for before the statement runs.
fn place(kind: Kind, column: &str) -> String {
    let named = format!(":{column}");
    let is_name = match tokens(&named, kind).as_slice() {
        [one] => one.sort == Sort::Parameter,
        _ => false,
    };
    if is_name { named } else { "?".to_owned() }
}

/// `path` is what the statement calls the table, and `key` are the columns that
/// tell one row from all others.
pub fn template(kind: Kind, path: &str, table: &Table, key: &[String], what: Template) -> String {
    let equals = |column: &String| format!("{} = {}", kind.small_name_of(column), place(kind, column));
    let condition = |is_needed: bool| {
        let all: Vec<String> = key.iter().map(equals).collect();
        match all.is_empty() {
            // Like this it does not run, instead of changing every row.
            true if is_needed => "\nWHERE ".to_owned(),
            true => String::new(),
            false => format!("\nWHERE {}", all.join("\n  AND ")),
        }
    };
    let names = |columns: &[&String], between: &str| {
        let names: Vec<String> = columns.iter().map(|c| kind.small_name_of(c)).collect();
        names.join(between)
    };
    let written: Vec<&String> = table
        .columns
        .iter()
        .filter(|c| !c.counts && !c.computed)
        .map(|c| &c.name)
        .collect();
    match what {
        Template::All => format!("SELECT *\nFROM {path}"),
        Template::Select => {
            let all: Vec<&String> = table.columns.iter().map(|c| &c.name).collect();
            let columns = if all.is_empty() {
                "*".to_owned()
            } else {
                names(&all, ",\n       ")
            };
            format!("SELECT {columns}\nFROM {path}{}", condition(false))
        }
        Template::Insert => {
            let values: Vec<String> = written.iter().map(|c| place(kind, c)).collect();
            format!(
                "INSERT INTO {path} ({})\nVALUES ({})",
                names(&written, ", "),
                values.join(", ")
            )
        }
        Template::Update => {
            let changed = written.into_iter().filter(|c| !key.contains(c));
            let set: Vec<String> = changed.map(equals).collect();
            format!("UPDATE {path}\nSET {}{}", set.join(",\n    "), condition(true))
        }
        Template::Delete => format!("DELETE FROM {path}{}", condition(true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sql;
    use crate::structure::Column;

    fn table() -> Table {
        let column = |name: &str| Column {
            name: name.to_owned(),
            ..Column::default()
        };
        Table {
            name: "t_user".to_owned(),
            columns: vec![
                Column {
                    counts: true,
                    ..column("ID")
                },
                column("USER_NAME"),
                column("DESC"),
                Column {
                    computed: true,
                    ..column("FULL_NAME")
                },
            ],
            ..Table::default()
        }
    }

    #[test]
    fn statements_begin_with_what_the_table_has() {
        let of = |what| template(Kind::Dameng, "shop.t_user", &table(), &["ID".to_owned()], what);
        assert_eq!(of(Template::All), "SELECT *\nFROM shop.t_user");
        assert_eq!(
            of(Template::Select),
            "SELECT id,\n       user_name,\n       \"DESC\",\n       full_name\nFROM shop.t_user\nWHERE id = :ID"
        );
        assert_eq!(
            of(Template::Insert),
            "INSERT INTO shop.t_user (user_name, \"DESC\")\nVALUES (:USER_NAME, :DESC)"
        );
        assert_eq!(
            of(Template::Update),
            "UPDATE shop.t_user\nSET user_name = :USER_NAME,\n    \"DESC\" = :DESC\nWHERE id = :ID"
        );
        assert_eq!(of(Template::Delete), "DELETE FROM shop.t_user\nWHERE id = :ID");
    }

    #[test]
    fn every_place_is_asked_for() {
        let text = template(
            Kind::Mysql,
            "t_user",
            &table(),
            &["ID".to_owned()],
            Template::Update,
        );
        let all = sql::statements(&text, Kind::Mysql);
        let names: Vec<String> = sql::parameters(&text, &all[0], Kind::Mysql)
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["USER_NAME", "DESC", "ID"]);
        assert_eq!(all[0].danger, None);
        // A name that cannot stand behind a colon is still asked for.
        let odd = template(
            Kind::Mysql,
            "t",
            &table(),
            &["用户 名".to_owned()],
            Template::Delete,
        );
        assert_eq!(odd, "DELETE FROM t\nWHERE `用户 名` = ?");
        let unsure = template(Kind::Mysql, "t", &table(), &[], Template::Delete);
        assert_eq!(unsure, "DELETE FROM t\nWHERE ");
    }
}
