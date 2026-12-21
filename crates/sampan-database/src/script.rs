//! What the SQL scripts of a project say about its tables. Most projects come
//! with one that makes them all, so there is something to choose from in a
//! statement before anybody has connected to a database.
//!
//! The statements are not run in their order. A script may stand alone, or be
//! one of many that each change a little, and nobody knows which of them have
//! been run. So first come all tables that are made, then all changes, and what
//! two scripts say about the same table is put together.

use crate::kind::Kind;
use crate::query::Reader;
use crate::rows::{Sense, types};
use crate::sql::{self, Sort, Token};
use crate::structure::{Column, Foreign, Link, Structure, Table, TableKind};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

/// Where something is written: the number of the script, and the name in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub script: usize,
    pub at: Range<usize>,
}

/// A table, and where it comes from.
#[derive(Debug, Clone)]
struct Made {
    table: Table,
    at: Place,
    /// Those of its columns, in their order.
    columns: Vec<Place>,
}

/// The tables that the scripts of a project make.
#[derive(Debug, Clone, Default)]
pub struct Scripts {
    made: Vec<Made>,
    links: Vec<Link>,
}

/// A statement that has to wait until all tables are there.
struct Later<'t> {
    script: usize,
    text: &'t str,
    kind: Kind,
    tokens: Vec<Token>,
}

/// What a line has to begin with so that the statement in it matters. The rest
/// of a dump can be very long.
const WORDS: [&str; 3] = ["create", "alter", "comment"];

/// Words that end the type of a column.
const ENDS: &str = "NOT NULL DEFAULT PRIMARY UNIQUE COMMENT AUTO_INCREMENT AUTOINCREMENT COLLATE CHARACTER CHARSET \
                    GENERATED REFERENCES CHECK ON IDENTITY CONSTRAINT KEY AS VISIBLE INVISIBLE STORED VIRTUAL PERSISTED \
                    ENABLE DISABLE AFTER FIRST ENCODE CODEC TTL COLUMN_FORMAT STORAGE SPARSE ROWGUIDCOL USING SRID IS";

impl Scripts {
    /// Reads scripts, the ones that matter most first.
    pub fn read(scripts: &[(&str, Kind)]) -> Self {
        let mut all = Scripts::default();
        let mut later: Vec<Later> = Vec::new();
        let nothing = Structure::default();
        for (script, (text, kind)) in scripts.iter().copied().enumerate() {
            let kind = dialect(text, kind);
            for tokens in wanted(text, kind) {
                let reader = Reader::new(text, &tokens, kind, &nothing);
                if !(reader.is(0, "CREATE") && all.create(script, &reader)) {
                    later.push(Later {
                        script,
                        text,
                        kind,
                        tokens,
                    });
                }
            }
        }
        for one in later.iter().filter(|l| !l.tokens[0].is(l.text, "CREATE")) {
            let reader = Reader::new(one.text, &one.tokens, one.kind, &nothing);
            if reader.is(0, "ALTER") {
                all.alter(one.script, &reader);
            } else {
                all.comment(&reader);
            }
        }
        // What a view returns depends on the tables, and on the views before it.
        let mut structure = all.structure();
        for one in later.iter().filter(|l| l.tokens[0].is(l.text, "CREATE")) {
            let count = all.made.len();
            let reader = Reader::new(one.text, &one.tokens, one.kind, &structure);
            all.create_from_query(one.script, &reader);
            if let Some(new) = all.made.get(count)
                && let Some(tables) = structure.tables.get_mut("")
            {
                Arc::make_mut(tables).push(new.table.clone());
            }
        }
        all.close_links();
        all
    }

    pub fn is_empty(&self) -> bool {
        self.made.is_empty()
    }

    pub fn len(&self) -> usize {
        self.made.len()
    }

    /// The numbers of the scripts that say something about a table.
    pub fn used(&self) -> BTreeSet<usize> {
        let places = self.made.iter().flat_map(|m| m.columns.iter().chain([&m.at]));
        places.map(|p| p.script).collect()
    }

    /// The tables as they would be in a database that has no schemas.
    pub fn structure(&self) -> Structure {
        let mut tables: Vec<Table> = self.made.iter().map(|m| m.table.clone()).collect();
        tables.sort_by_key(|t| t.name.to_lowercase());
        Structure {
            tables: HashMap::from([(String::new(), Arc::new(tables))]),
            links: Arc::new(self.links.clone()),
            ..Structure::default()
        }
    }

