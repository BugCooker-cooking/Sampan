//! Reads SQL just well enough to take statements apart, to know what they do,
//! and to see what someone is in the middle of writing. A console is full of
//! half written statements, so nothing here fails.

use crate::kind::Kind;
use serde::Serialize;
use std::collections::HashMap;
use std::ops::Range;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// A name without quotes, or a word of the language.
    Word,
    /// A name in quotes.
    Name,
    /// A text.
    Text,
    Number,
    Sign,
    Comment,
    /// `?`, `:name`, and `#{name}` or `${name}` as MyBatis writes them.
    Parameter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub sort: Sort,
    pub at: Range<usize>,
    /// The quote or comment at the end of the text goes on.
    pub is_open: bool,
}

impl Token {
    pub fn of<'t>(&self, text: &'t str) -> &'t str {
        &text[self.at.clone()]
    }

    pub fn is(&self, text: &str, word: &str) -> bool {
        self.sort == Sort::Word && self.of(text).eq_ignore_ascii_case(word)
    }

    pub fn is_sign(&self, text: &str, sign: &str) -> bool {
        self.sort == Sort::Sign && self.of(text) == sign
    }

    /// What a name is without its quotes.
    pub fn name(&self, text: &str) -> String {
        let text = self.of(text);
        if self.sort != Sort::Name {
            return text.to_owned();
        }
        let Some(quote) = text.chars().next() else {
            return String::new();
        };
        let close = if quote == '[' { ']' } else { quote };
        let inner = &text[1..];
        let inner = if self.is_open {
            inner
        } else {
            &inner[..inner.len() - 1]
        };
        inner.replace(&format!("{close}{close}"), &close.to_string())
    }
}

impl Token {
    /// What a text says without its quotes.
    pub fn name_of_text(&self, text: &str) -> String {
        let text = self.of(text);
        let inner = text.strip_prefix('\'').unwrap_or(text);
        let inner = inner.strip_suffix('\'').unwrap_or(inner);
        inner.replace("''", "'")
    }
}

const SIGNS: [&str; 12] = [
    "->>", "||", "&&", "->", "::", ":=", "<=", ">=", "<>", "!=", "=>", "<<",
];

struct Reader<'t> {
    text: &'t str,
    bytes: &'t [u8],
    kind: Kind,
}

