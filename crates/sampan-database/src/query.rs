//! What a statement is made of: the queries in it, the tables they read, what
//! those are called there, and which columns they have.

use crate::kind::Kind;
use crate::sql::{self, Sort, Token};
use crate::structure::{Column, Structure, Table};
use crate::words::{self, parts};
use std::cell::RefCell;
use std::ops::Range;

/// Something rows come from: a table, or a query within the query.
#[derive(Debug, Clone, Default)]
pub(crate) struct Source {
    /// What it is called here.
    pub(crate) name: String,
    pub(crate) has_alias: bool,
    pub(crate) schema: Option<String>,
    /// The table, unless it is a query.
    pub(crate) table: Option<String>,
    pub(crate) columns: Vec<Column>,
}

pub(crate) struct Reader<'a> {
    pub(crate) text: &'a str,
    pub(crate) tokens: &'a [Token],
    pub(crate) depths: Vec<u32>,
    pub(crate) kind: Kind,
    pub(crate) structure: &'a Structure,
    pub(crate) missing: RefCell<Vec<String>>,
    /// The queries that have a name: `WITH name AS (…)`.
    pub(crate) named: Vec<Source>,
}

/// Words that begin a clause.
const CLAUSES: &str = "SELECT FROM JOIN ON USING WHERE GROUP ORDER HAVING SET VALUES INTO UPDATE LIMIT OFFSET RETURNING WINDOW FETCH CONNECT WITH WHEN CALL";
const SETS: &str = "UNION INTERSECT EXCEPT MINUS";
/// Words that are values although they cannot be names.
const VALUES: &str = "DEFAULT";

impl<'a> Reader<'a> {
    pub(crate) fn new(text: &'a str, tokens: &'a [Token], kind: Kind, structure: &'a Structure) -> Self {
        let mut reader = Reader {
            text,
            depths: sql::depths(text, tokens),
            tokens,
            kind,
            structure,
            missing: RefCell::new(Vec::new()),
            named: Vec::new(),
        };
        for i in 0..tokens.len() {
            if reader.is(i, "WITH") && (i == 0 || reader.sign(i - 1, "(")) {
                reader.read_named(i + 1);
            }
        }
        reader
    }

    /// Whether a token is one of these words.
    pub(crate) fn is(&self, i: usize, words: &str) -> bool {
        self.tokens
            .get(i)
            .is_some_and(|t| words.split(' ').any(|w| t.is(self.text, w)))
    }

    pub(crate) fn sign(&self, i: usize, sign: &str) -> bool {
        self.tokens.get(i).is_some_and(|t| t.is_sign(self.text, sign))
    }

    /// Where the parenthesis that opens here is closed, or the end.
    pub(crate) fn close(&self, open: usize) -> usize {
        (open + 1..self.tokens.len())
            .find(|i| self.depths[*i] == self.depths[open] && self.sign(*i, ")"))
            .unwrap_or(self.tokens.len())
    }

    /// Whether a token is a name, not a word of the language.
    pub(crate) fn is_name(&self, i: usize) -> bool {
        self.tokens.get(i).is_some_and(|t| match t.sort {
            Sort::Name => true,
            Sort::Word => !words::is_joint(t.of(self.text)),
            _ => false,
        })
    }

    /// A name with the ones in front of it, and where it ends.
    pub(crate) fn path(&self, mut i: usize) -> (Vec<String>, usize) {
        let mut names = Vec::new();
        // After a dot, every word is a name.
        while self.is_name(i)
            || !names.is_empty() && matches!(self.tokens.get(i), Some(t) if t.sort == Sort::Word)
        {
            names.push(self.tokens[i].name(self.text));
            if !self.sign(i + 1, ".") {
                return (names, i + 1);
            }
            i += 2;
        }
        (names, i)
    }

    // ---- what there is to choose from --------------------------------------

