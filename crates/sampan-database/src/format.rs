//! Puts statements in order: every clause begins a line, and what is too long
//! for one goes into several. Only the space between the words changes. What is
//! not understood, such as a procedure, stays as it is.

use crate::kind::Kind;
use crate::sql::{Sort, Token, says_nothing, statements, tokens};
use std::ops::Range;

/// Lines do not get longer than this, if that can be helped.
const WIDTH: usize = 100;
/// A query in parentheses stays on its line if it is not longer than this.
const SHORT: usize = 60;
const INDENT: usize = 4;
/// Nobody writes more parentheses in each other than this.
const DEPTH: usize = 200;

/// Another text for a part of the old one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub at: Range<usize>,
    pub text: String,
}

/// What has to change so that the statements in this part are in order.
pub fn format(text: &str, kind: Kind, part: &Range<usize>) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut replace = |at: Range<usize>, new: &str| {
        if text[at.clone()] != *new {
            edits.push(Edit {
                at,
                text: new.to_owned(),
            });
        }
    };
    for statement in statements(text, kind) {
        let at = statement.at;
        if at.start > part.end || at.end < part.start {
            continue;
        }
        let Some(spaces) = arranged(&text[at.clone()], kind) else {
            continue;
        };
        let line = text[..at.start].rfind('\n').map_or(0, |i| i + 1);
        let before = text[line..at.start].trim_end();
        if before.is_empty() {
            replace(line..at.start, "");
        } else if before.ends_with(';') {
            replace(line + before.len()..at.start, "\n");
        }
        for (gap, new) in spaces {
            replace(at.start + gap.start..at.start + gap.end, &new);
        }
        let rest = &text[at.end..];
        let space = rest.len() - rest.trim_start().len();
        if rest[space..].starts_with(';') {
            replace(at.end..at.end + space, "");
        }
    }
    edits
}

/// The text between each two words of a statement, as it should be.
fn arranged(text: &str, kind: Kind) -> Option<Vec<(Range<usize>, String)>> {
    let mut layout = Layout::new(text, kind)?;
    if !layout.statement() || !layout.notes.is_empty() {
        return None;
    }
    let new = layout.out;
    // Nothing but space may have changed, whatever the rules below have done.
    let (before, mut said) = apart(text, kind);
    let (after, mut says) = apart(&new, kind);
    said.sort_unstable();
    says.sort_unstable();
    let is_same = |(a, b): (&Token, &Token)| a.sort == b.sort && a.of(text) == b.of(&new);
    if before.len() != after.len() || said != says || !before.iter().zip(&after).all(is_same) {
        return None;
    }
    let gaps = before.windows(2).zip(after.windows(2));
    Some(
        gaps.map(|(old, now)| {
            let space = &new[now[0].at.end..now[1].at.start];
            (old[0].at.end..old[1].at.start, space.to_owned())
        })
        .collect(),
    )
}

/// The words of a statement, and the comments between them.
fn apart(text: &str, kind: Kind) -> (Vec<Token>, Vec<&str>) {
    let (comments, words): (Vec<_>, Vec<_>) = tokens(text, kind)
        .into_iter()
        .partition(|t| says_nothing(t, text));
    (words, comments.iter().map(|t| t.of(text).trim_end()).collect())
}

/// Whether nothing can come after a comment on its line.
fn ends_line(comment: &str) -> bool {
    comment.starts_with("--") || comment.starts_with('#')
}

/// How many columns a text takes. Chinese characters take two.
fn width(text: &str) -> usize {
    let is_wide = |c: char| {
        matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}'
            | '\u{fe30}'..='\u{fe6f}' | '\u{ff00}'..='\u{ff60}' | '\u{ffe0}'..='\u{ffe6}' | '\u{1f300}'..='\u{1faff}')
    };
    text.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
}

/// Signs between two values, with a space on both sides.
const BETWEEN: [&str; 25] = [
    "=", "==", "<", ">", "<=", ">=", "<>", "!=", "<=>", "+", "-", "*", "/", "%", "||", "&&", ":=", "=>",
    "+=", "-=", "<<", ">>", "|", "&", "^",
];

/// Signs that mean something to the values beside them, unlike commas and
/// parentheses.
fn is_operator(sign: &str) -> bool {
    !matches!(
        sign,
        "" | "(" | ")" | "[" | "]" | "{" | "}" | "," | ";" | "." | "::"
    )
}

/// What a part of a query is, and so how it is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// What comes before anything known.
    Start,
    With,
    Select,
    Insert,
    Update,
    Delete,
    Merge,
    From,
    Join,
    /// All that have a condition.
    Where,
    /// All that have a list: `ORDER BY`, `SET`.
    List,
    Set,
    Values,
    Limit,
    /// `UNION` and the like, alone on a line.
    Combine,
    /// `ON DUPLICATE KEY UPDATE`.
    Duplicate,
    /// Everything else that begins a line.
    Line,
}

#[derive(Debug, Clone)]
struct Clause {
    part: Part,
    head: Range<usize>,
    body: Range<usize>,
}

struct Layout<'t> {
    text: &'t str,
    /// Without comments.
    words: Vec<Token>,
    /// The comments above each of them, on lines of their own.
    above: Vec<Vec<&'t str>>,
    /// The comments behind each of them, on its line.
    behind: Vec<Vec<&'t str>>,
    /// Where each parenthesis is closed.
    ends: Vec<usize>,
    out: String,
    column: usize,
    /// Nothing is on this line yet.
    is_fresh: bool,
    is_after_comment: bool,
    /// Comments that wait for the end of the line.
    notes: Vec<&'t str>,
}