impl Reader<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }

    fn starts(&self, at: usize, what: &str) -> bool {
        self.bytes[at..].starts_with(what.as_bytes())
    }

    /// Where `what` ends, searched from here.
    fn after(&self, from: usize, what: &str) -> Option<usize> {
        let found = self.text.get(from..)?.find(what)?;
        Some(from + found + what.len())
    }

    /// The end of something in quotes, in which the quote is written twice.
    fn quoted(&self, start: usize, close: u8, escapes: bool) -> (usize, bool) {
        let mut i = start + 1;
        while i < self.bytes.len() {
            match self.bytes[i] {
                b'\\' if escapes => i += 1,
                c if c == close && self.byte(i + 1) == close => i += 1,
                c if c == close => return (i + 1, false),
                _ => {}
            }
            i += 1;
        }
        (self.bytes.len(), true)
    }

    fn comment(&self, start: usize) -> (usize, bool) {
        let nests = self.kind.is_postgres() || self.kind == Kind::SqlServer;
        let mut depth = 1;
        let mut i = start + 2;
        while i < self.bytes.len() {
            if self.starts(i, "*/") {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return (i, false);
                }
            } else if nests && self.starts(i, "/*") {
                depth += 1;
                i += 2;
            } else {
                i += 1;
            }
        }
        (self.bytes.len(), true)
    }

    fn line_end(&self, from: usize) -> usize {
        self.bytes[from..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(self.bytes.len(), |i| from + i)
    }

    /// `$$ … $$` and `$tag$ … $tag$`.
    fn dollars(&self, start: usize) -> Option<(usize, bool)> {
        let tag = self.bytes[start + 1..]
            .iter()
            .position(|b| !is_word(*b) || *b == b'$')?;
        if self.byte(start + 1 + tag) != b'$' || self.byte(start + 1).is_ascii_digit() {
            return None;
        }
        let open = &self.text[start..start + tag + 2];
        Some(match self.after(start + open.len(), open) {
            Some(end) => (end, false),
            None => (self.bytes.len(), true),
        })
    }

    /// `q'[ … ]'`, in which quotes mean nothing.
    fn alternative(&self, start: usize) -> (usize, bool) {
        let close = match self.byte(start + 2) {
            b'[' => "]'",
            b'{' => "}'",
            b'(' => ")'",
            b'<' => ">'",
            _ => return self.quoted(start + 1, b'\'', false),
        };
        match self.after(start + 3, close) {
            Some(end) => (end, false),
            None => (self.bytes.len(), true),
        }
    }

    fn number(&self, start: usize) -> usize {
        let mut i = start;
        while i < self.bytes.len() {
            let c = self.bytes[i];
            let is_exponent = matches!(c, b'+' | b'-') && matches!(self.byte(i - 1), b'e' | b'E');
            if !(c.is_ascii_alphanumeric() || c == b'.' || is_exponent && i > start) {
                break;
            }
            i += 1;
        }
        i
    }

    fn next(&self, at: usize) -> (Sort, usize, bool) {
        let c = self.bytes[at];
        let next = self.byte(at + 1);
        let kind = self.kind;
        let escapes = kind.is_mysql() || kind == Kind::ClickHouse;
        let done = |sort, (end, is_open)| (sort, end, is_open);
        match c {
            // To MySQL, `a--1` is a subtraction.
            b'-' if next == b'-' && (!kind.is_mysql() || self.byte(at + 2) <= b' ') => {
                (Sort::Comment, self.line_end(at), false)
            }
            b'#' | b'$' if next == b'{' => match self.after(at, "}") {
                Some(end) if end <= self.line_end(at) => (Sort::Parameter, end, false),
                _ => (Sort::Sign, at + 1, false),
            },
            b'#' if kind.is_mysql() => (Sort::Comment, self.line_end(at), false),
            b'/' if next == b'*' => done(Sort::Comment, self.comment(at)),
            b'\'' => done(Sort::Text, self.quoted(at, c, escapes)),
            b'"' if escapes => done(Sort::Text, self.quoted(at, c, true)),
            b'"' | b'`' => done(Sort::Name, self.quoted(at, c, false)),
            b'[' if matches!(kind, Kind::SqlServer | Kind::Sqlite) => {
                done(Sort::Name, self.quoted(at, b']', false))
            }
            b'$' if !kind.is_mysql() => match self.dollars(at) {
                Some(end) => done(Sort::Text, end),
                None => (Sort::Sign, at + 1, false),
            },
            b'e' | b'E' if next == b'\'' && kind.is_postgres() => {
                done(Sort::Text, self.quoted(at + 1, b'\'', true))
            }
            b'q' | b'Q' if next == b'\'' && kind.is_oracle() => done(Sort::Text, self.alternative(at)),
            // `U&'\0441'`, and the same for names.
            b'u' | b'U'
                if next == b'&' && kind.is_postgres() && matches!(self.byte(at + 2), b'\'' | b'"') =>
            {
                let quote = self.byte(at + 2);
                let sort = if quote == b'"' { Sort::Name } else { Sort::Text };
                done(sort, self.quoted(at + 2, quote, false))
            }
            b'n' | b'N' | b'x' | b'X' | b'b' | b'B' if next == b'\'' => {
                done(Sort::Text, self.quoted(at + 1, b'\'', escapes))
            }
            b'?' => (Sort::Parameter, at + 1, false),
            b':' if next.is_ascii_alphabetic() || next == b'_' => {
                (Sort::Parameter, self.word_end(at + 1), false)
            }
            b'0'..=b'9' => (Sort::Number, self.number(at), false),
            b'.' if next.is_ascii_digit() && !self.follows_name(at) => (Sort::Number, self.number(at), false),
            c if is_word(c) || matches!(c, b'@' | b'#') && (is_word(next) || next == b'@') => {
                let start = at + self.bytes[at..].iter().take_while(|b| **b == b'@').count();
                (Sort::Word, self.word_end(start.max(at + 1)), false)
            }
            _ => {
                let long = SIGNS.iter().find(|s| self.starts(at, s));
                (Sort::Sign, at + long.map_or(1, |s| s.len()), false)
            }
        }
    }

    fn word_end(&self, from: usize) -> usize {
        // Names can have it, but here it begins a comment or an operator.
        let is_sign = self.kind.is_mysql() || self.kind.is_postgres();
        self.bytes[from..]
            .iter()
            .position(|b| !is_word(*b) && (*b != b'#' || is_sign))
            .map_or(self.bytes.len(), |i| from + i)
    }

    fn follows_name(&self, at: usize) -> bool {
        at > 0 && (is_word(self.bytes[at - 1]) || matches!(self.bytes[at - 1], b'`' | b'"' | b']'))
    }
}

