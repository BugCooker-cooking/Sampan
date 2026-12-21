//! Where in a statement the mistake is.
//!
//! Databases say it in many ways: some count characters, some name a line, and
//! most of them repeat a piece of the statement. If none of that can be found
//! again, nothing is marked.

use crate::bridge::Failure;
use crate::kind::Kind;
use crate::sql::{self, Sort, Token};
use std::ops::Range;

/// The word that is wrong, as bytes of the statement.
pub fn place(sql: &str, kind: Kind, failure: &Failure) -> Option<Range<usize>> {
    let message = failure.message.as_str();
    let tokens: Vec<Token> = sql::tokens(sql, kind)
        .into_iter()
        .filter(|t| t.sort != Sort::Comment)
        .collect();
    let at_char = |count: usize| {
        let byte = sql.char_indices().nth(count).map_or(sql.len(), |(i, _)| i);
        word_at(&tokens, byte, sql)
    };
    if failure.position > 0 {
        return at_char(failure.position - 1);
    }
    if let Some(count) = number_after(message, "failed at position ") {
        return at_char(count.checked_sub(1)?);
    }
    marked(message, sql, &tokens)
        .or_else(|| after_near(message, sql, &tokens))
        .or_else(|| at_line_and_column(message, sql, &tokens))
        .or_else(|| named(message, sql, &tokens))
}

/// The word that goes over a place, or the one that comes next.
fn word_at(tokens: &[Token], byte: usize, sql: &str) -> Option<Range<usize>> {
    let token = tokens
        .iter()
        .find(|t| byte < t.at.end)
        .or_else(|| tokens.last())?;
    let is_end = byte >= sql.trim_end().len();
    (!is_end || token.at.end >= byte || byte >= sql.len()).then(|| token.at.clone())
}