// ---- reading ---------------------------------------------------------------

impl<'t> Layout<'t> {
    /// Nothing if the statement is not complete.
    fn new(text: &'t str, kind: Kind) -> Option<Self> {
        let (mut words, mut above, mut behind) = (Vec::<Token>::new(), Vec::new(), Vec::<Vec<&str>>::new());
        let mut waiting = Vec::new();
        for token in tokens(text, kind) {
            if token.is_open {
                return None;
            }
            if !says_nothing(&token, text) {
                words.push(token);
                above.push(std::mem::take(&mut waiting));
                behind.push(Vec::new());
                continue;
            }
            let comment = token.of(text).trim_end();
            let is_behind = |last: &Token| !text[last.at.end..token.at.start].contains('\n');
            match behind.last_mut() {
                Some(of) if words.last().is_some_and(is_behind) => of.push(comment),
                _ => waiting.push(comment),
            }
        }
        let mut ends = vec![0; words.len()];
        let mut open = Vec::new();
        for (i, token) in words.iter().enumerate() {
            if token.is_sign(text, "(") {
                open.push(i);
                if open.len() > DEPTH {
                    return None;
                }
            } else if token.is_sign(text, ")") {
                ends[open.pop()?] = i;
            }
        }
        (open.is_empty() && !words.is_empty()).then(|| Layout {
            text,
            words,
            above,
            behind,
            ends,
            out: String::with_capacity(text.len() * 5 / 4),
            column: 0,
            is_fresh: true,
            is_after_comment: false,
            notes: Vec::new(),
        })
    }

    fn is(&self, i: usize, word: &str) -> bool {
        self.words.get(i).is_some_and(|t| t.is(self.text, word))
    }

    /// Whether a word is one of these.
    fn any(&self, i: usize, words: &str) -> bool {
        self.words
            .get(i)
            .is_some_and(|t| t.sort == Sort::Word && words.split(' ').any(|w| t.is(self.text, w)))
    }

    /// Whether these words are here, one after the other.
    fn says(&self, i: usize, end: usize, words: &str) -> bool {
        words
            .split(' ')
            .enumerate()
            .all(|(n, word)| i + n < end && self.is(i + n, word))
    }