    fn read_named(&mut self, mut i: usize) {
        if self.is(i, "RECURSIVE") {
            i += 1;
        }
        while self.is_name(i) {
            let name = self.tokens[i].name(self.text);
            i += 1;
            let mut columns = Vec::new();
            if self.sign(i, "(") {
                let close = self.close(i);
                columns = (i + 1..close)
                    .filter(|c| self.is_name(*c))
                    .map(|c| nameless(self.tokens[c].name(self.text)))
                    .collect();
                i = close + 1;
            }
            while self.is(i, "AS NOT MATERIALIZED") {
                i += 1;
            }
            if !self.sign(i, "(") {
                break;
            }
            let close = self.close(i);
            if columns.is_empty() {
                columns = self.outputs(i + 1..close, 0);
            }
            self.named.push(Source {
                name,
                columns,
                ..Source::default()
            });
            i = close + 1;
            if !self.sign(i, ",") {
                break;
            }
            i += 1;
        }
    }

    /// The queries around a token, from the inside to the outside. Each is only
    /// the part between `UNION` and the like.
    pub(crate) fn blocks(&self, at: usize) -> Vec<Range<usize>> {
        let mut blocks = Vec::new();
        let mut depth = 0;
        for i in (0..at).rev() {
            if self.sign(i, ")") {
                depth += 1;
            } else if self.sign(i, "(") {
                if depth > 0 {
                    depth -= 1;
                } else if self.is(i + 1, "SELECT WITH VALUES") {
                    blocks.push(i + 1..self.close(i));
                }
            }
        }
        blocks.push(0..self.tokens.len());
        for block in &mut blocks {
            let depth = self.depths.get(block.start).copied().unwrap_or(0);
            let is_border = |i: &usize| self.depths[*i] == depth && self.is(*i, SETS);
            let start = (block.start..at).rev().find(is_border);
            let end = (at..block.end).find(is_border);
            *block = start.map_or(block.start, |i| i + 1)..end.unwrap_or(block.end);
            while self.is(block.start, "ALL DISTINCT") && block.start < at {
                block.start += 1;
            }
            self.keep_apart(at, block);
        }
        blocks
    }

    /// `INSERT INTO a (…) SELECT … FROM b ON DUPLICATE KEY UPDATE …` has a query
    /// that knows nothing about `a`. What comes behind it knows both.
    fn keep_apart(&self, at: usize, block: &mut Range<usize>) {
        let depth = self.depths.get(block.start).copied().unwrap_or(0);
        let find = |range: Range<usize>, is_it: &dyn Fn(usize) -> bool| {
            let mut range = range.filter(|i| self.depths[*i] == depth);
            range.find(|i| is_it(*i))
        };
        let Some(target) = find(block.clone(), &|i| self.is(i, "INTO TABLE VIEW SELECT")) else {
            return;
        };
        if self.is(target, "SELECT") {
            return;
        }
        let Some(query) = find(target..block.end, &|i| self.is(i, "SELECT")) else {
            return;
        };
        let is_end = |i: usize| self.is(i, "ON") && self.is(i + 1, "DUPLICATE CONFLICT");
        let end = find(query..block.end, &is_end).unwrap_or(block.end);
        if at < query {
            block.end = query;
        } else if at < end || end == block.end {
            *block = query..end;
        }
    }

    /// What the rows of a query come from.
    pub(crate) fn sources(&self, block: &Range<usize>, level: u32) -> Vec<Source> {
        let mut found = Vec::new();
        let Some(&depth) = self.depths.get(block.start) else {
            return found;
        };
        let (mut i, mut is_from) = (block.start, false);
        while i < block.end {
            if self.depths[i] != depth {
                i += 1;
                continue;
            }
            let before = |words: &str| i > block.start && self.is(i - 1, words);
            let is_target = self.is(i, "INTO TABLE ON");
            let is_source = if self.is(i, "FROM") {
                is_from = true;
                true
            } else if self.is(i, "UPDATE") {
                !before("FOR KEY DO ON")
            } else if self.is(i, "USING") {
                !self.sign(i + 1, "(")
            } else if self.is(i, "JOIN STRAIGHT_JOIN INTO APPLY") {
                true
            } else if self.is(i, "ON") {
                // `CREATE INDEX name ON table`
                self.is(block.start, "CREATE")
            } else if self.is(i, "TABLE") {
                i <= block.start + 1
            } else {
                if self.is(i, CLAUSES) {
                    is_from = false;
                }
                is_from && self.sign(i, ",")
            };
            i += 1;
            if is_source {
                i = self
                    .read_source(i, block.end, level, is_target, &mut found)
                    .max(i);
            }
        }
        found
    }

