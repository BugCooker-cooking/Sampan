//! What can come next in a statement.

use crate::kind::Kind;
use crate::query::{Bond, Reader, Source, as_source, find, ties};
use crate::sql::{self, Sort, Token};
use crate::structure::{Column, Structure, Table, TableKind};
use crate::words;
use serde::Serialize;
use std::collections::HashSet;
use std::ops::Range;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SuggestionKind {
    Word,
    Function,
    Schema,
    Table,
    View,
    Column,
    /// What a table is called in this query.
    Alias,
    /// A condition that ties two tables together.
    Condition,
    /// One of the values a column can have.
    Value,
    /// Something the program gives to the statement: `#{id}`.
    Parameter,
    /// A Java class, or an alias that MyBatis has for one.
    Class,
    /// A method of a mapper.
    Method,
    /// A property of a Java class.
    Property,
    /// Something that another place of the file names: `<sql id>`, `<resultMap id>`.
    Fragment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "SqlSuggestion")]
pub struct Suggestion {
    pub label: String,
    pub kind: SuggestionKind,
    /// The type of a column, what goes into a function, or the table of an alias.
    pub detail: String,
    pub comment: String,
    pub insert: String,
    /// How much of `insert` is in front of the cursor then.
    pub cursor: u32,
    /// From -99 to 99. Higher ones come first.
    pub rank: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completion {
    /// What is replaced.
    pub at: Range<usize>,
    pub items: Vec<Suggestion>,
    /// There are more than these, and with another letter one has to ask again.
    pub is_cut: bool,
    /// Schemas whose tables are not known yet. With them there would be more.
    pub missing: Vec<String>,
}

/// What is known about the place besides the statement.
#[derive(Debug, Clone, Default)]
pub struct Nearby {
    /// The names in the rest of the file, in small letters. A table that is
    /// among them is likely to be meant again.
    pub names: HashSet<String>,
    /// What the file is about: `ProductSku` for `ProductSkuMapper`.
    pub topic: String,
    /// What the statement has to begin with: `INSERT`. Empty if nobody knows.
    pub begins: String,
    /// The text can also begin in the middle of a statement.
    pub is_part: bool,
    /// No other statement can come after this one.
    pub is_alone: bool,
    /// Whether somebody writes the words of the language in small letters, if
    /// the statement itself cannot say it.
    pub is_small: Option<bool>,
    /// A loop gets lines of its own.
    pub is_wide: bool,
    /// What the program gives to the statement.
    pub parameters: Vec<Given>,
}

/// A value that the program gives to a statement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Given {
    /// As it is written between `#{` and `}`.
    pub name: String,
    pub type_name: String,
    /// There are several, so each of them has to be written on its own.
    pub is_list: bool,
}

/// Whether a table is likely to be the one for `ProductSku`. Many have a prefix:
/// `t_order`, `mall_product_sku`.
pub fn is_about(table: &str, topic: &str) -> bool {
    let (topic, name) = (words::parts(topic), words::parts(table));
    !topic.is_empty() && (name == topic || name.len() == topic.len() + 1 && name.ends_with(&topic))
}

impl Nearby {
    /// How likely a table is to be meant, as far as the file tells.
    fn liking(&self, table: &Table) -> i32 {
        match () {
            () if is_about(&table.name, &self.topic) => 8,
            () if self.names.contains(&table.name.to_lowercase()) => 5,
            () => 0,
        }
    }
}

/// The words of a text, in small letters.
pub fn names_in(text: &str) -> HashSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// More than these nobody reads.
const MOST: usize = 400;

// ---- suggestions -----------------------------------------------------------

struct Writer<'a> {
    kind: Kind,
    /// What is typed so far.
    typed: &'a str,
    /// Someone who types small letters wants small letters.
    is_small: bool,
    /// Between quotes, nothing needs any more.
    in_quotes: bool,
    items: Vec<Suggestion>,
    /// Some things are only offered once there are more letters.
    waits: bool,
    /// Another statement can begin there. Many forget the semicolon before it.
    can_start: bool,
}

impl Writer<'_> {
    fn name(&self, name: &str) -> String {
        if self.in_quotes {
            name.to_owned()
        } else if self.is_small {
            self.kind.small_name_of(name)
        } else {
            self.kind.name_of(name)
        }
    }

    fn cased(&self, word: &str) -> String {
        if self.is_small {
            word.to_lowercase()
        } else {
            word.to_owned()
        }
    }

    /// Adds something unless it is there already, or cannot be meant.
    fn add(&mut self, item: Suggestion) {
        let is_known = |i: &Suggestion| i.insert == item.insert && i.kind == item.kind;
        if !item.insert.is_empty()
            && (is_meant(&item.label, self.typed) || is_meant(&item.insert, self.typed))
            && !self.items.iter().any(is_known)
        {
            self.items.push(item);
        }
    }

    fn word(&mut self, word: &str, rank: i32) {
        let insert = self.cased(word);
        self.add(Suggestion {
            label: insert.clone(),
            cursor: insert.len() as u32,
            insert,
            kind: SuggestionKind::Word,
            detail: String::new(),
            comment: String::new(),
            rank,
        });
    }

    /// Adds words with commas in between, the most likely first.
    fn words(&mut self, words: &str, rank: i32) {
        for (i, word) in words.split(", ").enumerate() {
            self.word(word, rank - (i as i32).min(20));
        }
    }

    fn functions(&mut self, rank: i32) {
        for function in words::functions(self.kind) {
            let (name, arguments) = match function.split_once('(') {
                Some((name, arguments)) => (name, Some(arguments)),
                None => (function, None),
            };
            let name = self.cased(name);
            let (insert, cursor) = match arguments {
                None => (name.clone(), name.len()),
                Some(")") => (format!("{name}()"), name.len() + 2),
                // Counting rows is what one wants most of the time.
                Some("*)") => (format!("{name}(*)"), name.len() + 3),
                Some(_) => (format!("{name}()"), name.len() + 1),
            };
            self.add(Suggestion {
                label: name,
                insert,
                cursor: cursor as u32,
                kind: SuggestionKind::Function,
                detail: arguments.map(|a| format!("({a}")).unwrap_or_default(),
                comment: String::new(),
                rank,
            });
        }
    }

    fn column(&mut self, column: &Column, owner: Option<&str>, rank: i32) {
        let mut insert = self.name(&column.name);
        let mut detail = column.type_name.clone();
        if let Some(owner) = owner {
            insert = format!("{}.{insert}", self.name(owner));
            detail = format!("{owner} {detail}").trim().to_owned();
        }
        self.add(Suggestion {
            label: column.name.clone(),
            cursor: utf16(&insert),
            insert,
            kind: SuggestionKind::Column,
            detail,
            comment: column.comment.clone(),
            // The key is wanted often.
            rank: rank + i32::from(column.key),
        });
    }

    /// The columns of a table that nobody has named yet, with its name.
    fn columns_of(&mut self, table: &Table, rank: i32) {
        for column in &table.columns {
            let before = self.items.len();
            self.column(column, None, rank);
            if let Some(item) = self.items.get_mut(before) {
                item.detail = format!("{} {}", table.name, column.type_name);
            }
        }
    }

    fn table(&mut self, table: &Table, rank: i32) {
        let insert = self.name(&table.name);
        let is_view = table.kind == TableKind::View;
        self.add(Suggestion {
            label: table.name.clone(),
            cursor: utf16(&insert),
            insert,
            kind: if is_view {
                SuggestionKind::View
            } else {
                SuggestionKind::Table
            },
            detail: String::new(),
            comment: table.comment.clone(),
            rank,
        });
    }

    fn simple(&mut self, kind: SuggestionKind, label: &str, insert: String, detail: &str, rank: i32) {
        self.add(Suggestion {
            label: label.to_owned(),
            cursor: utf16(&insert),
            insert,
            kind,
            detail: detail.to_owned(),
            comment: String::new(),
            rank,
        });
    }
}