    /// The sign here. Nothing if it is something else.
    fn sign(&self, i: usize) -> &'t str {
        match self.words.get(i) {
            Some(t) if t.sort == Sort::Sign => t.of(self.text),
            _ => "",
        }
    }

    /// What is not in parentheses. Of those, only the opening one is here.
    fn level(&self, range: &Range<usize>) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = range.start;
        while i < range.end {
            out.push(i);
            i = if self.sign(i) == "(" {
                self.ends[i] + 1
            } else {
                i + 1
            };
        }
        out
    }

    /// The parts between the commas.
    fn items(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start = range.start;
        for i in self.level(range) {
            if self.sign(i) == "," {
                out.push(start..i);
                start = i + 1;
            }
        }
        out.push(start..range.end);
        out
    }

    /// Each `AND` and `OR` that joins two conditions.
    fn joints(&self, range: &Range<usize>) -> Vec<usize> {
        let (mut cases, mut betweens) = (0u32, 0u32);
        let mut out = Vec::new();
        for i in self.level(range) {
            if self.is(i, "CASE") {
                cases += 1;
            } else if self.is(i, "END") {
                cases = cases.saturating_sub(1);
            } else if cases > 0 {
                continue;
            } else if self.is(i, "BETWEEN") {
                betweens += 1;
            } else if self.is(i, "AND") && betweens > 0 {
                betweens -= 1;
            } else if self.any(i, "AND OR XOR") {
                out.push(i);
            }
        }
        out
    }

    /// The `END` of the `CASE` that is here.
    fn case_end(&self, start: usize, end: usize) -> Option<usize> {
        let mut depth = 0u32;
        for i in self.level(&(start..end)) {
            if self.is(i, "CASE") {
                depth += 1;
            } else if self.is(i, "END") {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }

    fn is_query(&self, range: &Range<usize>) -> bool {
        let i = range.start;
        if range.is_empty() {
            return false;
        }
        if self.any(i, "SELECT WITH") {
            return true;
        }
        self.sign(i) == "(" && self.is_query(&(i + 1..self.ends[i])) && {
            let next = self.ends[i] + 1;
            next == range.end || self.any(next, "UNION INTERSECT EXCEPT MINUS")
        }
    }

    /// Whether a query is easy to read on one line.
    fn is_plain(&self, range: &Range<usize>) -> bool {
        let is_more = |i: &usize| self.any(*i, "JOIN APPLY UNION INTERSECT EXCEPT MINUS WITH");
        !self.level(range).iter().any(is_more) && self.joints(range).len() < 2
    }

    fn touches(&self, i: usize) -> bool {
        self.words[i - 1].at.end == self.words[i].at.start
    }

    /// Whether a sign is one with the sign before it. Some databases have
    /// operators like `<->`, but in `a=-1` there are two.
    fn goes_on(&self, i: usize) -> bool {
        let (left, right) = (self.sign(i - 1), self.sign(i));
        let are_two = matches!(right, "-" | "+")
            && matches!(
                left,
                "=" | "<" | ">" | "<=" | ">=" | "<>" | "!=" | "+" | "-" | "*" | "/"
            );
        is_operator(left) && is_operator(right) && self.touches(i) && !are_two
    }

    /// Whether the sign here stands between two values.
    fn is_between(&self, i: usize) -> bool {
        let (mut from, mut to) = (i, i);
        while from > 0 && self.goes_on(from) {
            from -= 1;
        }
        while to + 1 < self.words.len() && self.goes_on(to + 1) {
            to += 1;
        }
        BETWEEN.contains(&&self.text[self.words[from].at.start..self.words[to].at.end])
    }

    /// Whether the sign here belongs to the value behind it, as in `-1`.
    fn is_prefix(&self, i: usize) -> bool {
        if !matches!(self.sign(i), "-" | "+" | "~" | "!") || i > 0 && self.goes_on(i) {
            return false;
        }
        let Some(before) = i.checked_sub(1) else {
            return true;
        };
        let sign = self.sign(before);
        is_operator(sign)
            || matches!(sign, "(" | "," | "[")
            || self.any(
                before,
                "SELECT DISTINCT ALL AND OR NOT WHERE HAVING ON WHEN THEN ELSE CASE BETWEEN IN LIKE IS BY LIMIT OFFSET TOP SET RETURN DEFAULT INTERVAL",
            )
    }

    /// Whether there is a space before a list in parentheses. There is none
    /// before those of functions.
    fn leads_list(&self, i: usize) -> bool {
        if self.any(i, "VALUES VALUE") {
            // It is a function, too.
            return i == 0 || matches!(self.sign(i - 1), "" | ")");
        }
        self.any(
            i,
            "IN AND OR NOT ON WHERE AS FROM JOIN SELECT EXISTS USING OVER BY HAVING WHEN THEN ELSE UNION INTERSECT EXCEPT RETURNING",
        )
    }

    /// Whether there is a space between this and what comes before it, if they
    /// are on one line.
    fn is_spaced(&self, i: usize) -> bool {
        let (left, right) = (self.sign(i - 1), self.sign(i));
        let is_apart = !self.touches(i);
        if !is_apart && matches!(right, "|" | "&") && self.words[i - 1].of(self.text) == "?" {
            // PostgreSQL has the operators `?|` and `?&`.
            return false;
        }
        match (left, right) {
            (_, "," | ";" | ")" | "]") | ("(" | "[", _) => false,
            (",", _) => true,
            (_, "." | "[" | "::") | ("." | "::", _) => is_apart,
            (_, "(") if !is_operator(left) => is_apart || left.is_empty() && self.leads_list(i - 1),
            (")", _) if !is_operator(right) => true,
            _ if is_operator(left) && is_operator(right) => !self.goes_on(i),
            _ if is_operator(left) => is_apart || !self.is_prefix(i - 1) && self.is_between(i - 1),
            _ if is_operator(right) => is_apart || self.is_between(i),
            _ => is_apart,
        }
    }

    /// How wide this is on one line. Nothing if it has to be on several.
    fn flat(&self, range: &Range<usize>) -> Option<usize> {
        let mut total = 0;
        let mut i = range.start;
        while i < range.end {
            let is_first = i == range.start;
            if !is_first && !self.above[i].is_empty() {
                return None;
            }
            for comment in &self.behind[i] {
                if !ends_line(comment) {
                    total += width(comment) + 1;
                } else if i + 1 < range.end {
                    return None;
                }
            }
            total += width(self.words[i].of(self.text)) + usize::from(!is_first && self.is_spaced(i));
            let inner = i + 1..self.ends[i].max(i + 1);
            if self.sign(i) == "(" && self.is_query(&inner) {
                let size = self.flat(&inner)?;
                if size > SHORT || !self.is_plain(&inner) {
                    return None;
                }
                total += size;
                i = inner.end;
            } else {
                i += 1;
            }
        }
        Some(total)
    }

    /// Whether this can go on the current line as it is.
    fn fits(&self, range: &Range<usize>) -> bool {
        !self.needs_line(range.start)
            && self
                .flat(range)
                .is_some_and(|size| self.column + 1 + size <= WIDTH)
    }

    /// Whether nothing is won if this goes on lines of its own.
    fn is_tiny(&self, range: &Range<usize>) -> bool {
        self.flat(range).is_some_and(|size| size <= 20)
    }

    /// Whether this cannot go on the current line because of a comment.
    fn needs_line(&self, i: usize) -> bool {
        !self.notes.is_empty() || !self.is_fresh && self.above.get(i).is_some_and(|all| !all.is_empty())
    }
}

// ---- the parts of a query ----------------------------------------------------

impl Layout<'_> {
    fn clauses(&self, range: &Range<usize>) -> Vec<Clause> {
        let mut out: Vec<Clause> = Vec::new();
        let mut cases = 0u32;
        let mut next = range.start;
        for i in self.level(range) {
            if i < next {
                continue;
            }
            if self.is(i, "CASE") {
                cases += 1;
            } else if self.is(i, "END") {
                cases = cases.saturating_sub(1);
            }
            let found = if cases == 0 {
                self.clause_at(i, range, &out)
            } else {
                None
            };
            let (part, count) = match found {
                Some(found) => found,
                None if out.is_empty() => (Part::Start, 0),
                None => continue,
            };
            if let Some(last) = out.last_mut() {
                last.body.end = i;
            }
            next = i + count;
            out.push(Clause {
                part,
                head: i..next,
                body: next..range.end,
            });
        }
        out
    }

    /// Whether a clause begins here, and how many words its name has.
    fn clause_at(&self, i: usize, range: &Range<usize>, before: &[Clause]) -> Option<(Part, usize)> {
        if self.words[i].sort != Sort::Word {
            return None;
        }
        let first = |part: Part, names: &[&str]| {
            let name = names.iter().find(|name| self.says(i, range.end, name))?;
            Some((part, name.split(' ').count()))
        };
        let selects = || first(Part::Select, &["SELECT DISTINCT", "SELECT ALL", "SELECT"]);
        if i > range.start && (self.sign(i - 1) == "." || self.is(i - 1, "AS")) {
            // A name that only looks like a word of the language.
            return if self.is(i - 1, "AS") { selects() } else { None };
        }
        if matches!(self.sign(i + 1), "," | "." | ";" | ")" | "=" | "<" | ">") {
            return None;
        }
        let now = before.last().map(|c| c.part);
        let is_verb = |p: &Part| {
            matches!(
                p,
                Part::Select | Part::Insert | Part::Update | Part::Delete | Part::Merge
            )
        };
        let verb = before.iter().rev().map(|c| c.part).find(is_verb);
        let previous = |words: &str| i > range.start && self.any(i - 1, words);

        if now.is_none() || now == Some(Part::With) {
            let is_function = self.sign(i + 1) == "(";
            let verbs = || {
                first(Part::Insert, &["INSERT"])
                    .or_else(|| first(Part::Insert, &["REPLACE"]).filter(|_| !is_function))
                    .or_else(|| first(Part::Update, &["UPDATE"]))
                    .or_else(|| first(Part::Delete, &["DELETE FROM", "DELETE"]))
                    .or_else(|| first(Part::Merge, &["MERGE INTO", "MERGE"]))
                    .or_else(|| first(Part::Values, &["VALUES"]))
            };
            let withs = || first(Part::With, &["WITH RECURSIVE", "WITH"]).filter(|_| now.is_none());
            if let Some(found) = withs().or_else(verbs) {
                return Some(found);
            }
        }
        if let Some(found) = selects() {
            return Some(found);
        }
        if self.is(i, "FROM") {
            let is_comparison = previous("DISTINCT") && self.any(i.saturating_sub(2), "IS NOT");
            return (!is_comparison).then_some((Part::From, 1));
        }
        // In MySQL, `FOR JOIN` and `FOR ORDER BY` say what an index is for.
        let is_hint = previous("FOR");
        if let Some(count) = self.join_at(i, range.end).filter(|_| !is_hint) {
            return (now != Some(Part::Select)).then_some((Part::Join, count));
        }
        let conditions = [
            "WHERE",
            "HAVING",
            "QUALIFY",
            "PREWHERE",
            "START WITH",
            "CONNECT BY NOCYCLE",
            "CONNECT BY",
        ];
        let lists = [
            "GROUP BY",
            "ORDER BY",
            "ORDER SIBLINGS BY",
            "CLUSTER BY",
            "DISTRIBUTE BY",
            "SORT BY",
            "RETURNING",
            "WINDOW",
        ];
        let locks = [
            "FOR UPDATE",
            "FOR SHARE",
            "FOR NO KEY UPDATE",
            "FOR KEY SHARE",
            "LOCK IN SHARE MODE",
        ];
        let combining = [
            "UNION ALL",
            "UNION DISTINCT",
            "UNION",
            "INTERSECT ALL",
            "INTERSECT",
            "EXCEPT ALL",
            "EXCEPT",
            "MINUS",
        ];
        let is_followed = |(_, count): &(Part, usize)| {
            let next = i + count;
            let is_group = self.sign(next) == "(" && self.is_query(&(next + 1..self.ends[next]));
            self.any(next, "SELECT WITH VALUES TABLE") || is_group
        };
        let common = first(Part::Where, &conditions)
            .or_else(|| first(Part::List, &lists).filter(|_| !is_hint))
            .or_else(|| first(Part::Line, &locks))
            .or_else(|| first(Part::Combine, &combining).filter(is_followed))
            .or_else(|| {
                let found = first(Part::Limit, &["LIMIT", "OFFSET", "FETCH FIRST", "FETCH NEXT"]);
                found.filter(|_| now != Some(Part::Limit))
            });
        if common.is_some() {
            return common;
        }
        match verb? {
            Part::Select => None,
            Part::Delete => first(Part::From, &["USING"]),
            of => {
                let sets = || first(Part::Set, &["SET"]).filter(|_| now != Some(Part::Set));
                let values = || {
                    let found = first(Part::Values, &["VALUES", "VALUE"]);
                    found.filter(|_| matches!(now, Some(Part::Insert | Part::Line)))
                };
                let after_insert = || {
                    first(Part::Duplicate, &["ON DUPLICATE KEY UPDATE"])
                        .or_else(|| first(Part::Line, &["ON CONFLICT"]))
                };
                let in_merge = || {
                    first(Part::Line, &["USING", "WHEN MATCHED", "WHEN NOT MATCHED"])
                        .or_else(|| first(Part::Where, &["ON"]))
                };
                sets()
                    .or_else(values)
                    .or_else(|| if of == Part::Insert { after_insert() } else { None })
                    .or_else(|| if of == Part::Merge { in_merge() } else { None })
            }
        }
    }

    /// How many words of a join are here: `LEFT OUTER JOIN`.
    fn join_at(&self, start: usize, end: usize) -> Option<usize> {
        let before = "NATURAL LEFT RIGHT FULL INNER CROSS OUTER SEMI ANTI ASOF ANY GLOBAL";
        for i in start..end {
            if self.any(i, "JOIN APPLY STRAIGHT_JOIN") {
                return Some(i + 1 - start);
            }
            if !self.any(i, before) {
                return None;
            }
        }
        None
    }
}