    /// Where a table or one of its columns is written.
    pub fn place(&self, table: &str, column: Option<&str>) -> Option<&Place> {
        let made = &self.made[self.find(table)?];
        let Some(column) = column else {
            return Some(&made.at);
        };
        let columns = &made.table.columns;
        let i = columns.iter().position(|c| c.name.eq_ignore_ascii_case(column))?;
        made.columns.get(i)
    }

    fn find(&self, name: &str) -> Option<usize> {
        let exact = self.made.iter().position(|m| m.table.name == name);
        exact.or_else(|| {
            let is_same = |m: &Made| m.table.name.eq_ignore_ascii_case(name);
            self.made.iter().position(is_same)
        })
    }

    /// Adds a table, or what one that is there already does not have yet.
    fn add(&mut self, made: Made) {
        let Some(i) = self.find(&made.table.name) else {
            return self.made.push(made);
        };
        let known = &mut self.made[i];
        if known.table.comment.is_empty() {
            known.table.comment = made.table.comment;
        }
        for (column, at) in made.table.columns.into_iter().zip(made.columns) {
            if known.table.column(&column.name).is_none() {
                known.table.columns.push(column);
                known.columns.push(at);
            }
        }
    }

    // ---- CREATE ------------------------------------------------------------

    /// Whether it is done. Views and the like have to wait.
    fn create(&mut self, script: usize, r: &Reader) -> bool {
        let Some((is_view, name_at, after)) = created(r) else {
            return true;
        };
        if is_view || !r.sign(after, "(") || r.is(after + 1, "SELECT WITH") {
            return false;
        }
        let close = r.close(after);
        let name = r.tokens[name_at].name(r.text);
        let mut made = Made {
            table: Table {
                name: name.clone(),
                ..Table::default()
            },
            at: Place {
                script,
                at: r.tokens[name_at].at.clone(),
            },
            columns: Vec::new(),
        };
        let mut keys = Vec::new();
        for item in items(r, after + 1..close) {
            match definition(r, &item) {
                Definition::Column(column, links) => {
                    if made.table.column(&column.name).is_none() {
                        made.columns.push(Place {
                            script,
                            at: r.tokens[item.start].at.clone(),
                        });
                        made.table.columns.push(*column);
                    }
                    self.link(&name, links);
                }
                Definition::Key(columns) => keys.extend(columns),
                Definition::Link(key) => self.link(&name, vec![key]),
                Definition::Nothing => {}
            }
        }
        mark_keys(&mut made.table, &keys);
        made.table.comment = said(r, close + 1..r.tokens.len()).unwrap_or_default();
        // `CREATE TABLE a (LIKE b)`, and what nobody understands
        if made.table.columns.is_empty() {
            return false;
        }
        self.add(made);
        true
    }

    /// Views, and tables that are made from what is there already.
    fn create_from_query(&mut self, script: usize, r: &Reader) {
        let Some((is_view, name_at, mut i)) = created(r) else {
            return;
        };
        let mut names = Vec::new();
        if r.sign(i, "(") && !r.is(i + 1, "SELECT WITH LIKE") {
            let close = r.close(i);
            let starts = items(r, i + 1..close).into_iter().map(|item| item.start);
            names = starts.filter(|s| r.is_name(*s)).collect();
            i = close + 1;
        }
        let end = r.tokens.len();
        let like = (i..end.min(i + 2)).find(|l| r.is(*l, "LIKE"));
        let columns = if let Some(like) = like {
            let (mut path, _) = r.path(like + 1);
            let other = path.pop().and_then(|name| self.find(&name));
            other.map_or_else(Vec::new, |o| self.made[o].table.columns.clone())
        } else {
            let Some(query) = (i..end).find(|q| r.is(*q, "SELECT WITH")) else {
                return;
            };
            let select = (query..end).find(|s| r.depths[*s] == r.depths[query] && r.is(*s, "SELECT"));
            r.outputs(select.unwrap_or(query)..end, 0)
        };
        let at = Place {
            script,
            at: r.tokens[name_at].at.clone(),
        };
        let mut table = Table {
            name: r.tokens[name_at].name(r.text),
            kind: if is_view {
                TableKind::View
            } else {
                TableKind::Table
            },
            columns,
            comment: String::new(),
        };
        for (column, name) in table.columns.iter_mut().zip(&names) {
            column.name = r.tokens[*name].name(r.text);
        }
        if !table.columns.is_empty() {
            let columns = vec![at.clone(); table.columns.len()];
            self.add(Made { table, at, columns });
        }
    }

    // ---- ALTER and COMMENT -------------------------------------------------