fn utf16(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// Whether the letters somebody has typed are all in a name, in their order.
fn is_meant(name: &str, typed: &str) -> bool {
    let mut letters = name.chars().flat_map(char::to_lowercase);
    typed
        .chars()
        .flat_map(char::to_lowercase)
        .all(|t| letters.any(|l| l == t))
}

/// How well it fits, for choosing among too many.
fn fit(label: &str, typed: &str) -> i32 {
    let (label, typed) = (label.to_lowercase(), typed.to_lowercase());
    if label.starts_with(&typed) {
        2
    } else {
        i32::from(label.contains(&typed))
    }
}

pub fn complete(text: &str, offset: usize, kind: Kind, structure: &Structure) -> Completion {
    let nearby = Nearby {
        names: names_in(text),
        ..Nearby::default()
    };
    complete_near(text, offset, kind, structure, &nearby)
}

/// The same for a statement that is only a part of a file.
pub fn complete_near(
    text: &str,
    offset: usize,
    kind: Kind,
    structure: &Structure,
    nearby: &Nearby,
) -> Completion {
    let offset = offset.min(text.len());
    let nothing = Completion {
        at: offset..offset,
        ..Completion::default()
    };
    let all = sql::tokens(text, kind);
    // A comment up to the end of the line goes on with every letter.
    let goes_on = |t: &Token| {
        let is_written = matches!(t.sort, Sort::Word | Sort::Number | Sort::Parameter);
        t.is_open || is_written || t.sort == Sort::Comment && !t.of(text).starts_with("/*")
    };
    let under = all
        .iter()
        .find(|t| t.at.start < offset && (offset < t.at.end || offset == t.at.end && goes_on(t)));
    // Nothing helps in comments, numbers, and texts that are not a value of an enum.
    let (at, in_quotes) = match under {
        None => (offset..offset, false),
        Some(t) => match t.sort {
            Sort::Word => (t.at.clone(), false),
            Sort::Name | Sort::Text => {
                let end = if t.is_open { t.at.end } else { t.at.end - 1 };
                if offset > end {
                    return nothing;
                }
                (t.at.start + 1..end, true)
            }
            Sort::Sign if offset >= t.at.end => (offset..offset, false),
            _ => return nothing,
        },
    };
    let typed = text.get(at.start..offset).unwrap_or("");
    let in_text = under.is_some_and(|t| t.sort == Sort::Text);

    // The statement around the cursor, without what is being typed.
    let place = under.map_or(offset, |t| t.at.start);
    let statements = sql::statements(text, kind);
    let current = statements
        .iter()
        .find(|s| s.at.start <= place && offset <= s.at.end)
        .or_else(|| {
            // Right behind one that is not finished with a semicolon.
            let last = statements.iter().rfind(|s| s.at.end <= place)?;
            let between = sql::tokens(&text[last.at.end..place], kind);
            between.iter().all(|t| t.sort == Sort::Comment).then_some(last)
        });
    let tokens: Vec<Token> = current
        .map(|s| {
            s.tokens
                .iter()
                .filter(|t| t.at.start != place || under.is_none())
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let cursor = tokens
        .iter()
        .position(|t| t.at.start >= place)
        .unwrap_or(tokens.len());

    let letters: String = typed.chars().filter(|c| c.is_alphabetic()).collect();
    let is_small = if letters.is_empty() {
        let by_now = || writes_small(text, &all, offset, &|_| true).unwrap_or(true);
        nearby.is_small.unwrap_or_else(by_now)
    } else {
        !letters.contains(char::is_uppercase)
    };
    let mut writer = Writer {
        kind,
        typed,
        is_small,
        in_quotes: in_quotes && !in_text,
        items: Vec::new(),
        waits: false,
        can_start: !nearby.is_alone && is_first_on_line(text, at.start),
    };
    let reader = Reader::new(text, &tokens, kind, structure);
    reader.suggest(cursor, in_text, nearby, &mut writer);

    let mut items = writer.items;
    let is_cut = writer.waits || items.len() > MOST;
    if items.len() > MOST {
        items.sort_by_key(|i| (-fit(&i.label, typed), -i.rank, i.label.len()));
        items.truncate(MOST);
    }
    items.sort_by_key(|i| -i.rank);
    let mut missing = reader.missing.into_inner();
    missing.sort();
    missing.dedup();
    Completion {
        at,
        items,
        is_cut,
        missing,
    }
}

fn is_first_on_line(text: &str, offset: usize) -> bool {
    let line = text[..offset].rsplit('\n').next().unwrap_or("");
    line.trim().is_empty()
}

/// A loop that writes the values of a list for an `IN`.
pub fn each_of(list: &str, one: &str, is_wide: bool) -> String {
    let (deep, end) = if is_wide { ("\n\t", "\n") } else { ("", "") };
    format!(
        "<foreach collection=\"{list}\" item=\"{one}\" open=\"(\" separator=\",\" close=\")\">{deep}#{{{one}}}{end}</foreach>"
    )
}

/// Whether somebody writes the words of the language in small letters before
/// this place. Only those that `counts` says yes to are from that person.
pub fn writes_small_at(
    text: &str,
    offset: usize,
    kind: Kind,
    counts: &dyn Fn(&Range<usize>) -> bool,
) -> Option<bool> {
    writes_small(text, &sql::tokens(text, kind), offset, counts)
}

fn writes_small(
    text: &str,
    tokens: &[Token],
    offset: usize,
    counts: &dyn Fn(&Range<usize>) -> bool,
) -> Option<bool> {
    let is_one = |t: &&Token| t.at.end <= offset && t.sort == Sort::Word && words::is_joint(t.of(text));
    let last = tokens.iter().rfind(|t| is_one(t) && counts(&t.at))?;
    Some(!last.of(text).contains(|c: char| c.is_ascii_uppercase()))
}

impl Reader<'_> {
    fn suggest(&self, at: usize, in_text: bool, nearby: &Nearby, out: &mut Writer) {
        let blocks = self.blocks(at);
        let block = &blocks[0];
        let own = self.sources(block, 0);
        // A query in another one sees what that one has as well.
        let outer: Vec<Source> = blocks[1..].iter().flat_map(|b| self.sources(b, 0)).collect();
        let previous = at.checked_sub(1);
        if in_text {
            if let Some(p) = previous {
                self.values(p, block, &own, true, out);
            }
            return;
        }
        // Behind a dot
        if let Some(p) = previous
            && self.sign(p, ".")
        {
            return self.behind_dot(p, &own, &outer, out);
        }
        let Some(previous) = previous.filter(|_| at > block.start) else {
            if at == 0 && nearby.is_part {
                self.columns(&own, &outer, nearby, out);
            }
            return self.at_start(at, &nearby.begins, out);
        };
        let clause = self.clause(at, block);
        let in_clause = |words: &str| clause.is_some_and(|c| self.is(c, words));
        let open = self.open(at, block);

        if let Some(open) = open
            && let Some(source) = self.column_list(open, block)
        {
            if self.sign(previous, "(") || self.sign(previous, ",") {
                for column in &source.columns {
                    out.column(column, None, 40);
                }
            }
            return;
        }
        if self.ends_value(previous) {
            let is_table = open.is_none() && in_clause("FROM JOIN INTO UPDATE USING")
                || self.is(block.start, "TRUNCATE DROP ALTER DESC DESCRIBE") && clause.is_none();
            let words = if is_table {
                after_table(self, clause, block)
            } else {
                after_value(self, clause)
            };
            out.words(words, 30);
            return self.more_words(out);
        }
        self.parameters(previous, block, nearby, out);
        if let Some(words) = self.fixed(previous) {
            return out.words(words, 50);
        }
        // The name of something new.
        if self.is(previous, "AS") && !open.is_some_and(|o| o > 0 && self.is(o - 1, "CAST")) {
            return;
        }
        const TABLES: &str =
            "FROM JOIN STRAIGHT_JOIN INTO UPDATE TABLE DESC DESCRIBE TRUNCATE REFERENCES ONLY VIEW";
        let before = |words: &str| previous > 0 && self.is(previous - 1, words);
        let wants_table = open.is_none()
            && self.is(previous, TABLES)
            && !before("FOR KEY DO")
            && !(self.is(previous, "DESC") && in_clause("ORDER"))
            && !self.is(previous, "VIEW")
            || open.is_none() && self.sign(previous, ",") && in_clause("FROM")
            || self.is(previous, "VIEW") && self.is(block.start, "DROP ALTER")
            || self.is(previous, "ON") && self.is(block.start, "CREATE") && clause == Some(previous);
        if wants_table {
            return self.tables(&own, nearby, out);
        }
        if self.is(previous, "USE") {
            for schema in &self.structure.schemas {
                let insert = out.name(schema);
                out.simple(SuggestionKind::Schema, schema, insert, "", 40);
            }
            return;
        }
        // The values of `VALUES` have nothing to do with the columns of a table.
        let is_values = in_clause("VALUES") && !self.is(block.start, "UPDATE");
        if self.is(previous, "ON") && in_clause("ON") && !out.in_quotes {
            self.conditions(&own, None, out);
        }
        if let Some((owner, name)) = self.partner(previous, None, &own, &outer)
            && let Some(source) = own.iter().chain(&outer).find(|s| s.name == owner)
            && let Some(column) = source.columns.iter().find(|c| c.name == name)
        {
            out.column(column, Some(&owner), 70);
        }
        self.values(previous, block, &own, false, out);
        if !is_values {
            self.columns(&own, &outer, nearby, out);
        }
        out.functions(-10);
        if self.is(previous, "SELECT") {
            out.words("DISTINCT, *", 5);
        }
        if self.sign(previous, "(") {
            out.word("SELECT", 5);
        }
        out.words("CASE, NOT, EXISTS, NULL", -20);
        self.more_words(out);
    }

    /// Words that can only be meant if one types them.
    fn more_words(&self, out: &mut Writer) {
        if out.typed.is_empty() {
            out.waits = true;
        } else if !out.in_quotes {
            out.words(words::GOES_ON, -40);
            out.words(words::more(self.kind), -40);
            if out.can_start {
                self.starts(-60, out);
            }
        }
    }

    fn starts(&self, rank: i32, out: &mut Writer) {
        out.words(words::STARTS, rank);
        out.words(words::starts(self.kind), rank - 30);
    }

    /// What has to follow some words.
    fn fixed(&self, i: usize) -> Option<&'static str> {
        // `LEFT(name, 2)` is a function, but then there is a parenthesis.
        const NEXT: [(&str, &str); 12] = [
            ("GROUP ORDER PARTITION", "BY"),
            ("LEFT RIGHT FULL NATURAL", "JOIN, OUTER JOIN"),
            ("INNER CROSS OUTER", "JOIN"),
            ("IS", "NULL, NOT NULL"),
            ("INSERT", "INTO, IGNORE INTO"),
            ("DELETE", "FROM"),
            ("CREATE", "TABLE, INDEX, UNIQUE INDEX, VIEW, DATABASE"),
            ("DROP", "TABLE, INDEX, VIEW, COLUMN, DATABASE"),
            ("ALTER", "TABLE"),
            ("PRIMARY FOREIGN", "KEY"),
            (
                "SHOW",
                "TABLES, CREATE TABLE, INDEX FROM, COLUMNS FROM, DATABASES, PROCESSLIST, VARIABLES LIKE",
            ),
            // A number, and there is nothing to choose from.
            ("LIMIT OFFSET", ""),
        ];
        NEXT.iter()
            .find(|(words, _)| self.is(i, words))
            .map(|(_, next)| *next)
    }

    fn at_start(&self, at: usize, begins: &str, out: &mut Writer) {
        let is_inner = at > 0;
        if is_inner {
            return out.words("SELECT", 50);
        }
        let others: &[&str] = match begins {
            "" => return self.starts(50, out),
            "SELECT" => &["WITH"],
            "INSERT" => &["REPLACE", "MERGE"],
            _ => &[],
        };
        let all = words::STARTS
            .split(", ")
            .chain(words::starts(self.kind).split(", "));
        for (i, word) in all.enumerate() {
            let first = word.split(' ').next().unwrap_or(word);
            let fits = first == begins || others.contains(&first);
            // `<update>` is also for what nothing else is for, such as `CREATE TABLE`.
            if fits || !out.typed.is_empty() {
                out.word(word, if fits { 50 } else { -50 } - i as i32);
            }
        }
        out.waits |= out.typed.is_empty();
    }

    fn behind_dot(&self, dot: usize, own: &[Source], outer: &[Source], out: &mut Writer) {
        let mut names = Vec::new();
        let mut i = dot;
        while i > 0 && self.sign(i, ".") && matches!(self.tokens[i - 1].sort, Sort::Word | Sort::Name) {
            names.insert(0, self.tokens[i - 1].name(self.text));
            if i < 2 {
                break;
            }
            i -= 2;
        }
        let before = i;
        let Some(last) = names.last() else { return };
        if let [.., schema, table] = &names[..] {
            self.want(schema);
            if let Some(table) = self.structure.table(Some(schema), table) {
                table.columns.iter().for_each(|c| out.column(c, None, 40));
            }
            return;
        }
        let called = |s: &&Source| s.name.eq_ignore_ascii_case(last);
        if let Some(source) = own.iter().find(called).or_else(|| outer.iter().find(called)) {
            if self.is(before, "ON") {
                self.conditions(own, Some(last), out);
            }
            let partner = self.partner(before, Some(last), own, outer);
            let is_partner = |c: &Column| partner.as_ref().is_some_and(|(_, name)| *name == c.name);
            for column in &source.columns {
                out.column(column, None, if is_partner(column) { 70 } else { 40 });
            }
            if !source.columns.is_empty() {
                return;
            }
        }
        self.want(last);
        for table in self.structure.in_schema(last) {
            out.table(table, 40);
        }
        // One can also begin with the columns, before there is a FROM.
        if out.items.is_empty()
            && let Some(table) = self.structure.table(None, last)
        {
            table.columns.iter().for_each(|c| out.column(c, None, 40));
        }
    }

    fn tables(&self, own: &[Source], nearby: &Nearby, out: &mut Writer) {
        for named in self.named.iter().rev() {
            let insert = out.name(&named.name);
            out.simple(SuggestionKind::Alias, &named.name, insert, "WITH", 60);
        }
        let used: Vec<&str> = own.iter().filter_map(|s| s.table.as_deref()).collect();
        for table in self.structure.home_tables() {
            // Tables that belong to those before are likely to come next.
            let is_used = used.contains(&table.name.as_str());
            let bonds = (own.iter().filter(|_| !is_used)).filter_map(|s| {
                let all = ties(self.structure, s, &as_source(table));
                all.first().map(|tie| tie.bond)
            });
            let liking = if is_used { 0 } else { nearby.liking(table) };
            let nearness = match bonds.max() {
                // `sys_user` and `sys_user_role` are in the same part of the system.
                Some(Bond::Sure | Bond::Named) if own.iter().any(|s| has_prefix_of(table, s)) => 12,
                Some(Bond::Sure | Bond::Named) => 10,
                Some(Bond::Loose) => 3,
                None => 0,
            };
            out.table(table, 40 + liking + nearness);
        }
        for schema in &self.structure.schemas {
            if !schema.is_empty() && *schema != self.structure.home {
                let is_system = self.kind.is_system_schema(schema);
                let insert = out.name(schema);
                out.simple(
                    SuggestionKind::Schema,
                    schema,
                    insert,
                    "",
                    if is_system { -60 } else { -30 },
                );
            }
        }
    }

    fn columns(&self, own: &[Source], outer: &[Source], nearby: &Nearby, out: &mut Writer) {
        if own.is_empty() && outer.is_empty() {
            // Nobody has said yet where from. It may be a table that is in use nearby.
            let tables = || self.structure.home_tables().iter();
            let mut liked: Vec<(i32, &Table)> = tables().map(|t| (nearby.liking(t), t)).collect();
            liked.retain(|(liking, _)| *liking > 0);
            liked.sort_by_key(|(liking, _)| -liking);
            for (liking, table) in liked {
                out.columns_of(table, 20 + liking);
            }
            // With a few letters one can guess.
            if out.typed.len() < 2 {
                out.waits = true;
            } else {
                tables().for_each(|table| out.columns_of(table, -5));
                for table in self.structure.home_tables() {
                    out.table(table, -8);
                }
            }
            return;
        }
        let is_single = own.len() + outer.len() == 1;
        for (sources, rank) in [(own, 40), (outer, 20)] {
            for source in sources {
                for column in &source.columns {
                    out.column(column, (!is_single).then_some(&source.name), rank);
                }
            }
            for source in sources {
                let table = source.table.as_deref().unwrap_or_default();
                let detail = if source.has_alias { table } else { "" };
                let insert = out.name(&source.name);
                out.simple(SuggestionKind::Alias, &source.name, insert, detail, rank - 10);
            }
        }
    }

    /// What the program gives, where a value has to come next.
    fn parameters(&self, previous: usize, block: &Range<usize>, nearby: &Nearby, out: &mut Writer) {
        if nearby.parameters.is_empty() || out.in_quotes {
            return;
        }
        if self.is(previous, "IN") {
            for given in nearby.parameters.iter().filter(|g| g.is_list) {
                let (list, one) = (&given.name, words::one_of(&given.name));
                let gap = if nearby.is_wide { "\n" } else { "" };
                let text = format!("{gap}{}", each_of(list, &one, nearby.is_wide));
                let label = format!("foreach {list}");
                out.simple(SuggestionKind::Parameter, &label, text, &given.type_name, 75);
            }
            return;
        }
        let is_compared = ["=", "<>", "!=", "<", ">", "<=", ">="]
            .iter()
            .any(|s| self.sign(previous, s))
            || self.is(previous, "LIKE ILIKE REGEXP BETWEEN");
        let clause = self.clause(previous + 1, block);
        let in_clause = |words: &str| clause.is_some_and(|c| self.is(c, words));
        let open = self.open(previous + 1, block);
        let begins = self.sign(previous, "(") || self.sign(previous, ",");
        let of_in = open.filter(|o| begins && *o > 0 && self.is(o - 1, "IN"));
        let of_values = open.filter(|_| begins && in_clause("VALUES VALUE"));
        let is_count = self.is(previous, "LIMIT OFFSET") || self.sign(previous, ",") && in_clause("LIMIT");
        if !is_compared && !is_count && of_in.is_none() && of_values.is_none() {
            return;
        }
        // The column that gets the value, or is compared with it.
        let column = match (of_values, of_in) {
            (Some(open), _) => self.column_for_value(open, previous, block),
            (_, Some(open)) => {
                let name = open.checked_sub(2);
                name.map(|n| n.saturating_sub(usize::from(self.is(n, "NOT"))))
            }
            _ => {
                let name = previous.checked_sub(1);
                name.map(|n| n.saturating_sub(usize::from(self.is(n, "NOT"))))
            }
        };
        let letters = |c: usize| words::letters(&self.tokens[c].name(self.text));
        let is_for = |given: &Given, column: &str| {
            let last = given.name.rsplit('.').next().unwrap_or(&given.name);
            words::letters(last) == column
        };
        let column = column.filter(|c| !is_count && self.is_name(*c)).map(letters);
        let single = || nearby.parameters.iter().filter(|g| !g.is_list);
        // All at once, if there is something for each of the columns.
        if let Some(open) = of_values.filter(|o| *o == previous && out.typed.is_empty()) {
            let columns = (0..).map_while(|n| self.column_in_list(open, n, block));
            let all: Option<Vec<String>> = columns
                .map(letters)
                .map(|c| {
                    single()
                        .find(|g| is_for(g, &c))
                        .map(|g| format!("#{{{}}}", g.name))
                })
                .collect();
            if let Some(all) = all.filter(|a| a.len() > 1) {
                let rest = if all.len() > 2 { ", …" } else { "" };
                let label = format!("{}, {}{rest}", all[0], all[1]);
                let count = format!("× {}", all.len());
                out.simple(SuggestionKind::Parameter, &label, all.join(", "), &count, 80);
            }
        }
        for given in single() {
            let fits = column.as_ref().is_some_and(|c| is_for(given, c));
            // Behind `ON`, one column is compared with another.
            let rank = match (in_clause("ON"), fits) {
                (false, true) => 75,
                (true, true) => 60,
                (false, false) => 45,
                (true, false) => 15,
            };
            let text = format!("#{{{}}}", given.name);
            out.simple(
                SuggestionKind::Parameter,
                &text.clone(),
                text,
                &given.type_name,
                rank,
            );
        }
    }

    /// The column that a value in `INSERT INTO t (a, b) VALUES (1, 2)` is for.
    fn column_for_value(&self, open: usize, previous: usize, block: &Range<usize>) -> Option<usize> {
        let depth = self.depths[open];
        let count = |range: Range<usize>| {
            let is_comma = |i: &usize| self.depths[*i] == depth + 1 && self.sign(*i, ",");
            range.filter(is_comma).count()
        };
        self.column_in_list(open, count(open + 1..previous + 1), block)
    }

    /// The same by its number.
    fn column_in_list(&self, open: usize, number: usize, block: &Range<usize>) -> Option<usize> {
        let into = (block.start..open).find(|i| self.is(*i, "INTO"))?;
        let list = (into..open).find(|i| self.sign(*i, "("))?;
        let close = self.close(list);
        let mut columns =
            (list + 1..close).filter(|i| self.depths[*i] == self.depths[list] + 1 && !self.sign(*i, ","));
        columns.nth(number)
    }

    /// The table whose columns are listed in this parenthesis.
    fn column_list(&self, open: usize, block: &Range<usize>) -> Option<Source> {
        let mut i = open.checked_sub(1)?;
        while i >= 2 && self.sign(i - 1, ".") {
            i -= 2;
        }
        let word = i.checked_sub(1)?;
        let is_insert = self.is(word, "INTO");
        let is_index = self.is(word, "ON") && self.is(block.start, "CREATE");
        if !(is_insert || is_index) {
            return None;
        }
        let (mut names, _) = self.path(i);
        let name = names.pop()?;
        Some(self.table(names.pop(), name))
    }

    /// What a column with a list of values can be compared with.
    fn values(&self, previous: usize, block: &Range<usize>, own: &[Source], in_text: bool, out: &mut Writer) {
        let mut i = previous;
        if self.sign(i, ",") || self.sign(i, "(") {
            let Some(open) = self.open(i + 1, block).filter(|o| *o > 0 && self.is(o - 1, "IN")) else {
                return;
            };
            i = open - 1;
            if i > 0 && self.is(i - 1, "NOT") {
                i -= 1;
            }
        } else if !["=", "<>", "!="].iter().any(|s| self.sign(i, s)) {
            return;
        }
        let Some(column) = i.checked_sub(1).filter(|c| self.ends_value(*c)) else {
            return;
        };
        let name = self.tokens[column].name(self.text);
        let owner =
            (column >= 2 && self.sign(column - 1, ".")).then(|| self.tokens[column - 2].name(self.text));
        let found = own
            .iter()
            .filter(|s| owner.as_ref().is_none_or(|o| s.name.eq_ignore_ascii_case(o)))
            .find_map(|s| find(&s.columns, &name));
        for value in found.map(Column::choices).unwrap_or_default() {
            let insert = if in_text {
                value.clone()
            } else {
                format!("'{value}'")
            };
            out.simple(SuggestionKind::Value, &insert.clone(), insert, &name, 70);
        }
    }

    /// Conditions that tie the table before `ON` to the ones before that.
    /// `owner` is there already, with a dot.
    fn conditions(&self, own: &[Source], owner: Option<&str>, out: &mut Writer) {
        // With more tables behind the cursor, the one that is meant is not the last.
        let Some((last, earlier)) = own.split_last() else {
            return;
        };
        let begins = |s: &Source| s.name.to_lowercase().starts_with(&out.typed.to_lowercase());
        let is = |s: &Source, name: &str| s.name.eq_ignore_ascii_case(name);
        for other in earlier.iter().rev() {
            // Some begin with the new table, and some with the other one.
            let is_turned = match owner {
                Some(owner) if !is(last, owner) && !is(other, owner) => continue,
                Some(owner) => !is(last, owner),
                None => !begins(last) && begins(other),
            };
            for tie in ties(self.structure, other, last) {
                let (mut left, mut right) = ((last, &tie.b), (other, &tie.a));
                if is_turned {
                    std::mem::swap(&mut left, &mut right);
                }
                let side = |(table, _): (&Source, _), column: &str| {
                    format!("{}.{}", out.name(&table.name), out.name(column))
                };
                let conditions: Vec<String> = (left.1.iter().zip(right.1))
                    .map(|(l, r)| format!("{} = {}", side(left, l), side(right, r)))
                    .collect();
                let mut condition = conditions.join(&out.cased(" AND "));
                if owner.is_some() {
                    condition.drain(..=out.name(&left.0.name).len());
                }
                let rank = match tie.bond {
                    Bond::Sure => 90,
                    Bond::Named => 80,
                    Bond::Loose => 60,
                };
                out.simple(SuggestionKind::Condition, &condition.clone(), condition, "", rank);
            }
        }
    }

    /// The table and the column with the same values as the column before this
    /// `=`, which has the name of its table in front.
    fn partner(
        &self,
        equals: usize,
        wanted: Option<&str>,
        own: &[Source],
        outer: &[Source],
    ) -> Option<(String, String)> {
        let owner = equals.checked_sub(3)?;
        if !self.sign(equals, "=") || !self.sign(owner + 1, ".") || !self.ends_value(equals - 1) {
            return None;
        }
        let (owner, name) = (
            self.tokens[owner].name(self.text),
            self.tokens[equals - 1].name(self.text),
        );
        let all = || own.iter().chain(outer);
        let one = all().find(|s| s.name.eq_ignore_ascii_case(&owner))?;
        let others = all()
            .filter(|s| !s.name.eq_ignore_ascii_case(&owner))
            .filter(|s| wanted.is_none_or(|w| s.name.eq_ignore_ascii_case(w)));
        others
            .flat_map(|other| {
                ties(self.structure, one, other)
                    .into_iter()
                    .map(move |t| (other, t))
            })
            .find_map(|(other, tie)| {
                let i = tie.a.iter().position(|a| a.eq_ignore_ascii_case(&name))?;
                Some((other.name.clone(), tie.b[i].clone()))
            })
    }
}

/// Whether the name of a table begins like that of another.
fn has_prefix_of(table: &Table, source: &Source) -> bool {
    let other = source.table.as_deref().map(words::parts).unwrap_or_default();
    other.len() > 1 && words::parts(&table.name).first() == other.first()
}

fn after_table(reader: &Reader, clause: Option<usize>, block: &Range<usize>) -> &'static str {
    match clause {
        Some(c) if reader.is(c, "JOIN USING") => "ON, USING, AS",
        Some(c) if reader.is(c, "UPDATE") => "SET, AS, JOIN, LEFT JOIN",
        Some(c) if reader.is(c, "INTO") => "VALUES, SELECT, SET",
        Some(_) if reader.is(block.start, "DELETE") => "WHERE, USING",
        Some(_) => {
            "WHERE, JOIN, LEFT JOIN, INNER JOIN, ORDER BY, GROUP BY, LIMIT, AS, RIGHT JOIN, UNION ALL, UNION"
        }
        None => "ADD, ADD COLUMN, DROP COLUMN, RENAME TO, CASCADE",
    }
}