    /// Reads a table or a query with its alias. Behind the name of a target,
    /// there can be a list of its columns: `INTO t (id, name)`.
    fn read_source(
        &self,
        mut i: usize,
        end: usize,
        level: u32,
        is_target: bool,
        found: &mut Vec<Source>,
    ) -> usize {
        const BETWEEN: &str = "LATERAL ONLY TABLE IF NOT EXISTS IGNORE LOW_PRIORITY";
        while self.is(i, BETWEEN) {
            i += 1;
        }
        let mut source;
        if self.sign(i, "(") {
            let close = self.close(i).min(end);
            if !self.is(i + 1, "SELECT WITH VALUES") {
                if level < 8 {
                    let inner = i + 1..close;
                    if !self.sign(i + 1, "(") && self.is_name(i + 1) {
                        self.read_source(i + 1, close, level + 1, false, found);
                    }
                    found.extend(self.sources(&inner, level + 1));
                }
                return close + 1;
            }
            source = Source {
                columns: self.outputs(i + 1..close, level + 1),
                ..Source::default()
            };
            i = close + 1;
        } else {
            let (mut names, after) = self.path(i);
            i = after;
            let Some(name) = names.pop().filter(|_| after <= end) else {
                return i;
            };
            source = self.table(names.pop(), name);
            // A function that returns rows.
            if self.sign(i, "(") && !is_target {
                i = self.close(i) + 1;
                source.table = None;
            }
        }
        let has_as = self.is(i, "AS");
        if i + usize::from(has_as) < end && self.is_name(i + usize::from(has_as)) {
            i += usize::from(has_as);
            source.name = self.tokens[i].name(self.text);
            source.has_alias = true;
            i += 1;
        }
        if !source.name.is_empty() {
            found.push(source);
        }
        i
    }

    pub(crate) fn table(&self, schema: Option<String>, name: String) -> Source {
        if schema.is_none()
            && let Some(named) = self.named.iter().rfind(|n| n.name.eq_ignore_ascii_case(&name))
        {
            return named.clone();
        }
        if let Some(schema) = &schema {
            self.want(schema);
        }
        let known = self.structure.table(schema.as_deref(), &name);
        Source {
            columns: known.map(|t| t.columns.clone()).unwrap_or_default(),
            table: Some(known.map_or_else(|| name.clone(), |t| t.name.clone())),
            name,
            schema,
            has_alias: false,
        }
    }

    /// Remembers that the tables of a schema would be good to know.
    pub(crate) fn want(&self, schema: &str) {
        if let Some(schema) = self.structure.schema(schema)
            && !self.structure.tables.contains_key(schema)
        {
            self.missing.borrow_mut().push(schema.to_owned());
        }
    }