    fn alter(&mut self, script: usize, r: &Reader) {
        if !r.is(1, "TABLE") {
            return;
        }
        let mut i = 2;
        while r.is(i, "IF EXISTS ONLY IGNORE") {
            i += 1;
        }
        let (mut path, after) = r.path(i);
        let Some(number) = path.pop().and_then(|name| self.find(&name)) else {
            return;
        };
        const VERBS: &str = "ADD MODIFY CHANGE ALTER DROP RENAME COMMENT";
        let mut verb = 0;
        for item in items(r, after..r.tokens.len()) {
            let mut i = item.start;
            if r.is(i, VERBS) {
                verb = i;
                i += 1;
            } else if verb == 0 {
                continue;
            }
            let is_column = r.is(i, "COLUMN");
            while r.is(i, "COLUMN IF NOT EXISTS") {
                i += 1;
            }
            let name = |i: usize| {
                let is_one = |t: &&Token| matches!(t.sort, Sort::Word | Sort::Name);
                r.tokens.get(i).filter(is_one).map(|t| t.name(r.text))
            };
            let made = &mut self.made[number];
            let position = |made: &Made, name: &str| {
                let is_it = |c: &Column| c.name.eq_ignore_ascii_case(name);
                made.table.columns.iter().position(is_it)
            };
            if r.is(verb, "ADD") {
                let parts = if r.sign(i, "(") {
                    items(r, i + 1..r.close(i))
                } else {
                    std::iter::once(i..item.end).collect()
                };
                for part in parts {
                    self.define(script, number, r, &part);
                }
            } else if r.is(verb, "MODIFY CHANGE") {
                let old = name(i).and_then(|n| position(made, &n));
                let start = i + usize::from(r.is(verb, "CHANGE"));
                if let (Some(old), Definition::Column(column, _)) = (old, definition(r, &(start..item.end))) {
                    let key = made.table.columns[old].key || column.key;
                    made.table.columns[old] = Column { key, ..*column };
                }
            } else if r.is(verb, "ALTER") {
                let Some(old) = name(i).and_then(|n| position(made, &n)) else {
                    continue;
                };
                let start = i + 1 + usize::from(r.is(i + 1, "SET") && r.is(i + 2, "DATA"));
                if r.is(start, "SET DROP") {
                    continue;
                }
                let start = start + usize::from(r.is(start, "DATA")) + usize::from(r.is(i + 1, "TYPE"));
                let (type_name, _) = type_of(r, start..item.end);
                made.table.columns[old].sense = sense_of(&type_name);
                made.table.columns[old].type_name = type_name;
            } else if r.is(verb, "DROP") {
                let is_other = !is_column && r.is(i, "PRIMARY INDEX KEY FOREIGN CONSTRAINT CHECK PARTITION");
                if let Some(old) = name(i).filter(|_| !is_other).and_then(|n| position(made, &n)) {
                    made.table.columns.remove(old);
                    made.columns.remove(old);
                }
            } else if r.is(verb, "RENAME") {
                let to = (i..item.end).find(|t| r.is(*t, "TO AS"));
                let Some(new) = to.and_then(|t| name(t + 1)) else {
                    continue;
                };
                if to == Some(i) {
                    made.table.name = new;
                } else if let Some(old) = name(i).and_then(|n| position(made, &n)) {
                    made.table.columns[old].name = new;
                }
            } else if r.is(verb, "COMMENT")
                && let Some(said) = said(r, verb..item.end)
            {
                made.table.comment = said;
            }
        }
    }

    /// Adds what stands in a definition to a table that is there.
    fn define(&mut self, script: usize, number: usize, r: &Reader, item: &Range<usize>) {
        let made = &mut self.made[number];
        let name = made.table.name.clone();
        match definition(r, item) {
            Definition::Column(column, links) => {
                if made.table.column(&column.name).is_none() {
                    made.table.columns.push(*column);
                    made.columns.push(Place {
                        script,
                        at: r.tokens[item.start].at.clone(),
                    });
                }
                self.link(&name, links);
            }
            Definition::Key(columns) => mark_keys(&mut made.table, &columns),
            Definition::Link(key) => self.link(&name, vec![key]),
            Definition::Nothing => {}
        }
    }

    /// `COMMENT ON TABLE t IS 'x'`, and the same for a column.
    fn comment(&mut self, r: &Reader) {
        if !r.is(1, "ON") || !r.is(2, "TABLE COLUMN VIEW") {
            return;
        }
        let (mut path, after) = r.path(3);
        let column = r.is(2, "COLUMN").then(|| path.pop()).flatten();
        let text = r.tokens.get(after + 1).filter(|t| t.sort == Sort::Text);
        let (Some(text), Some(number)) = (text, path.pop().and_then(|name| self.find(&name))) else {
            return;
        };
        let said = text.name_of_text(r.text);
        let table = &mut self.made[number].table;
        match column {
            None => table.comment = said,
            Some(name) => {
                let is_it = |c: &&mut Column| c.name.eq_ignore_ascii_case(&name);
                if let Some(column) = table.columns.iter_mut().find(is_it) {
                    column.comment = said;
                }
            }
        }
    }

