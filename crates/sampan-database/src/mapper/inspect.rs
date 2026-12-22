//! Conservative, offline checks against an already available table catalogue.
//! No probes or metadata queries. Skip scopes or dialect constructs where the
//! apparent name might come from a CTE, derived table, procedure or alias.
use crate::query::Reader;
use crate::sql::{self, Sort};
use crate::{Kind, Structure, words};
use std::ops::Range;

pub struct Missing {
    pub at: Range<usize>,
    pub name: String,
    /// The table of a missing column, or None for a table.
    pub owner: Option<String>,
}

pub fn missing(text: &str, kind: Kind, structure: &Structure) -> Vec<Missing> {
    if structure.home_tables().is_empty() || text.contains("${") || text.len() > 128 * 1024 {
        return vec![];
    }
    let statements = sql::statements(text, kind);
    let [statement] = statements.as_slice() else {
        return vec![];
    };
    let tokens = &statement.tokens;
    if tokens.len() > 2048
        || tokens.iter().any(|t| t.is_open)
        || tokens.iter().skip(1).any(|t| t.is(text, "SELECT"))
    {
        return vec![];
    }
    let r = Reader::new(text, tokens, kind, structure);
    if !r.is(0, "SELECT INSERT UPDATE DELETE") {
        return vec![];
    }
    let mut result = Vec::new();
    let mut tables = Vec::new();
    let mut insert_columns = 0..0;
    for i in 0..tokens.len() {
        if r.depths[i] != 0 || !(r.is(i, "FROM JOIN INTO") || i == 0 && r.is(i, "UPDATE")) {
            continue;
        }
        let (path, end) = r.path(i + 1);
        if !(1..=2).contains(&path.len()) || (r.sign(end, "(") && !r.is(i, "INTO")) {
            // A function as a source or a dynamic table invalidates bare columns.
            return vec![];
        }
        if r.is(i, "INTO") && r.sign(end, "(") {
            insert_columns = end + 1..r.close(end);
        }
        let name = &path[path.len() - 1];
        let schema = (path.len() == 2).then(|| path[0].as_str());
        let known = structure.table(schema, name);
        let has_catalog = schema.is_none_or(|s| !structure.in_schema(s).is_empty());
        let catalog = r.is(end - 1, "DUAL SYSIBM SYSDUMMY1 SQLITE_MASTER SQLITE_SCHEMA")
            || name.to_ascii_lowercase().starts_with("pg_");
        if known.is_none() && has_catalog && !catalog {
            result.push(Missing {
                at: tokens[end - 1].at.clone(),
                name: name.clone(),
                owner: None,
            });
        }
        tables.push((i + 1..end, known));
    }
    if tables.is_empty() || tables.len() > 32 {
        return result;
    }
    let sources = r.sources(&(0..tokens.len()), 0);
    if sources.len() != tables.len() {
        return result;
    }
    let mut projection = false;
    for i in 1..tokens.len() {
        if r.depths[i] == 0 {
            if r.is(i - 1, "SELECT") {
                projection = true;
            }
            if r.is(i, "FROM") {
                projection = false;
            }
        }
        let token = &tokens[i];
        if !r.is_name(i)
            || r.sign(i + 1, ".")
            || r.sign(i + 1, "(")
            || tables.iter().any(|(range, _)| range.contains(&i))
        {
            continue;
        }
        let name = token.name(text);
        let system = "NULL TRUE FALSE ROWNUM ROWID _ROWID_ OID SYSDATE NOW CURRENT_DATE CURRENT_TIMESTAMP CURRENT_TIME CURRENT_USER SESSION_USER SYSTEM_USER USER LOCALTIME LOCALTIMESTAMP";
        if token.sort == Sort::Word && (r.is(i, system) || words::is_reserved(kind, &name)) {
            continue;
        }
        let owner = if i >= 2 && r.sign(i - 1, ".") {
            let alias = tokens[i - 2].name(text);
            let mut matching = sources
                .iter()
                .enumerate()
                .filter(|(_, s)| s.name.eq_ignore_ascii_case(&alias));
            let Some((index, _)) = matching.next() else {
                continue;
            };
            if matching.next().is_some() {
                continue;
            }
            tables[index].1
        } else {
            let [(_, owner)] = tables.as_slice() else {
                continue;
            };
            // Bare names only at unmistakable column positions. In particular
            // do not report SELECT aliases in ORDER BY or GROUP BY.
            let item = projection
                && (r.is(i - 1, "SELECT DISTINCT") || r.sign(i - 1, ","))
                && (r.is(i + 1, "AS FROM") || r.sign(i + 1, ","));
            let left = r.depths[i] == 0
                && (r.is(i - 1, "SET WHERE AND OR ON") || r.sign(i - 1, ",") && r.is(0, "UPDATE"))
                && (r.sign(i + 1, "=")
                    || r.is(i + 1, "IS IN LIKE BETWEEN")
                    || r.sign(i + 1, ">")
                    || r.sign(i + 1, "<"));
            if !item && !left && !insert_columns.contains(&i) {
                continue;
            }
            *owner
        };
        let Some(table) = owner else {
            continue;
        };
        if !table.columns.is_empty() && table.column(&name).is_none() {
            result.push(Missing {
                at: token.at.clone(),
                name,
                owner: Some(table.name.clone()),
            });
        }
    }
    result.sort_by_key(|m| m.at.start);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::tests::shop;

    #[test]
    fn resolves_aliases_columns_and_qualified_table_names() {
        let check = |text: &str| {
            missing(text, Kind::Mysql, &shop())
                .into_iter()
                .map(|m| (m.owner.unwrap_or_default(), text[m.at].to_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            check("SELECT u.id, u.bad FROM t_user AS u JOIN t_order o ON u.id = o.mine WHERE o.id = #{id}"),
            [("t_user".into(), "bad".into()), ("t_order".into(), "mine".into())]
        );
        assert_eq!(
            check("SELECT this_is_wrong FROM archive.missing"),
            [("".into(), "missing".into())]
        );
        assert_eq!(
            check("SELECT id, unknown_col FROM t_user WHERE bad = #{value}").len(),
            2
        );
        assert_eq!(
            check("UPDATE t_user SET user_name = #{user}, missing = #{id} WHERE id = #{id}"),
            [("t_user".into(), "missing".into())]
        );
        assert_eq!(
            check("INSERT INTO t_user (id, my_name) VALUES (#{id},#{name})"),
            [("t_user".into(), "my_name".into())]
        );
    }

    #[test]
    fn skips_ambiguous_or_partial_catalogues() {
        for text in [
            "SELECT id, name FROM missing_schema.t_user",
            "SELECT id, user_name AS n FROM t_user WHERE id = #{id} ORDER BY n",
            "SELECT id FROM (SELECT id FROM t_user) u",
            "SELECT count(*), null, current_timestamp FROM t_user",
            "SELECT mixed FROM t_user a JOIN t_order b ON a.id=b.id",
            "SELECT name FROM ${table}",
            "SELECT a.name FROM table_function(1) a",
            "WITH o AS (SELECT id FROM t_user) SELECT id FROM o",
            "SELECT u.not_real FROM t_user u WHERE u.id IN (SELECT id FROM another)",
            "SELECT 1 FROM dual",
        ] {
            assert!(missing(text, Kind::Mysql, &shop()).is_empty(), "{text}");
        }
        assert!(missing("SELECT * FROM unknown", Kind::Mysql, &Structure::default()).is_empty());
    }
}