fn number_after(message: &str, words: &str) -> Option<usize> {
    let rest = &message[message.find(words)? + words.len()..];
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// H2 repeats the statement with `[*]` at the place.
fn marked(message: &str, sql: &str, tokens: &[Token]) -> Option<Range<usize>> {
    let before = &message[..message.find("[*]")?];
    let squeeze = |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
    let before = squeeze(before).to_lowercase();
    // How much of the statement stands in front of the mark.
    let mut seen = String::new();
    let start = squeeze(sql).to_lowercase();
    let length = (1..=start.len())
        .rev()
        .filter(|n| start.is_char_boundary(*n))
        .find(|n| before.ends_with(&start[..*n]))
        .unwrap_or(0);
    for token in tokens {
        if seen.len() >= length {
            return Some(token.at.clone());
        }
        seen.push_str(&squeeze(token.of(sql)).to_lowercase());
    }
    None
}

/// MySQL repeats what it did not understand, up to 80 characters of it:
/// `near 'FORM t_user' at line 2`.
fn after_near(message: &str, sql: &str, tokens: &[Token]) -> Option<Range<usize>> {
    let start = message.find("to use near '")? + "to use near '".len();
    let end = message.rfind("' at line ")?;
    let near = message.get(start..end)?;
    if near.is_empty() {
        return tokens.last().map(|t| t.at.clone());
    }
    let line = number_after(&message[end..], "at line ")?;
    let is_there = |t: &&Token| sql[t.at.start..].starts_with(near);
    let line_of = |t: &Token| sql[..t.at.start].matches('\n').count() + 1;
    let all: Vec<&Token> = tokens.iter().filter(is_there).collect();
    let best = all.iter().find(|t| line_of(t) == line).or(all.first())?;
    Some(best.at.clone())
}

/// 达梦 and its relatives: `第 2 行, 第 8 列[FORM]附近出现错误`.
fn at_line_and_column(message: &str, sql: &str, tokens: &[Token]) -> Option<Range<usize>> {
    let squeezed: String = message.chars().filter(|c| !c.is_whitespace()).collect();
    let line = number_after(&squeezed, "第")?;
    let rest = &squeezed[squeezed.find('行')?..];
    let column = number_after(rest, "第")?;
    let start: usize = sql
        .split_inclusive('\n')
        .take(line.checked_sub(1)?)
        .map(str::len)
        .sum();
    let line = sql.get(start..)?;
    let offset = line
        .char_indices()
        .nth(column.saturating_sub(1))
        .map_or(line.len(), |(i, _)| i);
    // The column is where the word ends or where it starts, depending on the version.
    let name = quoted(rest).into_iter().next().unwrap_or_default();
    let close = tokens
        .iter()
        .filter(|t| t.of(sql).eq_ignore_ascii_case(&name))
        .min_by_key(|t| t.at.start.abs_diff(start + offset));
    close
        .map(|t| t.at.clone())
        .or_else(|| word_at(tokens, start + offset, sql))
}

/// Everything in a message that is in quotes of some kind.
fn quoted(message: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(open) = rest.find(['\'', '"', '`', '[', '“']) {
        let sign = rest[open..].chars().next().unwrap_or(' ');
        let close = match sign {
            '[' => ']',
            '“' => '”',
            other => other,
        };
        let inside = &rest[open + sign.len_utf8()..];
        let Some(end) = inside.find(close) else {
            rest = inside;
            continue;
        };
        let text = &inside[..end];
        // `"SHOP"."T_USER"` is one name.
        match out.last_mut() {
            Some(last) if open == 1 && rest.starts_with('.') => {
                let last: &mut String = last;
                last.push('.');
                last.push_str(text);
            }
            _ => out.push(text.to_owned()),
        }
        rest = &inside[end + close.len_utf8()..];
    }
    out
}

/// The first name or value that a message mentions and the statement has.
fn named(message: &str, sql: &str, tokens: &[Token]) -> Option<Range<usize>> {
    // `no such column: name` has no quotes.
    let last = message.trim_end().trim_end_matches(')').rsplit(": ").next();
    let plain = last.filter(|w| message.contains("no such ") && !w.contains(' '));
    let candidates = quoted(message).into_iter().chain(plain.map(str::to_owned));
    for name in candidates {
        // `"SHOP"."T_USER"` and `shop.t_user` both end with the name that counts.
        let short = name.rsplit('.').next().unwrap_or(&name);
        for wanted in [name.as_str(), short] {
            let wanted = wanted.trim_matches(['"', '`', '\'', '[', ']']);
            let is_it = |t: &&Token| match t.sort {
                Sort::Word | Sort::Name => t.name(sql).eq_ignore_ascii_case(wanted),
                Sort::Text => t.name_of_text(sql) == wanted,
                _ => t.of(sql) == wanted,
            };
            if !wanted.is_empty()
                && let Some(token) = tokens.iter().find(is_it)
            {
                return Some(token.at.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::Why;

    fn marks(kind: Kind, sql: &str, message: &str) -> String {
        let failure = Failure::new(Why::Failed, message);
        place(sql, kind, &failure).map_or_else(|| "-".to_owned(), |at| sql[at].to_owned())
    }

    #[test]
    fn mysql_repeats_the_rest_of_the_statement() {
        let near = |text: &str, line: u32| {
            format!(
                "You have an error in your SQL syntax; check the manual that corresponds to your MySQL server version for the right syntax to use near '{text}' at line {line}"
            )
        };
        let sql = "select * from a;\nselect *\nform t_user";
        assert_eq!(marks(Kind::Mysql, sql, &near("t_user", 3)), "t_user");
        assert_eq!(
            marks(Kind::Mysql, "select 1,\n\nfrom a", &near("from a", 3)),
            "from"
        );
        assert_eq!(marks(Kind::Mysql, "select * from", &near("", 1)), "from");
        let unknown = "Unknown column 't.nmae' in 'field list'";
        assert_eq!(
            marks(Kind::Mysql, "select t.id, t.nmae from a t", unknown),
            "nmae"
        );
        let missing = "Table 'shop.t_usr' doesn't exist";
        assert_eq!(marks(Kind::Mysql, "select * from t_usr", missing), "t_usr");
        let long = "Data too long for column 'name' at row 1";
        assert_eq!(
            marks(Kind::Mysql, "insert into a(name) values ('x')", long),
            "name"
        );
        assert_eq!(marks(Kind::Mysql, "select 1", "Lost connection"), "-");
    }

    #[test]
    fn postgres_counts_characters() {
        let failure = Failure {
            position: 13,
            ..Failure::new(Why::Failed, "ERROR: column \"foo\" does not exist")
        };
        let sql = "select '订单', foo from a";
        assert_eq!(
            place(sql, Kind::Postgres, &failure).map(|at| &sql[at]),
            Some("foo")
        );
    }

    #[test]
    fn others_have_their_own_ways() {
        let sqlite = "[SQLITE_ERROR] SQL error or missing database (near \"FORM\": syntax error)";
        assert_eq!(marks(Kind::Sqlite, "select * form t", sqlite), "form");
        let column = "[SQLITE_ERROR] SQL error or missing database (no such column: t.nmae)";
        assert_eq!(marks(Kind::Sqlite, "select t.nmae from t", column), "nmae");
        let h2 = "Syntax error in SQL statement \"SELECT * [*]FORM T\"; SQL statement:\nselect * form t [42000-214]";
        assert_eq!(marks(Kind::H2, "select * form t", h2), "form");
        let dm = "第 2 行, 第 9 列[form]附近出现错误:\n语法分析出错";
        assert_eq!(marks(Kind::Dameng, "select a,\n   b form t", dm), "form");
        let table = "第1 行附近出现错误:\n无效的表或视图名[T_X]";
        assert_eq!(marks(Kind::Dameng, "select * from t_x", table), "t_x");
        let oracle = "ORA-00904: \"U\".\"NMAE\": 标识符无效";
        assert_eq!(marks(Kind::Oracle, "select u.nmae from users u", oracle), "nmae");
        let server = "Invalid object name 'dbo.orders'.";
        assert_eq!(
            marks(Kind::SqlServer, "select * from dbo.orders", server),
            "orders"
        );
        let click = "Code: 62. DB::Exception: Syntax error: failed at position 10 ('form') (line 1, col 10)";
        assert_eq!(marks(Kind::ClickHouse, "select * form t", click), "form");
    }
}