    // ---- foreign keys ------------------------------------------------------

    fn link(&mut self, table: &str, keys: Vec<Foreign>) {
        for key in keys {
            let link = Link {
                table: table.to_owned(),
                key,
            };
            if !self.links.contains(&link) {
                self.links.push(link);
            }
        }
    }

    /// Gives the tables in the links the names they have where they are made.
    /// Without columns, a key leads to the primary key.
    fn close_links(&mut self) {
        let mut links = std::mem::take(&mut self.links);
        links.retain_mut(|link| {
            let (Some(from), Some(to)) = (self.find(&link.table), self.find(&link.key.table)) else {
                return false;
            };
            let (from, to) = (&self.made[from].table, &self.made[to].table);
            link.table.clone_from(&from.name);
            link.key.table.clone_from(&to.name);
            if link.key.to.is_empty() {
                let keys = to.columns.iter().filter(|c| c.key);
                link.key.to = keys.map(|c| c.name.clone()).collect();
            }
            link.key.to.len() == link.key.columns.len()
        });
        self.links = links;
    }
}

/// Scripts with backticks are for MySQL, whatever the project uses.
fn dialect(text: &str, kind: Kind) -> Kind {
    let has_backticks = text.contains("CREATE TABLE `") || text.contains("CREATE TABLE IF NOT EXISTS `");
    if has_backticks && !kind.is_mysql() {
        Kind::Mysql
    } else {
        kind
    }
}

/// The statements that say something about tables, as tokens without comments.
fn wanted(text: &str, kind: Kind) -> Vec<Vec<Token>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
        let line = &text[at..line_end];
        let is_blank = |c: char| c.is_whitespace() || c == '\u{feff}';
        let start = at + (line.len() - line.trim_start_matches(is_blank).len());
        let begins = |word: &str| {
            let head = text.get(start..start + word.len());
            head.is_some_and(|h| h.eq_ignore_ascii_case(word))
                && text[start + word.len()..].starts_with(char::is_whitespace)
        };
        at = line_end;
        if text[start..].starts_with("/*") && !text[start..].starts_with("/*!") {
            at = text[start..].find("*/").map_or(text.len(), |i| start + i + 2);
        } else if WORDS.iter().any(|w| begins(w)) {
            let tokens = sql::first_statement(text, start, kind);
            at = tokens.last().map_or(line_end, |t| t.at.end);
            if !tokens.is_empty() {
                found.push(tokens);
            }
        }
    }
    found
}

/// Whether a view is made, where its name is, and what comes behind the name.
/// Nothing if it is about something else.
fn created(r: &Reader) -> Option<(bool, usize, usize)> {
    const BETWEEN: &str = "OR REPLACE GLOBAL LOCAL TEMPORARY TEMP UNLOGGED EXTERNAL FORCE NOFORCE MATERIALIZED \
                           EDITIONABLE NONEDITIONABLE COLUMN ROW PRIVATE SHARDED IMMUTABLE BLOCKCHAIN ALGORITHM UNDEFINED \
                           MERGE TEMPTABLE SQL SECURITY DEFINER INVOKER";
    let mut i = 1;
    // `ALGORITHM=UNDEFINED DEFINER=`root`@`%` SQL SECURITY DEFINER VIEW`
    while r.is(i, BETWEEN) || r.sign(i, "=") || r.is(1, "ALGORITHM DEFINER") && !r.is(i, "VIEW TABLE") {
        i += 1;
        if i >= r.tokens.len() {
            return None;
        }
    }
    let is_view = r.is(i, "VIEW");
    if !is_view && !r.is(i, "TABLE") {
        return None;
    }
    i += 1;
    while r.is(i, "IF NOT EXISTS") {
        i += 1;
    }
    let (names, after) = r.path(i);
    (!names.is_empty()).then_some((is_view, after - 1, after))
}

/// The parts between the commas.
fn items(r: &Reader, all: Range<usize>) -> Vec<Range<usize>> {
    let Some(&depth) = r.depths.get(all.start) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut start = all.start;
    for i in all.clone() {
        if r.depths[i] == depth && r.sign(i, ",") {
            items.push(start..i);
            start = i + 1;
        }
    }
    items.push(start..all.end);
    items.retain(|i| !i.is_empty());
    items
}