/// Letters of all languages count, as databases have names in Chinese too.
fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

pub fn tokens(text: &str, kind: Kind) -> Vec<Token> {
    tokens_until(text, 0, kind, |_| false)
}

/// The statement that begins here up to its semicolon, without comments. Only
/// that much of the text is read.
pub(crate) fn first_statement(text: &str, start: usize, kind: Kind) -> Vec<Token> {
    let mut tokens = tokens_until(text, start, kind, |t| t.is_sign(text, ";"));
    tokens.retain(|t| !says_nothing(t, text) && !t.is_sign(text, ";"));
    tokens
}

/// Reads on until a token is the last one that matters.
fn tokens_until(text: &str, start: usize, kind: Kind, is_last: impl Fn(&Token) -> bool) -> Vec<Token> {
    let reader = Reader {
        text,
        bytes: text.as_bytes(),
        kind,
    };
    let mut out: Vec<Token> = Vec::new();
    let mut at = start;
    while at < text.len() && !out.last().is_some_and(&is_last) {
        if reader.bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        // Spaces as Chinese keyboards write them separate words as well.
        if text[at..].starts_with('\u{3000}') {
            at += '\u{3000}'.len_utf8();
            continue;
        }
        let (sort, end, is_open) = reader.next(at);
        out.push(Token {
            sort,
            at: at..end,
            is_open,
        });
        at = end;
    }
    out
}

// ---- statements ------------------------------------------------------------

/// What a statement does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "SqlDeed")]
pub enum Deed {
    /// Returns rows and changes nothing.
    Query,
    /// Changes rows.
    Change,
    /// Changes tables and the like.
    Structure,
    /// Concerns only the connection: transactions, variables, `USE`.
    Session,
    /// Nobody can tell: a procedure, for example.
    Other,
}

/// Why one should think twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "SqlDanger")]
pub enum Danger {
    /// An `UPDATE` without a condition.
    UpdatesAll,
    DeletesAll,
    Empties,
    Drops,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    /// Without what separates it from the next one.
    pub at: Range<usize>,
    pub deed: Deed,
    pub danger: Option<Danger>,
    /// The table it is dangerous for.
    pub target: String,
    /// Its tokens, without comments.
    pub tokens: Vec<Token>,
}

struct Splitter<'t> {
    text: &'t str,
    kind: Kind,
    tokens: Vec<Token>,
}