    /// The columns that a query returns, as far as they have names.
    pub(crate) fn outputs(&self, block: Range<usize>, level: u32) -> Vec<Column> {
        let depth = self.depths.get(block.start).copied().unwrap_or(0);
        let on_top = |i: &usize| self.depths[*i] == depth;
        let mut all = block.clone().filter(on_top);
        let Some(select) = all.find(|i| self.is(*i, "SELECT")).filter(|_| level < 8) else {
            return Vec::new();
        };
        // The first of several queries gives the names.
        let end = (select..block.end)
            .filter(on_top)
            .find(|i| self.is(*i, SETS))
            .unwrap_or(block.end);
        let from = (select..end).filter(on_top).find(|i| self.is(*i, "FROM"));
        let sources = self.sources(&(select..end), level + 1);
        let of_source = |name: &str| sources.iter().find(|s| s.name.eq_ignore_ascii_case(name));
        let mut first = select + 1;
        while self.is(first, "DISTINCT ALL") {
            first += 1;
        }
        let stop = from.unwrap_or(end);
        let mut borders: Vec<usize> = (first..stop)
            .filter(|i| on_top(i) && self.sign(*i, ","))
            .collect();
        borders.push(stop);
        let starts = std::iter::once(first).chain(borders.iter().map(|b| b + 1));
        let mut out = Vec::new();
        for item in starts.zip(&borders).map(|(start, end)| start..*end) {
            let Some(last) = item.end.checked_sub(1).filter(|_| !item.is_empty()) else {
                continue;
            };
            let after_dot = item.len() >= 3 && self.sign(last - 1, ".");
            if self.sign(last, "*") {
                if item.len() == 1 {
                    out.extend(sources.iter().flat_map(|s| s.columns.iter().cloned()));
                } else if after_dot {
                    let source = of_source(&self.tokens[last - 2].name(self.text));
                    out.extend(source.iter().flat_map(|s| s.columns.iter().cloned()));
                }
                continue;
            }
            if !after_dot && !self.is_name(last) {
                continue;
            }
            let label = self.tokens[last].name(self.text);
            // `o.id AS order_id` is still the same column.
            let is_renamed = item.len() >= 2 && !after_dot;
            let end = if is_renamed && self.is(last - 1, "AS") {
                last - 1
            } else if is_renamed {
                last
            } else {
                item.end
            };
            let known = match end - item.start {
                1 if self.is_name(item.start) => {
                    let name = self.tokens[item.start].name(self.text);
                    sources.iter().find_map(|s| find(&s.columns, &name))
                }
                3 if self.sign(item.start + 1, ".") => {
                    let name = self.tokens[end - 1].name(self.text);
                    let source = of_source(&self.tokens[item.start].name(self.text));
                    source.and_then(|s| find(&s.columns, &name))
                }
                _ => None,
            };
            out.push(match known {
                Some(column) => Column {
                    name: if is_renamed { label } else { column.name.clone() },
                    // In the result it is a column like any other.
                    key: false,
                    ..column.clone()
                },
                None => nameless(label),
            });
        }
        out
    }

    // ---- where one is ------------------------------------------------------

    /// The last word before a token that begins a clause of the same query.
    pub(crate) fn clause(&self, at: usize, block: &Range<usize>) -> Option<usize> {
        let depth = self.depths.get(block.start).copied().unwrap_or(0);
        (block.start..at)
            .rev()
            .find(|i| self.depths[*i] == depth && self.is(*i, CLAUSES))
    }

    /// The parenthesis around a token that is no query of its own.
    pub(crate) fn open(&self, at: usize, block: &Range<usize>) -> Option<usize> {
        let mut depth = 0;
        for i in (block.start..at).rev() {
            if self.sign(i, ")") {
                depth += 1;
            } else if self.sign(i, "(") {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
        }
        None
    }

    /// Whether a value ends with this token, so that only an operator can follow.
    pub(crate) fn ends_value(&self, i: usize) -> bool {
        let token = &self.tokens[i];
        match token.sort {
            Sort::Name | Sort::Text | Sort::Number | Sort::Parameter => true,
            Sort::Word => {
                let after_dot = i > 0 && self.sign(i - 1, ".");
                // `ORDER BY name DESC`
                let is_direction = i > 0 && self.is(i, "ASC DESC");
                after_dot || is_direction || self.is(i, VALUES) || !words::is_joint(token.of(self.text))
            }
            Sort::Sign if token.is_sign(self.text, ")") => true,
            // `SELECT *` and `t.*`, and not `a * b`.
            Sort::Sign if token.is_sign(self.text, "*") => {
                i == 0
                    || self.sign(i - 1, ".")
                    || self.sign(i - 1, "(")
                    || self.sign(i - 1, ",")
                    || self.is(i - 1, "SELECT DISTINCT ALL")
            }
            _ => false,
        }
    }
}

fn nameless(name: String) -> Column {
    Column {
        name,
        nullable: true,
        ..Column::default()
    }
}

pub(crate) fn find<'c>(columns: &'c [Column], name: &str) -> Option<&'c Column> {
    let exact = columns.iter().find(|c| c.name == name);
    exact.or_else(|| columns.iter().find(|c| c.name.eq_ignore_ascii_case(name)))
}