/// A part of what makes a table.
enum Definition {
    Column(Box<Column>, Vec<Foreign>),
    /// The columns of the primary key.
    Key(Vec<String>),
    Link(Foreign),
    Nothing,
}

fn definition(r: &Reader, item: &Range<usize>) -> Definition {
    if item.is_empty() {
        return Definition::Nothing;
    }
    let mut i = item.start;
    let mut name = String::new();
    if r.is(i, "CONSTRAINT") {
        if r.is_name(i + 1) {
            name = r.tokens[i + 1].name(r.text);
            i += 1;
        }
        i += 1;
    }
    let open = (i..item.end).find(|o| r.sign(*o, "("));
    let columns = |open: usize| -> Vec<String> {
        let parts = items(r, open + 1..r.close(open)).into_iter();
        parts.map(|p| r.tokens[p.start].name(r.text)).collect()
    };
    if r.is(i, "PRIMARY") && r.is(i + 1, "KEY") {
        return open.map_or(Definition::Nothing, |o| Definition::Key(columns(o)));
    }
    if r.is(i, "FOREIGN") {
        let found = open.and_then(|o| references(r, r.close(o) + 1, columns(o)));
        return found.map_or(Definition::Nothing, |key| {
            Definition::Link(Foreign { name, ..key })
        });
    }
    if i > item.start
        || r.is(
            i,
            "UNIQUE CHECK FULLTEXT SPATIAL EXCLUDE LIKE PERIOD CLUSTER PROJECTION",
        )
    {
        return Definition::Nothing;
    }
    // `KEY idx_name (name)` is an index, and `key varchar(20)` a column.
    let has_names = open.is_some_and(|o| r.tokens.get(o + 1).is_some_and(|t| t.sort != Sort::Number));
    if r.is(i, "KEY INDEX") && has_names {
        return Definition::Nothing;
    }
    match r.tokens[i].sort {
        Sort::Word | Sort::Name => column(r, item),
        _ => Definition::Nothing,
    }
}

/// A column with all that is said about it.
fn column(r: &Reader, item: &Range<usize>) -> Definition {
    let (type_name, mut i) = type_of(r, item.start + 1..item.end);
    let lower = type_name.to_lowercase();
    let mut column = Column {
        name: r.tokens[item.start].name(r.text),
        sense: sense_of(&type_name),
        counts: lower.contains("serial"),
        nullable: true,
        type_name,
        ..Column::default()
    };
    let mut links = Vec::new();
    while i < item.end {
        if r.is(i, "NOT") && r.is(i + 1, "NULL") {
            column.nullable = false;
            i += 2;
        } else if r.is(i, "DEFAULT") {
            let end = value_end(r, i + 1, item.end);
            column.default = r.tokens.get(i + 1).filter(|_| end > i + 1).and_then(|first| {
                let is_text = first.sort == Sort::Text && end == i + 2;
                let is_null = first.is(r.text, "NULL");
                (!is_null).then(|| {
                    if is_text {
                        first.name_of_text(r.text)
                    } else {
                        r.text[first.at.start..r.tokens[end - 1].at.end].to_owned()
                    }
                })
            });
            i = end.max(i + 1);
        } else if r.is(i, "COMMENT") {
            column.comment = said(r, i..item.end).unwrap_or_default();
            i += 2;
        } else if r.is(i, "PRIMARY") {
            (column.key, column.nullable) = (true, false);
            i += 2;
        } else if r.is(i, "AUTO_INCREMENT AUTOINCREMENT IDENTITY") {
            column.counts = true;
            i += 1;
        } else if r.is(i, "AS") && r.sign(i + 1, "(") {
            column.computed = true;
            i = r.close(i + 1) + 1;
        } else if r.is(i, "REFERENCES") {
            links.extend(references(r, i, vec![column.name.clone()]));
            i += 1;
        } else {
            i += 1;
        }
    }
    Definition::Column(Box::new(column), links)
}

/// The type that begins here, written as databases tell it, and what is behind.
fn type_of(r: &Reader, item: Range<usize>) -> (String, usize) {
    let mut end = item.start;
    while end < item.end {
        let is_word = matches!(r.tokens[end].sort, Sort::Word | Sort::Name);
        let is_end = r.is(end, ENDS) && !(end == item.start && r.is(end, "CHARACTER"));
        if is_end
            || !(is_word || r.sign(end, "(") || r.sign(end, ".") || r.sign(end, "[") || r.sign(end, "]"))
        {
            break;
        }
        end = if r.sign(end, "(") {
            r.close(end) + 1
        } else {
            end + 1
        };
    }
    let end = end.min(item.end);
    let mut out = String::new();
    for token in &r.tokens[item.start.min(end)..end] {
        let text = token.of(r.text);
        let is_word = matches!(token.sort, Sort::Word | Sort::Name);
        if is_word && !out.is_empty() && !out.ends_with(['(', '.']) {
            out.push(' ');
        }
        if token.sort == Sort::Word {
            out.push_str(&text.to_lowercase());
        } else {
            out.push_str(text);
        }
    }
    (out, end)
}