impl Splitter<'_> {
    fn is(&self, i: usize, word: &str) -> bool {
        self.tokens.get(i).is_some_and(|t| t.is(self.text, word))
    }

    /// Whether a token is one of these words.
    fn any(&self, i: usize, words: &str) -> bool {
        words.split(' ').any(|w| self.is(i, w))
    }

    /// Whether a token is alone on its line.
    fn is_alone(&self, i: usize) -> bool {
        let at = &self.tokens[i].at;
        let before = self.text[..at.start].rsplit('\n').next().unwrap_or("");
        let after = self.text[at.end..].split('\n').next().unwrap_or("");
        before.trim().is_empty() && after.trim().is_empty()
    }

    /// Whether the statement that starts here has statements in it.
    fn is_routine(&self, start: usize) -> bool {
        if self.any(start, "DECLARE") {
            return self.kind.is_oracle();
        }
        if self.is(start, "BEGIN") {
            // `BEGIN;` starts a transaction.
            return self.kind.is_oracle();
        }
        if !self.any(start, "CREATE ALTER") {
            return false;
        }
        let head = (start + 1..start + 12).take_while(|i| !self.ends(*i, ";"));
        head.into_iter()
            .any(|i| self.any(i, "PROCEDURE FUNCTION TRIGGER EVENT PACKAGE TYPE"))
    }

    fn ends(&self, i: usize, delimiter: &str) -> bool {
        self.tokens
            .get(i)
            .is_none_or(|t| t.sort == Sort::Sign && self.text[t.at.start..].starts_with(delimiter))
    }

    fn split(&self) -> Vec<(Range<usize>, Range<usize>)> {
        let mut out = Vec::new();
        let mut delimiter = ";".to_owned();
        let mut i = 0;
        while i < self.tokens.len() {
            let start = i;
            // A command of MySQL's own client, and it goes up to the end of the line.
            if self.kind.is_mysql() && self.is(i, "DELIMITER") {
                let line = self.text[self.tokens[i].at.end..]
                    .split('\n')
                    .next()
                    .unwrap_or("");
                let end = self.tokens[i].at.end + line.len();
                if !line.trim().is_empty() {
                    line.trim().clone_into(&mut delimiter);
                }
                while self.tokens.get(i).is_some_and(|t| t.at.start < end) {
                    i += 1;
                }
                continue;
            }
            let is_routine = delimiter == ";" && self.is_routine(start);
            let (mut depth, mut has_body) = (0u32, false);
            let mut end = None;
            while i < self.tokens.len() {
                let token = &self.tokens[i];
                let is_slash = token.is_sign(self.text, "/") && self.kind.is_oracle() && self.is_alone(i);
                let is_go = token.is(self.text, "GO") && self.kind == Kind::SqlServer && self.is_alone(i);
                if is_slash || is_go {
                    end = Some((i, i + 1));
                    break;
                }
                if is_routine {
                    if self.any(i, "BEGIN CASE") && !self.is(i.wrapping_sub(1), "END") {
                        depth += 1;
                        has_body = true;
                    } else if self.is(i, "END") && !self.any(i + 1, "IF LOOP WHILE REPEAT FOR") {
                        depth = depth.saturating_sub(1);
                    }
                }
                if self.ends(i, &delimiter) {
                    let is_inside = is_routine && (depth > 0 || self.kind.is_oracle() && !has_body);
                    if !is_inside {
                        let stop = token.at.start + delimiter.len();
                        let next = (i..self.tokens.len())
                            .find(|j| self.tokens[*j].at.start >= stop)
                            .unwrap_or(self.tokens.len());
                        // A block of PL/SQL ends with a semicolon of its own.
                        let last = if is_routine && self.kind.is_oracle() {
                            i + 1
                        } else {
                            i
                        };
                        end = Some((last, next));
                        break;
                    }
                }
                i += 1;
            }
            let (last, next) = end.unwrap_or((self.tokens.len(), self.tokens.len()));
            if start < last {
                let at = self.tokens[start].at.start..self.tokens[last - 1].at.end;
                out.push((at, start..last));
            }
            i = next;
        }
        out
    }
}

/// Comments that MySQL runs, as its dumps have them, are no comments.
pub(crate) fn says_nothing(token: &Token, text: &str) -> bool {
    token.sort == Sort::Comment && !token.of(text).starts_with("/*!")
}

/// All statements of a text.
pub fn statements(text: &str, kind: Kind) -> Vec<Statement> {
    let tokens = tokens(text, kind);
    let splitter = Splitter {
        text,
        kind,
        tokens: tokens.into_iter().filter(|t| !says_nothing(t, text)).collect(),
    };
    let parts = splitter.split();
    parts
        .into_iter()
        .map(|(at, range)| {
            let tokens = splitter.tokens[range].to_vec();
            let (deed, danger, target) = judge(text, &tokens);
            Statement {
                at,
                deed,
                danger,
                target,
                tokens,
            }
        })
        .collect()
}

/// The statement the cursor is in or right behind, or else the one before it.
pub fn statement_at(all: &[Statement], offset: usize) -> Option<usize> {
    all.iter()
        .position(|s| s.at.start <= offset && offset <= s.at.end)
        .or_else(|| all.iter().rposition(|s| s.at.end <= offset))
        .or(if all.is_empty() { None } else { Some(0) })
}