// ---- what belongs together -------------------------------------------------

pub(crate) fn as_source(table: &Table) -> Source {
    Source {
        name: table.name.clone(),
        table: Some(table.name.clone()),
        columns: table.columns.clone(),
        ..Source::default()
    }
}

/// Why two columns belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Bond {
    /// `create_user_id` and the key of `user`, which every table can have, or
    /// the same name in both.
    Loose,
    /// `user_id` and the key of `user`.
    Named,
    /// A foreign key.
    Sure,
}

/// Columns of two tables that have the same values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tie {
    pub(crate) a: Vec<String>,
    pub(crate) b: Vec<String>,
    pub(crate) bond: Bond,
}

/// How two tables belong together, the best first. Many databases have no
/// foreign keys at all, but they have their ways to name columns.
pub(crate) fn ties(structure: &Structure, a: &Source, b: &Source) -> Vec<Tie> {
    let mut found: Vec<Tie> = Vec::new();
    let (Some(table_a), Some(table_b)) = (&a.table, &b.table) else {
        return found;
    };
    for link in structure.links.iter() {
        let leads = |from: &str, to: &str| link.table == from && link.key.table == to;
        let (here, there) = (link.key.columns.clone(), link.key.to.clone());
        if leads(table_a, table_b) {
            found.push(Tie {
                a: here,
                b: there,
                bond: Bond::Sure,
            });
        } else if leads(table_b, table_a) {
            found.push(Tie {
                a: there,
                b: here,
                bond: Bond::Sure,
            });
        }
    }
    let mut guess = |x: &Column, y: &Column, bond: Bond| {
        if !found
            .iter()
            .any(|t| t.a.contains(&x.name) && t.b.contains(&y.name))
        {
            found.push(Tie {
                a: vec![x.name.clone()],
                b: vec![y.name.clone()],
                bond,
            });
        }
    };
    let key = |s: &Source| {
        let mut keys = s.columns.iter().filter(|c| c.key);
        let key = keys.next().cloned();
        key.filter(|_| keys.next().is_none())
    };
    if let Some(key) = key(b) {
        for column in &a.columns {
            if let Some(bond) = leads_to(&column.name, table_b, &key.name) {
                guess(column, &key, bond);
            }
        }
    }
    if let Some(key) = key(a) {
        for column in &b.columns {
            if let Some(bond) = leads_to(&column.name, table_a, &key.name) {
                guess(&key, column, bond);
            }
        }
    }
    if table_a == table_b {
        let key = key(a);
        for (key, column) in key.iter().flat_map(|key| a.columns.iter().map(move |c| (key, c))) {
            if leads_up(&column.name, &key.name) {
                guess(column, key, Bond::Named);
                guess(key, column, Bond::Named);
            }
        }
        return found;
    }
    for column in &a.columns {
        let name = column.name.to_lowercase();
        let is_pointer = ["id", "no", "code", "_key"].iter().any(|end| name.ends_with(end));
        let Some(same) = b.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&name)) else {
            continue;
        };
        let words = parts(&name);
        let Some((_, stem)) = words.split_last().filter(|_| is_pointer && name.len() > 4) else {
            continue;
        };
        // Who has written two rows does not tie them.
        if stem
            .first()
            .is_some_and(|first| IN_ALL_TABLES.contains(&first.as_str()))
        {
            continue;
        }
        // `order_no` of `t_order` is also in the tables for its details.
        let is_own = |table: &str| names(stem, &parts(table)) == Some(Bond::Named);
        let is_about_one = is_own(table_a) || is_own(table_b);
        guess(column, same, if is_about_one { Bond::Named } else { Bond::Loose });
    }
    found.sort_by_key(|tie| std::cmp::Reverse(tie.bond));
    found
}