/// Where the value ends that begins here.
fn value_end(r: &Reader, start: usize, end: usize) -> usize {
    let mut i = start;
    while i < end {
        // `'x'::character varying`
        if i > start && r.is(i, ENDS) && !r.sign(i - 1, "::") {
            break;
        }
        i = if r.sign(i, "(") { r.close(i) + 1 } else { i + 1 };
    }
    i.min(end)
}

/// `REFERENCES t_user (id)`
fn references(r: &Reader, i: usize, columns: Vec<String>) -> Option<Foreign> {
    if !r.is(i, "REFERENCES") {
        return None;
    }
    let (mut path, after) = r.path(i + 1);
    let table = path.pop()?;
    let to = if r.sign(after, "(") {
        let parts = items(r, after + 1..r.close(after)).into_iter();
        parts.map(|p| r.tokens[p.start].name(r.text)).collect()
    } else {
        Vec::new()
    };
    Some(Foreign {
        columns,
        table,
        to,
        ..Foreign::default()
    })
}

/// The text after `COMMENT`, with or without an equals sign.
fn said(r: &Reader, part: Range<usize>) -> Option<String> {
    let i = part.clone().find(|i| r.is(*i, "COMMENT"))?;
    let i = i + 1 + usize::from(r.sign(i + 1, "="));
    let text = r.tokens.get(i).filter(|t| t.sort == Sort::Text && i < part.end)?;
    let said = text.name_of_text(r.text);
    // Some databases take a text in double quotes as well.
    let inner = said.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
    Some(inner.map_or(said.clone(), str::to_owned))
}

fn mark_keys(table: &mut Table, keys: &[String]) {
    for column in &mut table.columns {
        if keys.iter().any(|k| k.eq_ignore_ascii_case(&column.name)) {
            (column.key, column.nullable) = (true, false);
        }
    }
}