/// Whether a text can stand behind `WHERE` and goes no further than that.
pub fn is_condition(text: &str, kind: Kind) -> bool {
    let mut depth = 0i32;
    for token in tokens(text, kind) {
        let is_comment = token.sort == Sort::Comment;
        // What is open would swallow what comes after it.
        if token.is_open || token.is_sign(text, ";") || is_comment && !token.of(text).starts_with("/*") {
            return false;
        }
        depth += i32::from(token.is_sign(text, "(")) - i32::from(token.is_sign(text, ")"));
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// The schema that names mean after a statement such as `USE shop`.
pub fn entered_schema(text: &str, statement: &Statement) -> Option<String> {
    let tokens = &statement.tokens;
    let is = |i: usize, words: &str| {
        tokens
            .get(i)
            .is_some_and(|t| words.split(' ').any(|w| t.is(text, w)))
    };
    let name = if is(0, "USE") && tokens.len() == 2 {
        tokens.get(1)
    } else if is(0, "SET ALTER") {
        let word = (1..tokens.len()).find(|i| is(*i, "SCHEMA CURRENT_SCHEMA SEARCH_PATH"))?;
        let mut rest = tokens[word + 1..].iter();
        rest.find(|t| !t.is(text, "TO") && !t.is_sign(text, "="))
    } else {
        None
    }?;
    Some(match name.sort {
        Sort::Word | Sort::Name => name.name(text),
        Sort::Text => name.name_of_text(text),
        _ => return None,
    })
}

/// How deep in parentheses each token is. The parentheses themselves count to
/// what is around them.
pub(crate) fn depths(text: &str, tokens: &[Token]) -> Vec<u32> {
    let mut depth = 0u32;
    tokens
        .iter()
        .map(|t| {
            if t.is_sign(text, ")") {
                depth = depth.saturating_sub(1);
            }
            let here = depth;
            if t.is_sign(text, "(") {
                depth += 1;
            }
            here
        })
        .collect()
}

fn judge(text: &str, tokens: &[Token]) -> (Deed, Option<Danger>, String) {
    let depths = depths(text, tokens);
    let is = |i: usize, words: &str| {
        tokens
            .get(i)
            .is_some_and(|t| words.split(' ').any(|w| t.is(text, w)))
    };
    let on_top = |words: &str| (0..tokens.len()).find(|i| depths[*i] == 0 && is(*i, words));
    let name_at = |mut i: usize| {
        while is(
            i,
            "TABLE VIEW DATABASE SCHEMA INDEX IF EXISTS FROM ONLY LOW_PRIORITY IGNORE QUICK MATERIALIZED COLUMN",
        ) {
            i += 1;
        }
        let mut name = String::new();
        while let Some(t) = tokens.get(i) {
            match t.sort {
                Sort::Word | Sort::Name => name.push_str(&t.name(text)),
                _ => break,
            }
            if tokens.get(i + 1).is_some_and(|t| t.is_sign(text, ".")) {
                name.push('.');
                i += 2;
            } else {
                break;
            }
        }
        name
    };
    let nothing = |deed| (deed, None, String::new());
    // The first word may be in parentheses: `(SELECT …) UNION (SELECT …)`.
    let first = (0..tokens.len())
        .find(|i| !tokens[*i].is_sign(text, "("))
        .unwrap_or(0);
    let mut verb = first;
    if is(first, "WITH") {
        // After the named queries comes what is done with them.
        const MAIN: &str = "SELECT INSERT UPDATE DELETE MERGE VALUES";
        verb = on_top(MAIN).unwrap_or(first);
    }
    if is(first, "EXPLAIN DESC DESCRIBE") {
        // `EXPLAIN ANALYZE` does what it explains.
        let runs = (first + 1..tokens.len().min(first + 8)).any(|i| is(i, "ANALYZE ANALYSE"));
        let changes = (first..tokens.len()).any(|i| is(i, "INSERT UPDATE DELETE MERGE"));
        return nothing(if runs && changes {
            Deed::Change
        } else {
            Deed::Query
        });
    }
    if is(verb, "SELECT VALUES TABLE SHOW HELP") {
        // `SELECT … INTO` makes a table or a file. A query in `WITH` can change rows.
        let into = is(verb, "SELECT") && on_top("INTO").is_some();
        let changes = is(first, "WITH")
            && (first..tokens.len()).any(|i| {
                depths[i] > 0
                    && is(i, "INSERT UPDATE DELETE MERGE")
                    && i > 0
                    && tokens[i - 1].is_sign(text, "(")
            });
        return nothing(if into || changes {
            Deed::Change
        } else {
            Deed::Query
        });
    }
    if is(verb, "PRAGMA") {
        let sets = tokens.iter().any(|t| t.is_sign(text, "="));
        return nothing(if sets { Deed::Other } else { Deed::Query });
    }
    if is(verb, "UPDATE") {
        let is_bounded = on_top("WHERE").is_some_and(|w| w > verb);
        let danger = (!is_bounded).then_some(Danger::UpdatesAll);
        return (Deed::Change, danger, name_at(verb + 1));
    }
    if is(verb, "DELETE") {
        let is_bounded = on_top("WHERE").is_some_and(|w| w > verb);
        let danger = (!is_bounded).then_some(Danger::DeletesAll);
        return (Deed::Change, danger, name_at(verb + 1));
    }
    if is(verb, "INSERT REPLACE MERGE LOAD COPY IMPORT") {
        return nothing(Deed::Change);
    }
    if is(verb, "TRUNCATE") {
        return (Deed::Structure, Some(Danger::Empties), name_at(verb + 1));
    }
    if is(verb, "DROP") {
        return (Deed::Structure, Some(Danger::Drops), name_at(verb + 1));
    }
    if is(verb, "CREATE ALTER RENAME COMMENT GRANT REVOKE") {
        let drops = is(verb, "ALTER") && on_top("DROP").is_some();
        let danger = drops.then_some(Danger::Drops);
        return (
            Deed::Structure,
            danger,
            if drops { name_at(verb + 1) } else { String::new() },
        );
    }
    if is(verb, "SET") {
        let is_global = is(verb + 1, "GLOBAL PERSIST PERSIST_ONLY");
        return nothing(if is_global { Deed::Other } else { Deed::Session });
    }
    const SESSION: &str = "USE BEGIN START COMMIT ROLLBACK SAVEPOINT RELEASE ABORT";
    if is(verb, SESSION) {
        return nothing(Deed::Session);
    }
    nothing(Deed::Other)
}

// ---- parameters ------------------------------------------------------------

/// A place in a statement that is still open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    /// `name` for `:name`, `#{name}` and `${name}`, and `1`, `2`… for question marks.
    pub name: String,
    pub at: Range<usize>,
    /// `${name}` stands for a piece of SQL, not for a value.
    pub is_raw: bool,
}

/// The open places of a statement, in order.
pub fn parameters(text: &str, statement: &Statement, kind: Kind) -> Vec<Parameter> {
    let mut count = 0;
    let mut out = Vec::new();
    for (i, token) in statement.tokens.iter().enumerate() {
        if token.sort != Sort::Parameter {
            continue;
        }
        let written = token.of(text);
        let inner = |from: usize| {
            // `#{id,jdbcType=BIGINT}`
            let name = written[from..].trim_end_matches('}');
            name.split(',').next().unwrap_or(name).trim().to_owned()
        };
        let (name, is_raw) = match written.as_bytes() {
            [b'?'] => {
                // To PostgreSQL this is also an operator: `data ? 'key'`.
                let before = i.checked_sub(1).map(|b| &statement.tokens[b]);
                let is_operator = kind.is_postgres()
                    && before.is_some_and(|b| match b.sort {
                        Sort::Word => !crate::words::is_joint(b.of(text)),
                        Sort::Name | Sort::Text => true,
                        _ => b.is_sign(text, ")"),
                    });
                if is_operator {
                    continue;
                }
                count += 1;
                (count.to_string(), false)
            }
            [b':', ..] => (written[1..].to_owned(), false),
            [b'$', ..] => (inner(2), true),
            _ => (inner(2), false),
        };
        out.push(Parameter {
            name,
            at: token.at.clone(),
            is_raw,
        });
    }
    out
}

/// A statement with values in its open places.
pub fn fill(
    text: &str,
    statement: &Statement,
    values: &HashMap<String, String>,
    kind: Kind,
) -> std::result::Result<String, String> {
    let mut out = String::new();
    let mut at = statement.at.start;
    for parameter in parameters(text, statement, kind) {
        let value = values
            .get(&parameter.name)
            .ok_or_else(|| parameter.name.clone())?;
        out.push_str(&text[at..parameter.at.start]);
        if parameter.is_raw {
            out.push_str(value);
        } else {
            out.push_str(&as_value(value, kind));
        }
        at = parameter.at.end;
    }
    out.push_str(&text[at..statement.at.end]);
    Ok(out)
}

/// What someone has typed for a value, the way SQL wants it: numbers as they
/// are, and everything else as a text unless it is one already.
fn as_value(typed: &str, kind: Kind) -> String {
    let value = typed.trim();
    let is_text = value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'');
    let is_word = ["null", "true", "false"]
        .iter()
        .any(|w| value.eq_ignore_ascii_case(w));
    if is_text || is_word || is_number(value) {
        return value.to_owned();
    }
    text_literal(typed, kind)
}