/// Columns that begin like this say who has written a row, or whom it belongs to.
const IN_ALL_TABLES: [&str; 14] = [
    "create", "created", "creator", "update", "updated", "updater", "modify", "modified", "modifier",
    "delete", "deleted", "operator", "last", "tenant",
];

/// Whether the words of a name stand for a table, and whether there are others
/// in front of them. Tables often have a prefix: `t_user`, `sys_user`. Columns
/// may have one too: `create_user_id`.
fn names(words: &[String], table: &[String]) -> Option<Bond> {
    let is_same =
        |a: &str, b: &str| a == b || a.strip_suffix('s') == Some(b) || b.strip_suffix('s') == Some(a);
    let without_prefix = table.get(1..).filter(|rest| !rest.is_empty());
    let all = [Some(table), without_prefix];
    let bonds = all.into_iter().flatten().filter_map(|table| {
        let start = words.len().checked_sub(table.len())?;
        let fits = words[start..].iter().zip(table).all(|(a, b)| is_same(a, b));
        let bond = if start == 0 { Bond::Named } else { Bond::Loose };
        fits.then_some(bond)
    });
    bonds.max()
}

/// Whether a column such as `user_id` points to `id` of `t_user`.
fn leads_to(column: &str, table: &str, key: &str) -> Option<Bond> {
    let (column, table, key) = (parts(column), parts(table), parts(key));
    // `user_id` in `t_user` itself is the key. Then both have the same name.
    let stem = column.strip_suffix(&key[..]).filter(|s| !s.is_empty())?;
    names(stem, &table)
}

/// Whether a column such as `parent_id` points to another row of its own table.
fn leads_up(column: &str, key: &str) -> bool {
    let (column, key) = (parts(column), parts(key));
    let is_above = |word: &String| matches!(word.as_str(), "parent" | "p" | "super" | "superior");
    column == ["pid"]
        || column.len() > 1 && column.first().is_some_and(is_above) && column.last() == key.last()
}

// ---- what a name means -----------------------------------------------------

/// What a name stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meaning {
    pub at: Range<usize>,
    pub schema: String,
    pub table: String,
    pub column: Option<String>,
}

/// The table or column that the name at the cursor stands for.
pub fn meaning(text: &str, offset: usize, kind: Kind, structure: &Structure) -> Option<Meaning> {
    let statements = sql::statements(text, kind);
    let statement = statements
        .iter()
        .find(|s| s.at.start <= offset && offset <= s.at.end)?;
    let tokens = &statement.tokens;
    let i = tokens.iter().position(|t| {
        t.at.start <= offset && offset <= t.at.end && matches!(t.sort, Sort::Word | Sort::Name)
    })?;
    let reader = Reader::new(text, tokens, kind, structure);
    let after_dot = i >= 2 && reader.sign(i - 1, ".");
    if !after_dot && !reader.is_name(i) {
        return None;
    }
    let name = tokens[i].name(text);
    let of = |table: &Table, schema: &str, column: Option<&Column>| Meaning {
        at: tokens[i].at.clone(),
        schema: schema.to_owned(),
        table: table.name.clone(),
        column: column.map(|c| c.name.clone()),
    };
    let blocks = reader.blocks(i);
    let sources: Vec<Source> = blocks.iter().flat_map(|b| reader.sources(b, 0)).collect();
    let known = |source: &Source| -> Option<(&Table, String)> {
        let schema = source.schema.as_deref().and_then(|s| structure.schema(s));
        let table = structure.table(schema, source.table.as_deref()?)?;
        Some((table, schema.unwrap_or(&structure.home).to_owned()))
    };
    let in_source = |source: &Source| {
        let (table, schema) = known(source)?;
        Some(of(table, &schema, Some(table.column(&name)?)))
    };
    if after_dot {
        let owner = tokens[i - 2].name(text);
        if let Some(source) = sources.iter().find(|s| s.name.eq_ignore_ascii_case(&owner)) {
            return in_source(source);
        }
        let schema = structure.schema(&owner)?;
        return structure.table(Some(schema), &name).map(|t| of(t, schema, None));
    }
    // A name in front of a dot is an alias, a table or a schema.
    let called = sources.iter().find(|s| s.name.eq_ignore_ascii_case(&name));
    if let Some(source) = called {
        let (table, schema) = known(source)?;
        return Some(of(table, &schema, None));
    }
    let by_name = sources
        .iter()
        .filter_map(known)
        .find(|(t, _)| t.name.eq_ignore_ascii_case(&name));
    if let Some((table, schema)) = by_name {
        return Some(of(table, &schema, None));
    }
    if reader.sign(i + 1, ".") {
        return None;
    }
    sources.iter().find_map(in_source)
}