fn sense_of(type_name: &str) -> Sense {
    let name = type_name.to_lowercase();
    let is = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let jdbc_type = if is(&["interval", "point", "enum", "set("]) {
        types::VARCHAR
    } else if is(&["date", "time", "year"]) {
        types::TIMESTAMP
    } else if is(&["int", "serial", "dec", "num", "float", "double", "real", "money"]) {
        types::DECIMAL
    } else if is(&["bool"]) || name == "bit" || name == "bit(1)" {
        types::BOOLEAN
    } else if is(&["blob", "binary", "bytea", "raw", "image"]) {
        types::BLOB
    } else {
        types::VARCHAR
    };
    Sense::of(jdbc_type, &name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, kind: Kind) -> Scripts {
        Scripts::read(&[(text, kind)])
    }

    /// A table in a few words: its columns with their types and what else
    /// matters, and at the end what is said about it.
    fn shown(scripts: &Scripts, name: &str) -> String {
        let structure = scripts.structure();
        let Some(table) = structure.table(None, name) else {
            return "nothing".to_owned();
        };
        let columns = table.columns.iter().map(|c| {
            let mut text = format!("{}{}", if c.key { "!" } else { "" }, c.name);
            for part in [&c.type_name, &c.comment] {
                if !part.is_empty() {
                    text = format!("{text} {part}");
                }
            }
            if let Some(default) = &c.default {
                text = format!("{text} ={default}");
            }
            if !c.nullable && !c.key {
                text.push_str(" NN");
            }
            text
        });
        let columns: Vec<String> = columns.collect();
        format!("{}: {} / {}", table.name, columns.join(", "), table.comment)
    }

    #[test]
    fn tables_of_mysql_are_read() {
        let scripts = read(
            "-- 订单\nUSE shop;\n/* CREATE TABLE gone (\nid int);\n */\nDROP TABLE IF EXISTS `t_order`;\n\
             CREATE TABLE IF NOT EXISTS `shop`.`t_order` (\n\
               `id` BIGINT(20) UNSIGNED NOT NULL AUTO_INCREMENT COMMENT '编号, (主键)',\n\
               `state` ENUM('New','It''s') NOT NULL DEFAULT 'New' COMMENT '状态',\n\
               amount decimal( 10 , 2 ) DEFAULT '0.00',\n\
               `key` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL,\n\
               created DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,\n\
               total decimal(10,2) GENERATED ALWAYS AS (amount * 2) STORED,\n\
               PRIMARY KEY (`id`) USING BTREE,\n\
               UNIQUE KEY `uk_state` (`state`),\n\
               KEY `idx_created` (`created` DESC),\n\
               CONSTRAINT `fk` FOREIGN KEY (`key`) REFERENCES `t_user` (`id`)\n\
             ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='订单; 表';\n\
             INSERT INTO t_order VALUES (1, 'create table x (a int)');\n",
            Kind::Mysql,
        );
        assert_eq!(
            shown(&scripts, "t_order"),
            "t_order: !id bigint(20) unsigned 编号, (主键), state enum('New','It''s') 状态 =New NN, amount decimal(10,2) =0.00, \
             key varchar(20), created datetime =CURRENT_TIMESTAMP NN, total decimal(10,2) / 订单; 表"
        );
        assert_eq!(scripts.len(), 1);
        let structure = scripts.structure();
        let table = structure.table(None, "T_ORDER").unwrap();
        assert!(table.columns[0].counts && table.columns[5].computed);
        assert_eq!(table.columns[0].sense, Sense::Number);
        assert_eq!(table.columns[4].sense, Sense::Time);
    }

    #[test]
    fn tables_of_others_are_read() {
        let postgres = read(
            "CREATE TABLE public.\"user\" (\n  id bigserial PRIMARY KEY,\n  key text NOT NULL,\n  \"displayName\" character varying(64) DEFAULT 'x'::character varying,\n\
             made timestamp(3) with time zone DEFAULT now(),\n  tags text[],\n  boss bigint REFERENCES public.\"user\",\n  CHECK (id > 0)\n);\n\
             COMMENT ON TABLE public.\"user\" IS 'It''s us';\nCOMMENT ON COLUMN public.\"user\".key IS 'What opens';\n\
             create index on \"user\" (key);",
            Kind::Postgres,
        );
        assert_eq!(
            shown(&postgres, "user"),
            "user: !id bigserial, key text What opens NN, displayName character varying(64) ='x'::character varying, \
             made timestamp(3) with time zone =now(), tags text[], boss bigint / It's us"
        );
        let oracle = read(
            "CREATE TABLE SYS_LOG (\n  ID NUMBER(20) NOT NULL,\n  TEXT VARCHAR2(200 CHAR),\n  CONSTRAINT PK_LOG PRIMARY KEY (ID)\n);\n/\n\
             COMMENT ON COLUMN SYS_LOG.TEXT IS '内容';\nALTER TABLE SYS_LOG ADD (LEVEL_NO NUMBER(2) DEFAULT 0, MADE DATE);",
            Kind::Oracle,
        );
        assert_eq!(
            shown(&oracle, "sys_log"),
            "SYS_LOG: !ID number(20), TEXT varchar2(200 char) 内容, LEVEL_NO number(2) =0, MADE date / "
        );
        let sql_server = read(
            "CREATE TABLE [dbo].[T_User] (\n  [Id] int IDENTITY(1,1) NOT NULL,\n  [Name] nvarchar(max) NULL,\n  CONSTRAINT [PK] PRIMARY KEY CLUSTERED ([Id] ASC)\n)\nGO\n",
            Kind::SqlServer,
        );
        assert_eq!(
            shown(&sql_server, "t_user"),
            "T_User: !Id int, Name nvarchar(max) / "
        );
        let sqlite = read(
            "create table note (id integer primary key autoincrement, text, at);",
            Kind::Sqlite,
        );
        assert_eq!(shown(&sqlite, "note"), "note: !id integer, text, at / ");
    }

    #[test]
    fn changes_come_after_all_tables() {
        let changes = "ALTER TABLE `t_user`\n  ADD COLUMN `phone` varchar(20) DEFAULT NULL COMMENT '电话' AFTER `name`,\n  ADD INDEX idx (phone),\n  DROP COLUMN `old`,\n\
                       MODIFY COLUMN name varchar(80) NOT NULL COMMENT '名字',\n  CHANGE sex gender char(1);\n\
                       ALTER TABLE t_user ADD PRIMARY KEY (id), COMMENT = '用户', DROP INDEX name;\nALTER TABLE unknown ADD a int;\n\
                       ALTER TABLE t_user RENAME COLUMN gone TO there;";
        let tables = "CREATE TABLE t_user (id int, name varchar(20), old int, sex char(1), gone int);\nCREATE TABLE t_old (id int);\nALTER TABLE t_old RENAME TO t_new;";
        let scripts = Scripts::read(&[(changes, Kind::Mysql), (tables, Kind::Mysql)]);
        assert_eq!(
            shown(&scripts, "t_user"),
            "t_user: !id int, name varchar(80) 名字 NN, gender char(1), there int, phone varchar(20) 电话 / 用户"
        );
        assert_eq!(shown(&scripts, "t_new"), "t_new: id int / ");
        let postgres = read(
            "create table a (id int, b int);\nalter table only a alter column b type bigint using b::bigint;\nalter table a alter column b set not null;",
            Kind::Postgres,
        );
        assert_eq!(shown(&postgres, "a"), "a: id int, b bigint / ");
    }

    #[test]
    fn the_same_table_is_put_together() {
        let scripts = Scripts::read(&[
            ("CREATE TABLE a (id int, b int COMMENT 'one');", Kind::Mysql),
            (
                "CREATE TABLE A (id int, b bigint COMMENT 'two', c int) COMMENT 'more';",
                Kind::Mysql,
            ),
        ]);
        assert_eq!(shown(&scripts, "a"), "a: id int, b int one, c int / more");
        let c = scripts.place("a", Some("C")).unwrap();
        assert_eq!((c.script, scripts.place("a", None).unwrap().script), (1, 0));
    }

    #[test]
    fn views_have_the_columns_of_their_query() {
        let scripts = read(
            "CREATE ALGORITHM=UNDEFINED DEFINER=`root`@`%` SQL SECURITY DEFINER VIEW `v_paid` AS select `o`.`id` AS `id`, o.amount, count(1) AS n from t_order o;\n\
             CREATE OR REPLACE VIEW v_two (a, b) AS SELECT id, amount FROM v_paid;\n\
             CREATE TABLE t_order (id int, amount int COMMENT '金额');\nCREATE TABLE t_copy LIKE t_order;\nCREATE TABLE t_some AS SELECT amount FROM t_order;",
            Kind::Mysql,
        );
        assert_eq!(shown(&scripts, "v_paid"), "v_paid: id int, amount int 金额, n / ");
        assert_eq!(shown(&scripts, "v_two"), "v_two: a int, b int 金额 / ");
        assert_eq!(shown(&scripts, "t_copy"), "t_copy: id int, amount int 金额 / ");
        assert_eq!(shown(&scripts, "t_some"), "t_some: amount int 金额 / ");
        let structure = scripts.structure();
        assert_eq!(structure.table(None, "v_paid").unwrap().kind, TableKind::View);
    }

    #[test]
    fn keys_tie_tables_together() {
        let scripts = read(
            "CREATE TABLE line (id int, order_id int REFERENCES T_ORDER, other int REFERENCES gone (id));\nCREATE TABLE t_order (id int primary key);\n\
             ALTER TABLE line ADD CONSTRAINT fk_line FOREIGN KEY (id) REFERENCES t_order (id);",
            Kind::Mysql,
        );
        let structure = scripts.structure();
        let links: Vec<String> = structure
            .links
            .iter()
            .map(|l| format!("{} {:?} {} {:?}", l.table, l.key.columns, l.key.table, l.key.to))
            .collect();
        assert_eq!(
            links,
            [
                r#"line ["order_id"] t_order ["id"]"#,
                r#"line ["id"] t_order ["id"]"#
            ]
        );
    }

    #[test]
    fn every_name_has_its_place() {
        let text = "create table `a` (\n  id int,\n  `b` int\n);\nalter table a add c int;";
        let scripts = read(text, Kind::Mysql);
        let at = |column: Option<&str>| {
            let place = scripts.place("A", column).unwrap();
            (&text[place.at.clone()], place.at.start)
        };
        assert_eq!(at(None), ("`a`", 13));
        assert_eq!(at(Some("B")), ("`b`", 31));
        assert_eq!(at(Some("c")), ("c", text.rfind("c int").unwrap()));
        assert!(scripts.place("a", Some("d")).is_none() && scripts.place("z", None).is_none());
    }

    #[test]
    fn broken_scripts_do_no_harm() {
        let text = "CREATE TABLE `t` (`id` int NOT NULL DEFAULT '0' COMMENT 'x', CONSTRAINT c FOREIGN KEY (id) REFERENCES u (id), KEY k (id)) COMMENT='y';\n\
                    ALTER TABLE t ADD COLUMN (a int, b int), CHANGE a b int, DROP b, RENAME TO z;\nCOMMENT ON COLUMN t.id IS 'x';\nCREATE VIEW v AS SELECT * FROM t;";
        for end in 0..=text.len() {
            read(&text[..end], Kind::Mysql);
            read(&text[end..], Kind::Postgres);
        }
        for skipped in 0..text.len() {
            read(
                &format!("{}{}", &text[..skipped], &text[skipped + 1..]),
                Kind::Other,
            );
        }
    }
}