/// Numbers as one writes them. `007` is none: the zeros would be lost.
pub fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    all_digits(whole) && all_digits(fraction) && (whole == "0" || !whole.starts_with('0'))
}

/// A text in quotes.
pub fn text_literal(text: &str, kind: Kind) -> String {
    let text = text.replace('\'', "''");
    if kind.is_mysql() || kind == Kind::ClickHouse {
        format!("'{}'", text.replace('\\', "\\\\"))
    } else {
        format!("'{text}'")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str, kind: Kind) -> Vec<&str> {
        statements(text, kind).into_iter().map(|s| &text[s.at]).collect()
    }

    fn deed(text: &str, kind: Kind) -> (Deed, Option<Danger>) {
        let all = statements(text, kind);
        assert_eq!(all.len(), 1, "{text}");
        (all[0].deed, all[0].danger)
    }

    #[test]
    fn conditions_stay_behind_their_where() {
        let ok = |text: &str| is_condition(text, Kind::Mysql);
        assert!(ok("id > 3 and (name like 'a;%' or name is null)"));
        assert!(ok("a = 1 /* why */"));
        for wrong in [
            "a = 1; drop table t",
            "a = 1) or (1 = 1",
            "(a = 1",
            "a = 'x",
            "a = 1 -- and",
        ] {
            assert!(!ok(wrong), "{wrong}");
        }
    }

    #[test]
    fn statements_that_lead_to_another_schema() {
        let entered = |text: &str, kind| entered_schema(text, &statements(text, kind)[0]);
        assert_eq!(entered("use `shop`;", Kind::Mysql).as_deref(), Some("shop"));
        assert_eq!(
            entered("SET search_path TO app, public", Kind::Postgres).as_deref(),
            Some("app")
        );
        assert_eq!(
            entered("ALTER SESSION SET CURRENT_SCHEMA = HR", Kind::Oracle).as_deref(),
            Some("HR")
        );
        assert_eq!(
            entered("set schema \"APP\"", Kind::Dameng).as_deref(),
            Some("APP")
        );
        assert_eq!(entered("set names utf8", Kind::Mysql), None);
        assert_eq!(entered("select 1", Kind::Mysql), None);
    }

    #[test]
    fn semicolons_in_texts_and_comments_separate_nothing() {
        let text = "select ';' -- a; b\n, \"x;y\" from t; /* ; */ select 2;\n-- nothing; here\n;";
        assert_eq!(
            split(text, Kind::Postgres),
            ["select ';' -- a; b\n, \"x;y\" from t", "select 2"]
        );
        assert_eq!(
            split(r"select 'it\'s; fine'; select 'a\\'; select 1", Kind::Mysql),
            [r"select 'it\'s; fine'", r"select 'a\\'", "select 1"]
        );
        assert_eq!(
            split("select 'a\\'; select 1", Kind::Postgres),
            ["select 'a\\'", "select 1"]
        );
        assert_eq!(
            split("select 1 # one; two\n; select a--1", Kind::Mysql),
            ["select 1", "select a--1"]
        );
        assert_eq!(split("select 'open; text", Kind::Mysql), ["select 'open; text"]);
        assert!(split(" -- only words\n", Kind::Mysql).is_empty());
        assert_eq!(
            split("/*!40101 SET NAMES utf8 */; select 1", Kind::Mysql).len(),
            2,
            "dumps are full of these"
        );
    }

    #[test]
    fn routines_stay_in_one_piece() {
        let mysql = "CREATE PROCEDURE p() BEGIN IF 1 THEN SELECT 1; END IF; SELECT CASE WHEN 1 THEN 2 END; END; SELECT 3";
        assert_eq!(split(mysql, Kind::Mysql).len(), 2);
        let with_delimiter =
            "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; END//\nDELIMITER ;\nSELECT 2;";
        assert_eq!(
            split(with_delimiter, Kind::Mysql),
            ["CREATE PROCEDURE p() BEGIN SELECT 1; END", "SELECT 2"]
        );
        let postgres =
            "create function f() returns int as $$ begin return 1; end; $$ language plpgsql; select f()";
        assert_eq!(split(postgres, Kind::Postgres).len(), 2);
        let tagged = "do $body$ begin perform 1; end $body$; select 1";
        assert_eq!(split(tagged, Kind::Postgres).len(), 2);
        let oracle = "create or replace function f return number is x number; begin x := 1; return x; end;\n/\nselect f from dual;\nbegin null; end;\n/\n";
        let parts = split(oracle, Kind::Oracle);
        assert_eq!(parts.len(), 3);
        assert!(parts[0].ends_with("end;") && parts[1] == "select f from dual");
        assert_eq!(parts[2], "begin null; end;");
        assert_eq!(split("select 1\nGO\nselect 2", Kind::SqlServer).len(), 2);
        assert_eq!(split("begin; select 1; commit;", Kind::Postgres).len(), 3);
    }

    #[test]
    fn statements_are_known_by_what_they_do() {
        use Danger::*;
        use Deed::*;
        let of = |text| deed(text, Kind::Mysql);
        assert_eq!(of("select * from t"), (Query, None));
        assert_eq!(of("(select 1) union (select 2)"), (Query, None));
        assert_eq!(of("show tables"), (Query, None));
        assert_eq!(of("with a as (select 1) select * from a"), (Query, None));
        assert_eq!(
            of("with a as (select 1) delete from t where id in (select 1 from a)"),
            (Change, None)
        );
        assert_eq!(
            of("update t set a = (select 1 from b where b.id = 1)"),
            (Change, Some(UpdatesAll)),
            "the condition is one of another query"
        );
        assert_eq!(of("update t set a = 1 where id = 2"), (Change, None));
        assert_eq!(of("delete from t"), (Change, Some(DeletesAll)));
        assert_eq!(of("truncate table t"), (Structure, Some(Empties)));
        assert_eq!(of("drop table if exists t"), (Structure, Some(Drops)));
        assert_eq!(of("alter table t drop column a"), (Structure, Some(Drops)));
        assert_eq!(of("alter table t add a int"), (Structure, None));
        assert_eq!(of("set @a = 1"), (Session, None));
        assert_eq!(of("set global a = 1"), (Other, None));
        assert_eq!(of("call p()"), (Other, None));
        assert_eq!(of("select * from t into outfile '/tmp/x'"), (Change, None));
        assert_eq!(of("explain delete from t"), (Query, None));
        assert_eq!(of("replace into t values (1)"), (Change, None));
        assert_eq!(
            deed("explain analyze delete from t", Kind::Postgres),
            (Change, None)
        );
        assert_eq!(
            deed(
                "with gone as (delete from t returning *) select * from gone",
                Kind::Postgres
            ),
            (Change, None)
        );
        assert_eq!(deed("pragma table_info(t)", Kind::Sqlite), (Query, None));
        assert_eq!(deed("pragma user_version = 2", Kind::Sqlite), (Other, None));
        let all = statements("drop table if exists `shop`.`order`", Kind::Mysql);
        assert_eq!(all[0].target, "shop.order");
    }

    #[test]
    fn the_cursor_belongs_to_the_statement_next_to_it() {
        let text = "select 1;\n\nselect 2;\n";
        let all = statements(text, Kind::Mysql);
        let at = |offset| statement_at(&all, offset);
        assert_eq!(
            (at(0), at(8), at(9), at(10)),
            (Some(0), Some(0), Some(0), Some(0))
        );
        assert_eq!((at(11), at(text.len())), (Some(1), Some(1)));
        assert_eq!(statement_at(&[], 0), None);
    }

    #[test]
    fn open_places_get_values() {
        let filled = |text: &str, kind, values: &[(&str, &str)]| {
            let all = statements(text, kind);
            let values = values
                .iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect();
            fill(text, &all[0], &values, kind)
        };
        assert_eq!(
            filled(
                "select * from ${table} where id = #{id,jdbcType=BIGINT} and name = #{name}",
                Kind::Mysql,
                &[("table", "t"), ("id", "3"), ("name", "O'Neil")]
            )
            .unwrap(),
            "select * from t where id = 3 and name = 'O''Neil'"
        );
        assert_eq!(
            filled(
                "select a::text from t where b = :b and c = ? and d = ?",
                Kind::Postgres,
                &[("b", "007"), ("1", "null"), ("2", "'x'")]
            )
            .unwrap(),
            "select a::text from t where b = '007' and c = null and d = 'x'"
        );
        assert_eq!(filled("select ?", Kind::Mysql, &[]), Err("1".to_owned()));
        let json = "select * from t where data ? 'a' and id = ? limit ?";
        let names = |kind| {
            let all = statements(json, kind);
            parameters(json, &all[0], kind).len()
        };
        assert_eq!((names(Kind::Postgres), names(Kind::Mysql)), (2, 3));
    }

    #[test]
    fn names_come_out_of_their_quotes() {
        let names = |text: &str, kind| -> Vec<String> {
            let found = tokens(text, kind);
            found
                .iter()
                .filter(|t| matches!(t.sort, Sort::Name | Sort::Word))
                .map(|t| t.name(text))
                .collect()
        };
        assert_eq!(names("`a``b` 订单 x1", Kind::Mysql), ["a`b", "订单", "x1"]);
        assert_eq!(names("[a b] \"c\"", Kind::SqlServer), ["a b", "c"]);
        assert_eq!(names("`open", Kind::Mysql), ["open"]);
    }
}