/// The schema and the table whose rows a query returns just as they are, so
/// that they could also be changed there.
pub fn only_table(
    text: &str,
    statement: &sql::Statement,
    kind: Kind,
    structure: &Structure,
) -> Option<(String, String)> {
    let reader = Reader::new(text, &statement.tokens, kind, structure);
    if !reader.is(0, "SELECT") {
        return None;
    }
    let mixes = |i: usize| {
        reader.depths[i] == 0
            && (reader.is(i, "GROUP DISTINCT UNIQUE HAVING JOIN INTO CONNECT") || reader.is(i, SETS))
    };
    if (0..reader.tokens.len()).any(mixes) {
        return None;
    }
    let mut sources = reader.sources(&(0..reader.tokens.len()), 0);
    let source = sources.pop().filter(|_| sources.is_empty())?;
    let name = source.table?;
    if source.schema.is_none() && reader.named.iter().any(|n| n.name.eq_ignore_ascii_case(&name)) {
        return None;
    }
    let schema = match &source.schema {
        Some(schema) => structure.schema(schema)?,
        None => &structure.home,
    };
    let table = structure.table(Some(schema), &name)?;
    (table.kind == crate::structure::TableKind::Table).then(|| (schema.to_owned(), table.name.clone()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    pub(crate) fn table(name: &str, columns: &[&str]) -> Table {
        let column = |text: &&str| {
            let (name, type_name) = text.split_once(' ').unwrap_or((text, "int"));
            Column {
                name: name.trim_start_matches('!').to_owned(),
                key: name.starts_with('!'),
                type_name: type_name.to_owned(),
                ..Column::default()
            }
        };
        Table {
            name: name.to_owned(),
            columns: columns.iter().map(column).collect(),
            ..Table::default()
        }
    }

    /// Three tables and another schema.
    pub(crate) fn shop() -> Structure {
        let tables = vec![
            table("t_order", &["!id", "order_no", "user_id", "amount", "desc"]),
            table("t_order_item", &["!order_id", "!line_no", "goods"]),
            table(
                "t_user",
                &["!id", "user_name", "level enum('normal','gold')", "created_at"],
            ),
        ];
        let archive = vec![table("old_order", &["!id", "closed_at"])];
        Structure {
            home: "shop".to_owned(),
            schemas: ["shop", "archive", "later", "mysql"].map(str::to_owned).to_vec(),
            tables: HashMap::from([
                ("shop".to_owned(), Arc::new(tables)),
                ("archive".to_owned(), Arc::new(archive)),
            ]),
            ..Structure::default()
        }
    }

    #[test]
    fn names_lead_to_tables_and_columns() {
        let at = |text: &str| {
            let offset = text.find('|').unwrap();
            let text = text.replacen('|', "", 1);
            let found = meaning(&text, offset, Kind::Mysql, &shop())?;
            Some(format!(
                "{}.{}.{}",
                found.schema,
                found.table,
                found.column.unwrap_or_default()
            ))
        };
        assert_eq!(at("select * from t_us|er").as_deref(), Some("shop.t_user."));
        assert_eq!(at("select |u.id from t_user u").as_deref(), Some("shop.t_user."));
        assert_eq!(
            at("select u.i|d from t_user u").as_deref(),
            Some("shop.t_user.id")
        );
        assert_eq!(
            at("select amou|nt from t_user u join t_order o on 1 = 1").as_deref(),
            Some("shop.t_order.amount")
        );
        assert_eq!(
            at("select * from archive.old_o|rder").as_deref(),
            Some("archive.old_order.")
        );
        assert_eq!(at("sel|ect 1 from t_user"), None);
        assert_eq!(at("select nothing_li|ke from t_user"), None);
    }

    #[test]
    fn rows_that_are_written_have_their_own_table() {
        let of = |text: &str| {
            let at = text.find('|').unwrap();
            let text = text.replacen('|', "", 1);
            let found = meaning(&text, at, Kind::Mysql, &shop())?;
            Some(format!("{}.{}", found.table, found.column.unwrap_or_default()))
        };
        let is = |text: &str, expected: &str| assert_eq!(of(text).as_deref(), Some(expected), "{text}");
        is(
            "INSERT INTO t_order (id, us|er_id) VALUES (1, 2)",
            "t_order.user_id",
        );
        is("INSERT INTO t_or|der (id, user_id) VALUES (1, 2)", "t_order.");
        is("CREATE INDEX ix ON t_order (us|er_id)", "t_order.user_id");
        // The query in it reads from another one.
        let copy = "INSERT INTO t_order (id, user_id) SELECT id, id FROM t_user";
        is(&copy.replace("(id,", "(i|d,"), "t_order.id");
        is(&copy.replace("SELECT id", "SELECT i|d"), "t_user.id");
        is(&format!("{copy} WHERE user_na|me = 'a'"), "t_user.user_name");
        is(
            &format!("{copy} ON DUPLICATE KEY UPDATE us|er_id = 1"),
            "t_order.user_id",
        );
        is("REPLACE INTO t_order SELECT i|d FROM t_user", "t_user.id");
        is("CREATE TABLE copy AS SELECT lev|el FROM t_user", "t_user.level");
    }

    #[test]
    fn rows_of_one_table_can_be_told_from_mixed_ones() {
        let only = |text: &str| {
            let all = sql::statements(text, Kind::Mysql);
            only_table(text, &all[0], Kind::Mysql, &shop()).map(|(schema, table)| format!("{schema}.{table}"))
        };
        assert_eq!(
            only("select * from t_user where id in (select user_id from t_order group by 1)").as_deref(),
            Some("shop.t_user")
        );
        assert_eq!(
            only("SELECT id, user_name FROM shop.T_USER u ORDER BY 1 LIMIT 5").as_deref(),
            Some("shop.t_user")
        );
        assert_eq!(
            only("select * from archive.old_order").as_deref(),
            Some("archive.old_order")
        );
        for mixed in [
            "select * from t_user u join t_order o on o.user_id = u.id",
            "select * from t_user, t_order",
            "select level, count(*) from t_user group by level",
            "select distinct level from t_user",
            "select * from (select * from t_user) x",
            "select id from t_user union select id from t_order",
            "with t_user as (select 1 id) select * from t_user",
            "select * from absent",
            "select 1",
            "update t_user set level = 1",
        ] {
            assert_eq!(only(mixed), None, "{mixed}");
        }
    }

    #[test]
    fn a_column_names_the_table_it_leads_to() {
        let (loose, named) = (Some(Bond::Loose), Some(Bond::Named));
        assert_eq!(leads_to("create_user_id", "sys_user", "id"), loose);
        assert_eq!(leads_to("userId", "users", "id"), named);
        assert_eq!(leads_to("sys_user_id", "sys_user", "id"), named);
        assert_eq!(leads_to("order_item_id", "t_order_item", "id"), named);
        assert_eq!(leads_to("order_id", "t_user", "id"), None);
        assert_eq!(leads_to("id", "t_user", "id"), None);
        assert_eq!(leads_to("item_id", "t_order_item_log", "id"), None);
    }
}