// ---- writing ---------------------------------------------------------------

impl<'t> Layout<'t> {
    fn write(&mut self, text: &str) {
        self.out.push_str(text);
        self.column = match text.rfind('\n') {
            Some(i) => width(&text[i + 1..]),
            None => self.column + width(text),
        };
        self.is_fresh = false;
    }

    /// Goes on in the next line.
    fn line(&mut self, indent: usize) {
        for note in std::mem::take(&mut self.notes) {
            self.out.push(' ');
            self.out.push_str(note);
        }
        self.out.truncate(self.out.trim_end_matches(' ').len());
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n(' ', indent));
        self.column = indent;
        self.is_fresh = true;
        self.is_after_comment = false;
    }

    fn remark(&mut self, comment: &'t str) {
        if ends_line(comment) {
            self.notes.push(comment);
            return;
        }
        if !self.is_fresh && !self.out.ends_with('(') {
            self.write(" ");
        }
        self.write(comment);
        self.is_after_comment = true;
    }

    fn put(&mut self, i: usize) {
        for n in 0..self.above[i].len() {
            let comment = self.above[i][n];
            if self.is_fresh {
                let indent = self.column;
                self.write(comment);
                self.line(indent);
            } else {
                self.remark(comment);
            }
        }
        let is_closing = matches!(self.sign(i), "," | ";" | ")");
        let is_spaced = self.is_after_comment && !is_closing || i > 0 && self.is_spaced(i);
        if !self.is_fresh && is_spaced {
            self.write(" ");
        }
        self.write(self.words[i].of(self.text));
        self.is_after_comment = false;
        for n in 0..self.behind[i].len() {
            self.remark(self.behind[i][n]);
        }
    }

    fn put_all(&mut self, range: Range<usize>) {
        range.for_each(|i| self.put(i));
    }

    /// A value or anything else in which only parentheses and `CASE` are
    /// understood. What is in these can go on lines below, further in than `base`.
    fn expression(&mut self, range: &Range<usize>, base: usize) {
        if range.is_empty() {
            return;
        }
        if self.fits(range) {
            return self.put_all(range.clone());
        }
        let mut i = range.start;
        while i < range.end {
            if self.needs_line(i) {
                self.line(base + INDENT);
            }
            let end = if self.sign(i) == "(" {
                Some(self.ends[i])
            } else if self.is(i, "CASE") {
                self.case_end(i, range.end)
            } else {
                None
            };
            match end {
                None => self.put(i),
                Some(end) if self.fits(&(i..end + 1)) || self.is_tiny(&(i..end + 1)) => {
                    self.put_all(i..end + 1);
                }
                Some(_) if self.sign(i) == "(" => self.block(i, base),
                Some(end) => self.case(i, end, base),
            }
            i = end.unwrap_or(i) + 1;
        }
    }

    /// What is in parentheses, on lines of its own.
    fn block(&mut self, open: usize, base: usize) {
        let inner = open + 1..self.ends[open];
        let indent = base + INDENT;
        self.put(open);
        if !inner.is_empty() {
            self.line(indent);
            let items = self.items(&inner);
            if self.is_query(&inner) {
                self.query(&inner, indent);
            } else if items.len() > 1 {
                if self.is_dense(&items) {
                    self.fill(&items, indent);
                } else {
                    self.list(&items, indent);
                }
            } else if self.joints(&inner).is_empty() {
                self.expression(&inner, indent);
            } else {
                self.condition(&inner, indent, indent);
            }
            self.line(base);
        }
        self.put(self.ends[open]);
    }

    fn case(&mut self, start: usize, end: usize, base: usize) {
        let mut depth = 0u32;
        let mut points = Vec::new();
        for i in self.level(&(start + 1..end)) {
            if self.is(i, "CASE") {
                depth += 1;
            } else if self.is(i, "END") {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && self.any(i, "WHEN ELSE") {
                points.push(i);
            }
        }
        self.put(start);
        self.expression(&(start + 1..points.first().copied().unwrap_or(end)), base);
        for (n, point) in points.iter().enumerate() {
            let next = points.get(n + 1).copied().unwrap_or(end);
            self.line(base + INDENT);
            self.expression(&(*point..next), base + INDENT);
        }
        self.line(base);
        self.put(end);
    }

    /// Whether these are many or short, so that several go on a line.
    fn is_dense(&self, items: &[Range<usize>]) -> bool {
        let sizes: Option<Vec<usize>> = items.iter().map(|item| self.flat(item)).collect();
        sizes.is_some_and(|sizes| sizes.len() >= 8 || sizes.iter().all(|size| *size <= 24))
    }

    /// As many on each line as there is room for.
    fn fill(&mut self, items: &[Range<usize>], indent: usize) {
        for (n, item) in items.iter().enumerate() {
            let is_full = self.flat(item).is_none_or(|size| self.column + 2 + size > WIDTH);
            if n > 0 && (is_full || self.needs_line(item.start)) {
                self.line(indent);
            }
            self.expression(item, indent);
            if n + 1 < items.len() {
                self.put(item.end);
            }
        }
    }

    /// Each on a line of its own, apart from the first.
    fn list(&mut self, items: &[Range<usize>], align: usize) {
        for (n, item) in items.iter().enumerate() {
            if n > 0 || self.needs_line(item.start) {
                self.line(align);
            }
            self.expression(item, align);
            if n + 1 < items.len() {
                self.put(item.end);
            }
        }
    }

    /// Each `AND` and `OR` begins a line.
    fn condition(&mut self, range: &Range<usize>, base: usize, align: usize) {
        let mut start = range.start;
        for joint in self.joints(range).into_iter().chain([range.end]) {
            if start == range.start {
                self.expression(&(start..joint), base);
            } else {
                self.line(align);
                self.put(start - 1);
                self.expression(&(start..joint), align);
            }
            start = joint + 1;
        }
    }

    fn query(&mut self, range: &Range<usize>, indent: usize) {
        for (n, clause) in self.clauses(range).iter().enumerate() {
            if n > 0 {
                self.line(indent);
            }
            self.clause(clause, indent);
        }
    }

    fn clause(&mut self, Clause { part, head, body }: &Clause, indent: usize) {
        self.put_all(head.clone());
        let align = match part {
            Part::Select => indent + "select ".len(),
            _ => self.column + 1,
        };
        match part {
            Part::With => self.with(body, indent),
            Part::Where => self.condition(body, indent, indent + 2),
            Part::Join => {
                let on = self.level(body).into_iter().find(|i| self.is(*i, "ON"));
                match on {
                    Some(on) if !self.fits(body) => {
                        self.expression(&(body.start..on + 1), indent);
                        self.condition(&(on + 1..body.end), indent, indent + 2);
                    }
                    _ => self.expression(body, indent),
                }
            }
            Part::Combine if !body.is_empty() => {
                self.line(indent);
                self.expression(body, indent);
            }
            Part::Select | Part::From | Part::List | Part::Set | Part::Values | Part::Duplicate => {
                let items = self.items(body);
                // Several rows are easier to compare below each other.
                let is_table = *part == Part::Values && items.len() > 1;
                if items.len() == 1 || !is_table && self.fits(body) {
                    self.expression(body, indent);
                } else if *part == Part::Duplicate {
                    self.line(indent + INDENT);
                    self.list(&items, indent + INDENT);
                } else {
                    self.list(&items, align);
                }
            }
            _ => self.expression(body, indent),
        }
    }

    /// Queries with names, which are always on lines of their own.
    fn with(&mut self, body: &Range<usize>, indent: usize) {
        let items = self.items(body);
        for (n, item) in items.iter().enumerate() {
            if n > 0 {
                self.line(indent);
            }
            for i in self.level(item) {
                if self.sign(i) != "(" {
                    self.put(i);
                } else if self.is_query(&(i + 1..self.ends[i])) {
                    self.block(i, indent);
                } else {
                    self.put_all(i..self.ends[i] + 1);
                }
            }
            if n + 1 < items.len() {
                self.put(item.end);
            }
        }
    }

    /// Whether the statement is one that can be put in order.
    fn statement(&mut self) -> bool {
        let verbs = "SELECT WITH INSERT UPDATE DELETE REPLACE MERGE VALUES";
        let all = 0..self.words.len();
        if self.any(0, verbs) || self.is_query(&all) {
            self.query(&all, 0);
            return true;
        }
        if self.any(0, "EXPLAIN DESCRIBE DESC") {
            let verb = self.level(&all).into_iter().skip(1).find(|i| self.any(*i, verbs));
            let Some(verb) = verb else { return false };
            self.put_all(0..verb);
            self.line(0);
            self.query(&(verb..all.end), 0);
            return true;
        }
        self.is(0, "CREATE") && self.create(&all)
    }

    /// Tables and views.
    fn create(&mut self, all: &Range<usize>) -> bool {
        let level = self.level(all);
        let kinds = "TABLE VIEW PROCEDURE FUNCTION TRIGGER EVENT PACKAGE TYPE INDEX SEQUENCE USER ROLE DATABASE SCHEMA";
        let Some(what) = level.iter().copied().find(|i| self.any(*i, kinds)) else {
            return false;
        };
        if !self.any(what, "TABLE VIEW") {
            return false;
        }
        let query = level.iter().copied().find(|i| {
            *i > what + 1 && (self.is(*i, "SELECT") || self.is(i - 1, "AS") && self.is_query(&(*i..all.end)))
        });
        let columns = level.iter().copied().find(|i| {
            let is_list = self.sign(*i) == "(" && query.is_none_or(|q| *i < q);
            *i > what && is_list && self.is(what, "TABLE")
        });
        self.put_all(0..columns.or(query).unwrap_or(all.end));
        if let Some(open) = columns {
            let inner = open + 1..self.ends[open];
            self.put(open);
            if !inner.is_empty() {
                self.line(INDENT);
                self.list(&self.items(&inner), INDENT);
                self.line(0);
            }
            self.put(self.ends[open]);
            let options = self.ends[open] + 1..query.unwrap_or(all.end);
            let parts = self
                .level(&options)
                .into_iter()
                .find(|i| self.says(*i, all.end, "PARTITION BY"));
            self.expression(&(options.start..parts.unwrap_or(options.end)), 0);
            if let Some(parts) = parts {
                self.line(0);
                self.expression(&(parts..options.end), 0);
            }
        }
        if let Some(query) = query {
            self.line(0);
            self.query(&(query..all.end), 0);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrange(text: &str, kind: Kind) -> String {
        let mut out = text.to_owned();
        for edit in format(text, kind, &(0..text.len())).into_iter().rev() {
            out.replace_range(edit.at, &edit.text);
        }
        out
    }

    #[track_caller]
    fn becomes(text: &str, expected: &str) {
        let expected = expected.trim_matches('\n');
        assert_eq!(arrange(text, Kind::Mysql), expected, "\n--- of ---\n{text}");
        // What is in order stays.
        assert_eq!(arrange(expected, Kind::Mysql), expected);
    }

    #[test]
    fn clauses_begin_lines() {
        becomes(
            "  select id,user_name from t_user where status=1 and age>=-1 or x is null group by id having count( * )>1 order by id desc limit 10 offset 20 for update ;",
            "
select id, user_name
from t_user
where status = 1
  and age >= -1
  or x is null
group by id
having count(*) > 1
order by id desc
limit 10 offset 20
for update;",
        );
        becomes("select 1", "select 1");
        becomes(
            "delete   from t where id in(1,2)",
            "
delete from t
where id in (1, 2)",
        );
        becomes(
            "explain select * from a,b",
            "
explain
select *
from a, b",
        );
    }

    #[test]
    fn joins_stay_on_a_line_if_there_is_room() {
        becomes(
            "select u.id, o.amount from t_user u left outer join t_order o on o.user_id=u.id and o.paid=1 join (select id from t_x) x using(id) where u.id between 1 and 5 and o.amount>0",
            "
select u.id, o.amount
from t_user u
left outer join t_order o on o.user_id = u.id and o.paid = 1
join (select id from t_x) x using (id)
where u.id between 1 and 5
  and o.amount > 0",
        );
        becomes(
            "select * from t_order_item item inner join t_product product on product.id = item.product_id and product.on_sale = 1 and product.category = '厨具'",
            "
select *
from t_order_item item
inner join t_product product on product.id = item.product_id
  and product.on_sale = 1
  and product.category = '厨具'",
        );
    }

    #[test]
    fn long_lists_go_below_each_other() {
        becomes(
            "select u.id, u.user_name, u.nick_name, u.phone, u.status, u.level, u.balance, u.birthday, u.created_at, u.updated_at from t_user u",
            "
select u.id,
       u.user_name,
       u.nick_name,
       u.phone,
       u.status,
       u.level,
       u.balance,
       u.birthday,
       u.created_at,
       u.updated_at
from t_user u",
        );
        becomes(
            "select * from t where id in (100001, 100002, 100003, 100004, 100005, 100006, 100007, 100008, 100009, 100010, 100011, 100012, 100013)",
            "
select *
from t
where id in (
    100001, 100002, 100003, 100004, 100005, 100006, 100007, 100008, 100009, 100010, 100011, 100012,
    100013
)",
        );
    }

    #[test]
    fn queries_in_queries_are_further_in() {
        becomes(
            "select t.id, (select count(*) from t_order o join t_user u on u.id = o.user_id where u.id = t.id) n from (select id from t_user where status = 1 union all select id from t_old) t where exists(select 1 from t_vip v where v.id=t.id)",
            "
select t.id,
       (
           select count(*)
           from t_order o
           join t_user u on u.id = o.user_id
           where u.id = t.id
       ) n
from (
    select id
    from t_user
    where status = 1
    union all
    select id
    from t_old
) t
where exists (select 1 from t_vip v where v.id = t.id)",
        );
        becomes(
            "with recursive tree(id, parent) as (select id, parent from t where parent is null), b as (select 1) select * from tree, b",
            "
with recursive tree(id, parent) as (
    select id, parent
    from t
    where parent is null
),
b as (
    select 1
)
select *
from tree, b",
        );
    }

    #[test]
    fn cases_and_groups_open_when_they_are_too_long() {
        becomes(
            "select id, case when status = 1 and level > 3 then 'a good customer of ours' when status = 2 then 'somebody who left' else 'nobody knows' end as kind from t where (a = 1 or b = 2) and (customer_name like '%a long text%' or customer_phone like '%another long text%' or remark is not null)",
            "
select id,
       case
           when status = 1 and level > 3 then 'a good customer of ours'
           when status = 2 then 'somebody who left'
           else 'nobody knows'
       end as kind
from t
where (a = 1 or b = 2)
  and (
      customer_name like '%a long text%'
      or customer_phone like '%another long text%'
      or remark is not null
  )",
        );
    }

    #[test]
    fn rows_are_below_each_other() {
        becomes(
            "insert into t(a,b) values(1,'x'),(2,'y') on duplicate key update a=values(a),b=values(b)",
            "
insert into t(a, b)
values (1, 'x'),
       (2, 'y')
on duplicate key update a = values(a), b = values(b)",
        );
        becomes(
            "insert into t(a) select a from s",
            "
insert into t(a)
select a
from s",
        );
        becomes(
            "update t_user u set u.nick_name='a',u.status=u.status-1 where u.id=3",
            "
update t_user u
set u.nick_name = 'a', u.status = u.status - 1
where u.id = 3",
        );
        becomes(
            "replace into t values (1)",
            "
replace into t
values (1)",
        );
    }

    #[test]
    fn tables_have_a_line_for_each_column() {
        becomes(
            "create table if not exists `t_user` (id bigint not null auto_increment comment '编号',level enum('a','b') default 'a', price decimal(12,2), primary key(id), key ix(level,price)) engine=InnoDB comment='用户'",
            "
create table if not exists `t_user` (
    id bigint not null auto_increment comment '编号',
    level enum('a', 'b') default 'a',
    price decimal(12, 2),
    primary key(id),
    key ix(level, price)
) engine = InnoDB comment = '用户'",
        );
        becomes(
            "create table t (id int, d date) engine=InnoDB partition by range (to_days(d)) (partition p0 values less than (738000), partition p1 values less than maxvalue)",
            "
create table t (
    id int,
    d date
) engine = InnoDB
partition by range (to_days(d)) (
    partition p0 values less than (738000),
    partition p1 values less than maxvalue
)",
        );
        becomes(
            "create or replace view v(a) as select a from t",
            "
create or replace view v(a) as
select a
from t",
        );
        becomes(
            "create table t as select 1 a",
            "
create table t as
select 1 a",
        );
    }

    #[test]
    fn comments_stay_where_they_mean_something() {
        becomes(
            "select id, -- 编号\n  user_name -- 登录名\n  -- 只看正常的\nfrom t_user /* all */ where /* why */ status=1 -- on\n and\n -- second\n a=2",
            "
select id, -- 编号
       user_name -- 登录名
-- 只看正常的
from t_user /* all */
where /* why */ status = 1 -- on
  and
      -- second
      a = 2",
        );
        becomes(
            "select a\n , b -- of b\n , c -- of c\n from t",
            "
select a,
       b, -- of b
       c -- of c
from t",
        );
        becomes(
            "select /*+ index(t ix) */ a from t where\n  -- the condition\n  a = 1",
            "
select /*+ index(t ix) */ a
from t
where
    -- the condition
    a = 1",
        );
        // What is above a statement or behind it is not part of it.
        becomes(
            "-- one\n  select 1 ; -- two\n\n\nselect   2; select 3",
            "-- one\nselect 1; -- two\n\n\nselect 2;\nselect 3",
        );
    }

    #[test]
    fn signs_keep_their_meaning() {
        for (text, expected) in [
            (
                "select a<=>b, -1, - 1, a-1, a- -1, 5*-1, (-1), a||b, x->'$.y', x ->> '$.y'",
                "select a <=> b, -1, - 1, a - 1, a - -1, 5 * -1, (-1), a || b, x->'$.y', x ->> '$.y'",
            ),
            (
                "select count (*), t.*, f( a ), date'2020-01-01', n'x', @a:=1, a%2",
                "select count (*), t.*, f(a), date'2020-01-01', n'x', @a := 1, a % 2",
            ),
            (
                "select #{id}, ${name}_x, ?, :name",
                "select #{id}, ${name}_x, ?, :name",
            ),
        ] {
            becomes(text, expected);
        }
        let arranged = arrange(
            "select a::int, b@>c, d<->e, f#>>'{a,b}', g[1:2], h is distinct from i, extract(year from j) from t where k?|array['x'] and l=U&'\\0441'",
            Kind::Postgres,
        );
        let expected = "select a::int, b@>c, d<->e, f#>>'{a,b}', g[1:2], h is distinct from i, extract(year from j)\nfrom t\nwhere k?| array['x']\n  and l = U&'\\0441'";
        assert_eq!(arranged, expected);
        let arranged = arrange("select a.id from a,b where a.id=b.id(+)", Kind::Oracle);
        assert_eq!(arranged, "select a.id\nfrom a, b\nwhere a.id = b.id(+)");
    }

    #[test]
    fn what_is_not_understood_stays() {
        for text in [
            "create procedure p()  begin select   1; end",
            "alter table   t add  x int",
            "select  'open",
            "select  (1",
            "set  @a=1",
            "show   tables",
            "desc   t_user",
            "",
        ] {
            assert_eq!(arrange(text, Kind::Mysql), text);
        }
    }

    #[test]
    fn only_the_chosen_statements_change() {
        let text = "select  1;\nselect  2;\nselect  3;";
        let edits = format(text, Kind::Mysql, &(13..13));
        assert_eq!(
            edits,
            [Edit {
                at: 17..19,
                text: " ".to_owned()
            }]
        );
    }

    /// Each level is looked at by all that are around it. That must not take
    /// twice as long for each of them.
    #[test]
    fn deep_and_long_statements_are_no_trouble() {
        let mut deep = "select a from t".to_owned();
        for _ in 0..60 {
            deep = format!(
                "select a, (b + c) d from ({deep}) x where a in ({deep_list})",
                deep_list = "1, 2, 3"
            );
        }
        let nested = format!("select  {}1{}", "(".repeat(DEPTH), ")".repeat(DEPTH));
        let endless = format!("select  {}1{}", "(".repeat(100_000), ")".repeat(100_000));
        let rows = format!(
            "insert into t(a, b) values {}",
            vec!["(1, 'two')"; 20_000].join(",")
        );
        let start = std::time::Instant::now();
        assert!(arrange(&deep, Kind::Mysql).lines().count() > 200);
        assert_ne!(arrange(&nested, Kind::Mysql), nested);
        assert_eq!(arrange(&endless, Kind::Mysql), endless);
        assert_eq!(arrange(&rows, Kind::Mysql).lines().count(), 20_001);
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    /// Whatever somebody writes, its words stay the same, and once is enough.
    #[test]
    fn words_never_change() {
        let pieces = [
            "select",
            "distinct",
            "a.b",
            "*",
            ",",
            "(",
            ")",
            "from",
            "t",
            "as",
            "left",
            "join",
            "on",
            "=",
            "-",
            "1",
            "'x y'",
            "-- note\n",
            "/* c */",
            "\n",
            "where",
            "and",
            "or",
            "between",
            "case",
            "when",
            "then",
            "else",
            "end",
            "union",
            "all",
            "group by",
            "order by",
            "limit",
            "in",
            "values",
            "insert into",
            "update",
            "set",
            "with",
            "#{id}",
            "<",
            ">",
            "|",
            "::",
            ".",
            "for",
            "exists",
            "over",
            "||",
            "`q`",
        ];
        let mut seed = 42u64;
        let mut next = |count: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % count
        };
        let words = |text: &str, kind| {
            let (words, mut comments) = apart(text, kind);
            let words: Vec<String> = words.iter().map(|t| t.of(text).to_owned()).collect();
            comments.sort_unstable();
            (words, comments.join("|"))
        };
        for round in 0..6000 {
            let kind = [Kind::Mysql, Kind::Postgres, Kind::Oracle][round % 3];
            let mut text = ["select ", "insert into t ", "with a as (select 1) select "][next(3)].to_owned();
            for _ in 0..next(60) {
                text.push_str(pieces[next(pieces.len())]);
                text.push_str(["", " ", "  ", "\n"][next(4)]);
            }
            let once = arrange(&text, kind);
            assert_eq!(words(&once, kind), words(&text, kind), "{text}");
        }
    }
}