fn after_value(reader: &Reader, clause: Option<usize>) -> &'static str {
    const NEXT: [(&str, &str); 6] = [
        ("SELECT", "FROM, AS, OVER, END"),
        (
            "ON",
            "AND, WHERE, JOIN, LEFT JOIN, INNER JOIN, OR, ORDER BY, GROUP BY, LIMIT",
        ),
        (
            "WHERE HAVING",
            "AND, OR, ORDER BY, GROUP BY, LIMIT, LIKE, IN, IS NULL, IS NOT NULL, BETWEEN, NOT IN, UNION ALL",
        ),
        ("ORDER", "DESC, ASC, LIMIT"),
        ("GROUP", "ORDER BY, HAVING, LIMIT"),
        ("SET", "WHERE"),
    ];
    let next = |clause| NEXT.iter().find(|(words, _)| reader.is(clause, words));
    clause.and_then(next).map_or("", |(_, next)| *next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::tests::{shop, table};
    use crate::structure::{Foreign, Link};
    use std::collections::HashMap;
    use std::sync::Arc;

    /// What is offered at the bar, in order.
    fn offered(text: &str) -> Vec<String> {
        let offset = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let found = complete(&text, offset, Kind::Mysql, &shop());
        found.items.into_iter().map(|i| i.insert).collect()
    }

    /// The same for a statement in a file that also has these words in it, is
    /// about this, and where the program gives these values.
    fn offered_near(text: &str, names: &str, topic: &str, parameters: &str) -> Vec<String> {
        let offset = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let given = |name: &str| Given {
            name: name.trim_end_matches("[]").to_owned(),
            type_name: String::new(),
            is_list: name.ends_with("[]"),
        };
        let nearby = Nearby {
            names: names_in(names),
            topic: topic.to_owned(),
            is_part: !text.starts_with("select"),
            parameters: parameters.split_whitespace().map(given).collect(),
            ..Nearby::default()
        };
        let found = complete_near(&text, offset, Kind::Mysql, &shop(), &nearby);
        found.items.into_iter().map(|i| i.insert).collect()
    }

    #[test]
    fn what_the_rest_of_the_file_uses_comes_first() {
        let tables =
            |names: &str, topic: &str| offered_near("select * from |", names, topic, "")[..3].to_vec();
        assert_eq!(tables("", ""), ["t_order", "t_order_item", "t_user"]);
        assert_eq!(
            tables("update T_USER set", ""),
            ["t_user", "t_order", "t_order_item"]
        );
        assert_eq!(
            tables("from t_user", "OrderItem"),
            ["t_order_item", "t_user", "t_order"]
        );
        // What belongs to the tables in the statement is still more likely.
        let joined = offered_near("select * from t_order o join |", "archive", "", "");
        assert_eq!(joined[0], "t_order_item");
        // Nobody has said where from, but there are tables one can expect.
        let columns = offered_near("select |", "", "User", "");
        assert_eq!(columns[..4], ["id", "user_name", "level", "created_at"]);
        for part in ["|", "id, |"] {
            let columns = offered_near(part, "from t_order_item", "", "");
            assert!(columns.contains(&"goods".to_owned()), "{columns:?}");
        }
    }

    #[test]
    fn what_the_program_gives_comes_where_a_value_is_missing() {
        let first = |text: &str| {
            let offered = offered_near(text, "", "", "id userId item.orderNo page.size");
            offered.into_iter().next().unwrap_or_default()
        };
        assert_eq!(first("select * from t_order where user_id = |"), "#{userId}");
        assert_eq!(first("select * from t_order o where o.id <> |"), "#{id}");
        assert_eq!(
            first("select * from t_order where order_no not like |"),
            "#{item.orderNo}"
        );
        assert_eq!(
            first("select * from t_order where user_id not in (|"),
            "#{userId}"
        );
        assert_eq!(first("update t_order set order_no = |"), "#{item.orderNo}");
        assert_eq!(first("select * from t_order limit |"), "#{id}");
        assert_eq!(
            first("insert into t_order (id, order_no, user_id) values (|"),
            "#{id}, #{item.orderNo}, #{userId}"
        );
        assert_eq!(first("insert into t_order (id, amount) values (|"), "#{id}");
        assert_eq!(
            first("insert into t_order (id, order_no, user_id) values (#{id}, |"),
            "#{item.orderNo}"
        );
        assert_eq!(
            first("insert into t_order (id, `order_no`, user_id) values (max(1, 2), 'x', |"),
            "#{userId}"
        );
        let none = |text: &str| !first(text).starts_with('#');
        assert!(none("select | from t_order") && none("select * from t_order where |"));
        // There, one column is compared with another.
        assert!(none("select * from t_order o join t_user u on o.user_id = |"));
        let typed = offered_near("select * from t_order where user_id = us|", "", "", "id userId");
        assert_eq!(typed[0], "#{userId}");
        assert!(!typed.contains(&"#{id}".to_owned()));
    }

    #[test]
    fn several_values_are_written_one_by_one() {
        let text = "select * from t_order where user_id in |";
        assert_eq!(
            offered_near(text, "", "", "id query.userIds[]")[0],
            "<foreach collection=\"query.userIds\" item=\"userId\" open=\"(\" separator=\",\" close=\")\">#{userId}</foreach>"
        );
        let one = offered_near("select * from t_order where user_id = |", "", "", "id userIds[]");
        assert_eq!(one[0], "#{id}");
        assert!(!one.iter().any(|o| o.contains("userIds")), "{one:?}");
    }

    #[track_caller]
    fn has(text: &str, wanted: &[&str], unwanted: &[&str]) {
        let found = offered(text);
        for word in wanted {
            assert!(found.iter().any(|f| f == word), "{word} is missing in {found:?}");
        }
        for word in unwanted {
            assert!(!found.iter().any(|f| f == word), "{word} is in {found:?}");
        }
    }

    #[test]
    fn tables_come_after_from_and_join() {
        has(
            "select * from |",
            &["t_order", "t_user", "archive"],
            &["user_id", "where"],
        );
        has("select * from t_us|", &["t_user"], &["archive"]);
        has("select * from t_order o, |", &["t_user"], &["user_id"]);
        has("update |", &["t_order"], &[]);
        has("insert into |", &["t_order"], &[]);
        has("select * from archive.|", &["old_order"], &["t_order"]);
        has("select 1;\nselect * from |;\nselect 2", &["t_order"], &[]);
        let next = offered("select * from t_order o join |");
        assert_eq!(next[0], "t_order_item", "this one belongs to it: {next:?}");
        assert!(next.iter().position(|n| n == "t_user") < next.iter().position(|n| n == "t_order"));
        has(
            "select * from t_order |",
            &["where", "left join"],
            &["t_user", "on"],
        );
        has("select * from t_order o join t_user u |", &["on"], &["where"]);
    }

    #[test]
    fn more_letters_bring_more_when_there_is_nothing_to_go_by() {
        let ask = |text: &str| complete(text, text.len(), Kind::Mysql, &shop());
        assert!(
            ask("select u").is_cut,
            "columns are only guessed with two letters"
        );
        let found = ask("select us");
        assert!(!found.is_cut);
        assert!(found.items.iter().any(|i| i.insert == "user_name"), "{found:?}");
        assert!(
            ask("select * from t_order ").is_cut,
            "there are words nobody asks for"
        );
        assert!(!ask("select * from t_order w").is_cut);
        assert!(!ask("select * from t").is_cut);
    }

    #[test]
    fn columns_are_those_of_the_tables_in_the_query() {
        has(
            "select | from t_order",
            &["order_no", "`desc`", "count(*)"],
            &["user_name", "o.id"],
        );
        has("select o.| from t_order o", &["amount"], &["user_name"]);
        has(
            "select | from t_order o join t_user u on u.id = o.user_id",
            &["o.amount", "u.user_name", "u"],
            &["amount"],
        );
        has("select * from t_order where |", &["user_id"], &["goods"]);
        has("select * from t_order where use|", &["user_id"], &["amount"]);
        has(
            "select * from t_order where id = 1 |",
            &["and", "order by"],
            &["user_id"],
        );
        has("select * from t_order order by |", &["amount"], &["t_user"]);
        has("select * from t_order order by id |", &["desc", "limit"], &[]);
        has("update t_order set |", &["amount"], &["user_name"]);
        has(
            "insert into t_order (id, |",
            &["amount"],
            &["count(*)", "user_name"],
        );
        has("insert into t_order (id) values (|", &["now()"], &["amount"]);
        has("SELECT * FROM t_order WHERE id = 1 |", &["AND"], &["and"]);
        has("select us| ", &["user_id", "user_name"], &["goods"]);
        has("select `us|` from t_order", &["user_id"], &["`user_id`"]);
    }

    #[test]
    fn queries_within_queries_have_columns_too() {
        has(
            "select | from (select id, amount as total, count(*) from t_order) x",
            &["id", "total"],
            &["amount", "x.id"],
        );
        has("select x.| from (select * from t_user) x", &["user_name"], &[]);
        has(
            "with big as (select o.id, o.amount from t_order o), all_of as (select * from big) select | from all_of",
            &["id", "amount"],
            &["order_no"],
        );
        has(
            "with big (a, b) as (select 1, 2) select * from |",
            &["big", "t_order"],
            &[],
        );
        has(
            "select * from t_user u where exists (select 1 from t_order o where o.user_id = |)",
            &["u.id", "o.id"],
            &[],
        );
        has(
            "select id from t_order union all select | from t_user",
            &["user_name"],
            &["amount"],
        );
        has("select * from t_user where id in (|)", &["select"], &[]);
    }

    #[test]
    fn tables_are_joined_by_what_ties_them() {
        let on = offered("select * from t_order o join t_user u on |");
        assert_eq!(on[0], "u.id = o.user_id", "{on:?}");
        let on = offered("select * from t_order join t_order_item on |");
        assert_eq!(on[0], "t_order_item.order_id = t_order.id", "{on:?}");
    }

    #[test]
    fn a_condition_begins_with_the_table_one_types() {
        const JOIN: &str = "select * from t_order o join t_user u on ";
        for (typed, first) in [
            ("u|", "u.id = o.user_id"),
            ("o|", "o.user_id = u.id"),
            ("u.|", "id = o.user_id"),
            ("o.|", "user_id = u.id"),
            ("o.us|", "user_id = u.id"),
            // What the other side is equal to.
            ("u.id = |", "o.user_id"),
            ("u.id = o.|", "user_id"),
            ("o.user_id = |", "u.id"),
        ] {
            let found = offered(&format!("{JOIN}{typed}"));
            assert_eq!(found[0], first, "{typed}: {found:?}");
        }
        has(&format!("{JOIN}`o|`"), &["o"], &["o.user_id = u.id"]);
        has(
            &format!("{JOIN}u.id = o.user_id and o.|"),
            &["user_id"],
            &["user_id = u.id"],
        );
        let inner =
            offered("select * from t_user u where exists (select 1 from t_order o where o.user_id = u.|)");
        assert_eq!(inner[0], "id", "{inner:?}");
    }

    #[test]
    fn columns_that_all_tables_have_tie_nothing() {
        let mut structure = shop();
        let tables = [
            ("mall_order", "user_id"),
            ("sys_dict", ""),
            ("sys_menu", "parent_id"),
            ("sys_order_log", "order_no"),
            ("sys_unit", ""),
            ("sys_user", "unit_id"),
            ("sys_user_order", "order_no"),
            ("sys_user_role", "user_id"),
        ];
        let tables = tables.map(|(name, own)| {
            let all = ["!id", own, "create_user_id", "update_user_id", "tenant_id"];
            table(
                name,
                &all.into_iter().filter(|c| !c.is_empty()).collect::<Vec<_>>(),
            )
        });
        structure.tables = HashMap::from([(structure.home.clone(), Arc::from(tables.to_vec()))]);
        let offered = |text: &str| {
            let found = complete(text, text.len(), Kind::Mysql, &structure);
            found.items.into_iter().map(|i| i.insert).collect::<Vec<_>>()
        };
        let tables = offered("select * from sys_user u left join ");
        assert_eq!(
            tables[..3],
            ["sys_unit", "sys_user_role", "mall_order"],
            "{tables:?}"
        );
        let on = offered("select * from sys_user u left join sys_user_role r on ");
        assert_eq!(on[..2], ["r.user_id = u.id", "r.create_user_id = u.id"], "{on:?}");
        assert!(!on.contains(&"r.create_user_id = u.create_user_id".to_owned()));
        // The number of an order is what its tables have in common.
        let tables = offered("select * from sys_user_order o join ");
        assert_eq!(tables[0], "sys_order_log", "{tables:?}");
        // A tree is joined with itself.
        let on = offered("select * from sys_menu m left join sys_menu p on ");
        assert_eq!(on[..2], ["p.id = m.parent_id", "p.parent_id = m.id"], "{on:?}");
    }

    #[test]
    fn statements_begin_on_a_line_of_their_own() {
        has("select * from t_order where sh|", &[], &["show tables"]);
        has("select * from t_order\n  sh|", &["show tables"], &[]);
        has("select * from t_order\nup|", &["update"], &[]);
        has("sh|", &["show tables"], &[]);
        // It is known what this one does.
        let begins = |begins: &str, typed: &str| {
            let nearby = Nearby {
                begins: begins.to_owned(),
                is_alone: true,
                ..Nearby::default()
            };
            let found = complete_near(typed, typed.len(), Kind::Mysql, &shop(), &nearby);
            found.items.into_iter().map(|i| i.insert).collect::<Vec<_>>()
        };
        assert_eq!(begins("SELECT", ""), ["select", "with"]);
        assert_eq!(
            begins("INSERT", ""),
            ["insert into", "replace into", "insert ignore into"]
        );
        assert_eq!(begins("UPDATE", "cr")[0], "create table");
        assert!(
            begins("SELECT", "select * from t_order\nsh")
                .iter()
                .all(|i| i != "show tables")
        );
    }

    #[test]
    fn foreign_keys_know_better_than_names() {
        let mut structure = shop();
        structure.links = Arc::new(vec![Link {
            table: "t_order".to_owned(),
            key: Foreign {
                columns: vec!["order_no".to_owned(), "desc".to_owned()],
                table: "t_order_item".to_owned(),
                to: vec!["goods".to_owned(), "line_no".to_owned()],
                ..Foreign::default()
            },
        }]);
        let text = "select * from t_order_item i join t_order o on ";
        let found = complete(text, text.len(), Kind::Mysql, &structure);
        assert_eq!(
            found.items[0].insert,
            "o.order_no = i.goods and o.`desc` = i.line_no"
        );
        assert_eq!(found.items[1].insert, "o.id = i.order_id");
    }

    #[test]
    fn a_column_with_a_list_of_values_offers_them() {
        has("select * from t_user where level = |", &["'gold'"], &[]);
        has(
            "select * from t_user u where u.level in ('normal', |)",
            &["'gold'"],
            &[],
        );
        assert_eq!(offered("select * from t_user where level = 'go|'"), ["gold"]);
        assert!(offered("select * from t_user where user_name = 'go|'").is_empty());
    }

    #[test]
    fn nothing_disturbs_where_nothing_can_come() {
        assert!(offered("select 1 -- from |").is_empty());
        assert!(offered("select id as | from t_order").is_empty());
        assert!(offered("select * from t_order limit 1|").is_empty());
        assert!(offered("select * from t_order where id = :i|").is_empty());
        assert_eq!(offered("select * from t_order left |")[0], "join");
        assert!(offered("|").contains(&"select".to_owned()));
        assert!(offered("select 1;\n|").contains(&"update".to_owned()));
    }

    #[test]
    fn a_schema_that_is_not_known_yet_is_asked_for() {
        let text = "select * from later.";
        let found = complete(text, text.len(), Kind::Mysql, &shop());
        assert_eq!(found.missing, ["later"]);
        let text = "select  from later.x";
        assert_eq!(complete(text, 7, Kind::Mysql, &shop()).missing, ["later"]);
    }

    #[test]
    fn names_keep_the_letters_one_types() {
        let structure = Structure {
            home: "APP".to_owned(),
            schemas: vec!["APP".to_owned()],
            tables: HashMap::from([(
                "APP".to_owned(),
                Arc::new(vec![table("T_USER", &["!ID", "USER_NAME", "nickName", "LEVEL"])]),
            )]),
            ..Structure::default()
        };
        let of = |text: &str| -> Vec<String> {
            let found = complete(text, text.len(), Kind::Dameng, &structure);
            found.items.into_iter().map(|i| i.insert).collect()
        };
        assert_eq!(of("select * from t_us"), ["t_user"]);
        assert_eq!(of("SELECT * FROM T_US"), ["T_USER"]);
        let columns = of("select * from t_user where t_user.");
        assert_eq!(columns, ["id", "user_name", "\"nickName\"", "\"LEVEL\""]);
    }
}
