//! Just enough of YAML to know which property a line sets. Spring's files are
//! indented mappings with a list now and then, and while one types they are
//! half written, so nothing here fails: what cannot be read is left out.

use std::ops::Range;

/// One key, with the keys above it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The property, as written: `spring.datasource.url`. Items of a list
    /// count as `[0]`, `[1]`…
    pub name: String,
    /// The key on its line, without quotes.
    pub key: Range<usize>,
    /// What follows the colon on the same line, without a comment.
    pub value: Option<Range<usize>>,
    /// Where the last line that belongs to it ends: its own, or the last line
    /// of what is below it.
    pub end: usize,
    /// The column of the key.
    pub indent: usize,
    /// Each `---` starts another document.
    pub document: usize,
    /// The key that contains this one.
    pub parent: Option<usize>,
}

/// What the cursor is in the middle of.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// A key: below which keys, and what has been typed of it.
    Key {
        parent: String,
        typed: Range<usize>,
        indent: usize,
        document: usize,
    },
    /// A value, also an item of a list.
    Value { name: String, typed: Range<usize> },
}

/// A key or a list item whose lines are still coming.
#[derive(Debug, Clone)]
struct Open {
    indent: usize,
    /// Keys only; list items have none.
    entry: Option<usize>,
    name: String,
    items: usize,
    has_value: bool,
}

#[derive(Debug, Default)]
struct Reader {
    entries: Vec<Entry>,
    open: Vec<Open>,
    document: usize,
    /// The column a block scalar (`|` or `>`) has to be deeper than.
    block: Option<usize>,
}

impl Reader {
    fn read(&mut self, text: &str, upto: usize) {
        let mut at = 0;
        for line in text[..upto].split_inclusive('\n') {
            self.line(text, at, line);
            at += line.len();
        }
    }

    fn line(&mut self, text: &str, start: usize, line: &str) {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim_start_matches(' ');
        let indent = body.len() - trimmed.len();
        let end = start + body.trim_end().len();
        if trimmed.is_empty() || trimmed.starts_with('#') && self.block.is_none() {
            return;
        }
        if let Some(column) = self.block {
            if indent > column {
                self.reach(end);
                return;
            }
            self.block = None;
        }
        if indent == 0 && (trimmed == "---" || trimmed.starts_with("--- ") || trimmed == "...") {
            self.document += usize::from(trimmed.starts_with("---"));
            self.open.clear();
            return;
        }
        let is_item = trimmed == "-" || trimmed.starts_with("- ");
        self.close(indent, is_item);
        let mut column = indent;
        let mut rest = trimmed;
        while rest == "-" || rest.starts_with("- ") {
            let owner = self.open.last_mut();
            let index = owner.as_ref().map_or(0, |o| o.items);
            let name = owner.as_ref().map_or_else(String::new, |o| o.name.clone());
            if let Some(o) = owner {
                o.items += 1;
            }
            self.open.push(Open {
                indent: column,
                entry: None,
                name: format!("{name}[{index}]"),
                items: 0,
                has_value: false,
            });
            let after = rest[1..].trim_start_matches(' ');
            column += rest.len() - after.len();
            rest = after;
        }
        self.reach(end);
        let line_start = start + column;
        let Some((key, value)) = split_key(rest) else {
            return;
        };
        let parent = self.open.iter().rev().find_map(|o| o.entry);
        let above = self.open.last().map_or("", |o| o.name.as_str());
        let written = unquote(&rest[key.clone()]);
        let name = if above.is_empty() {
            written.to_owned()
        } else {
            format!("{above}.{written}")
        };
        let value = value.map(|v| line_start + v.start..line_start + v.end);
        if value
            .as_ref()
            .is_some_and(|v| text[v.clone()].starts_with(['|', '>']))
        {
            self.block = Some(column);
        }
        self.entries.push(Entry {
            name: name.clone(),
            key: line_start + key.start..line_start + key.end,
            value: value.clone(),
            end,
            indent: column,
            document: self.document,
            parent,
        });
        self.open.push(Open {
            indent: column,
            entry: Some(self.entries.len() - 1),
            name,
            items: 0,
            has_value: value.is_some(),
        });
    }

    /// Ends what a line at this column is no longer part of. A list may stand
    /// at the column of its key.
    fn close(&mut self, indent: usize, is_item: bool) {
        while let Some(last) = self.open.last() {
            let keeps = last.indent < indent
                || is_item && last.indent == indent && last.entry.is_some() && !last.has_value;
            if keeps {
                break;
            }
            self.open.pop();
        }
    }

    /// The keys that are open go on at least to here.
    fn reach(&mut self, end: usize) {
        for open in &self.open {
            if let Some(i) = open.entry {
                self.entries[i].end = end;
            }
        }
    }
}

/// The key of a line and what follows its colon, as ranges in `rest`.
fn split_key(rest: &str) -> Option<(Range<usize>, Option<Range<usize>>)> {
    let colon = if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let close = rest[1..].find(quote)? + 1;
        let after = rest[close + 1..].trim_start_matches(' ');
        if !after.starts_with(':') {
            return None;
        }
        rest.len() - after.len()
    } else {
        if rest.starts_with(['#', '{', '[', '&', '*', '!', '|', '>', '%', '@', '`', '?']) {
            return None;
        }
        let bytes = rest.as_bytes();
        (0..bytes.len()).find(|&i| {
            bytes[i] == b':' && bytes.get(i + 1).is_none_or(|b| *b == b' ')
                || bytes[i] == b'#' && i > 0 && bytes[i - 1] == b' '
        })?
    };
    if rest.as_bytes()[colon] != b':' {
        return None;
    }
    let key = 0..rest[..colon].trim_end().len();
    if key.is_empty() {
        return None;
    }
    let after = colon + 1;
    let value = without_comment(&rest[after..]);
    let start = after + (value.len() - value.trim_start().len());
    let end = after + value.trim_end().len();
    Some((key, (start < end).then_some(start..end)))
}

/// A value up to the comment after it, if there is one.
pub(super) fn without_comment(value: &str) -> &str {
    let mut quote = None;
    let mut previous = ' ';
    for (i, c) in value.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') if previous == ' ' => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '#') if previous == ' ' || previous == '\t' => return &value[..i],
            _ => {}
        }
        previous = c;
    }
    value
}

pub fn unquote(key: &str) -> &str {
    let quoted = key.len() >= 2
        && (key.starts_with('"') && key.ends_with('"') || key.starts_with('\'') && key.ends_with('\''));
    if quoted { &key[1..key.len() - 1] } else { key }
}

/// Every key of the text, in order.
pub fn entries(text: &str) -> Vec<Entry> {
    let mut reader = Reader::default();
    reader.read(text, text.len());
    reader.entries
}

/// The keys of the text but those of the line that starts at `line`, which
/// is being written.
pub fn entries_without(text: &str, line: usize) -> Vec<Entry> {
    let mut reader = Reader::default();
    let mut at = 0;
    for part in text.split_inclusive('\n') {
        if at != line {
            reader.line(text, at, part);
        }
        at += part.len();
    }
    reader.entries
}

/// What is being written at `offset`, from what the lines before say.
pub fn place_at(text: &str, offset: usize) -> Option<Place> {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let mut reader = Reader::default();
    reader.read(text, line_start);
    let before = &text[line_start..offset];
    let trimmed = before.trim_start_matches(' ');
    if trimmed.starts_with('#') || reader.block.is_some_and(|b| before.len() - trimmed.len() > b) {
        return None;
    }
    let indent = before.len() - trimmed.len();
    let mut column = indent;
    let mut rest = trimmed;
    let mut is_item = false;
    while rest.starts_with("- ") {
        is_item = true;
        let after = rest[1..].trim_start_matches(' ');
        column += rest.len() - after.len();
        rest = after;
    }
    // Where this line stands among the others.
    reader.close(indent, is_item);
    let owner = reader.open.last();
    let parent = owner.map_or("", |o| o.name.as_str()).to_owned();
    let item = format!("{parent}[{}]", owner.map_or(0, |o| o.items));
    let typed = |from: usize| line_start + from..offset;
    let is_key_text = |s: &str| {
        s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']'))
    };
    if let Some((key, value)) = split_key(rest).filter(|(k, _)| k.end < rest.len()) {
        let written = unquote(&rest[key]);
        let name = match () {
            _ if is_item => format!("{item}.{written}"),
            _ if parent.is_empty() => written.to_owned(),
            _ => format!("{parent}.{written}"),
        };
        let value_start = value.map_or(rest.len(), |v| v.start);
        let value_text = &rest[value_start..];
        let quote = usize::from(value_text.starts_with(['"', '\'']));
        if value_text.contains(" #") {
            return None;
        }
        return Some(Place::Value {
            name,
            typed: typed(column + value_start + quote),
        });
    }
    if !is_key_text(rest) {
        return None;
    }
    if is_item {
        return Some(Place::Value {
            name: parent,
            typed: typed(column),
        });
    }
    Some(Place::Key {
        parent,
        typed: typed(column),
        indent: column,
        document: reader.document,
    })
}

/// How far the file indents one level, from its own keys.
pub fn indent_unit(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter_map(|e| Some(e.indent - entries[e.parent?].indent))
        .filter(|d| *d > 0)
        .min()
        .unwrap_or(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        entries(text).into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn keys_have_the_path_above_them() {
        let text = "server:\n  port: 8080 # the port\n\nspring:\n  datasource:\n    url: jdbc:mysql://h:3306/db\n    driver-class-name: x\n  redis.host: h\nlogging:\n  level:\n    com.acme: DEBUG\n";
        assert_eq!(
            names(text),
            [
                "server",
                "server.port",
                "spring",
                "spring.datasource",
                "spring.datasource.url",
                "spring.datasource.driver-class-name",
                "spring.redis.host",
                "logging",
                "logging.level",
                "logging.level.com.acme"
            ]
        );
        let all = entries(text);
        assert_eq!(&text[all[1].value.clone().unwrap()], "8080");
        assert_eq!(&text[all[4].value.clone().unwrap()], "jdbc:mysql://h:3306/db");
        // The block of `spring` ends with its last line, before `logging`.
        assert_eq!(&text[all[2].end - 7..all[2].end], "host: h");
        assert_eq!(all[4].parent, Some(3));
        assert_eq!(indent_unit(&all), 2);
    }

    #[test]
    fn lists_documents_and_blocks() {
        let text = "spring:\n  profiles:\n    include:\n    - dev\n    - test\n  cloud:\n    routes:\n      - id: a\n        uri: http://a\n      - id: b\n---\nspring:\n  config:\n    activate:\n      on-profile: dev\nbanner: |\n  key: not a key\n  more\nafter: 1\n";
        assert_eq!(
            names(text),
            [
                "spring",
                "spring.profiles",
                "spring.profiles.include",
                "spring.cloud",
                "spring.cloud.routes",
                "spring.cloud.routes[0].id",
                "spring.cloud.routes[0].uri",
                "spring.cloud.routes[1].id",
                "spring",
                "spring.config",
                "spring.config.activate",
                "spring.config.activate.on-profile",
                "banner",
                "after"
            ]
        );
        let all = entries(text);
        assert_eq!((all[0].document, all[8].document), (0, 1));
        assert!(text[..all[12].end].ends_with("  more"));
    }

    #[test]
    fn quotes_and_comments() {
        let text = "\"a.b\": 'x # y' # z\nurl: \"jdbc:x\"\nmessage: a#b\n# key: no\n";
        let all = entries(text);
        assert_eq!(names(text), ["a.b", "url", "message"]);
        assert_eq!(&text[all[0].value.clone().unwrap()], "'x # y'");
        assert_eq!(&text[all[2].value.clone().unwrap()], "a#b");
    }

    #[test]
    fn the_place_of_the_cursor() {
        let at = |marked: &str| {
            let offset = marked.find('‸').unwrap();
            let text = marked.replace('‸', "");
            let place = place_at(&text, offset);
            (text, place)
        };
        let (text, place) = at("server:\n  port: 80\nspring:\n  data‸\n");
        let Some(Place::Key {
            parent,
            typed,
            indent,
            ..
        }) = place
        else {
            panic!("{place:?}")
        };
        assert_eq!((parent.as_str(), &text[typed], indent), ("spring", "data", 2));
        let (_, place) = at("server:\n  port: 80\nspr‸");
        assert!(matches!(place, Some(Place::Key { ref parent, .. }) if parent.is_empty()));
        let (text, place) = at("spring:\n  main:\n    banner-mode: of‸");
        let Some(Place::Value { name, typed }) = place else {
            panic!("{place:?}")
        };
        assert_eq!((name.as_str(), &text[typed]), ("spring.main.banner-mode", "of"));
        let (text, place) = at("spring:\n  profiles:\n    active: \"d‸");
        assert!(matches!(place, Some(Place::Value { ref typed, .. }) if &text[typed.clone()] == "d"));
        let (_, place) = at("spring:\n  profiles:\n    include:\n    - ‸");
        assert!(matches!(place, Some(Place::Value { ref name, .. }) if name == "spring.profiles.include"));
        let (_, place) = at("logging:\n  level:\n    com.acme: ‸");
        assert!(matches!(place, Some(Place::Value { ref name, .. }) if name == "logging.level.com.acme"));
        let (_, place) = at("server:\n  port: 80\n  # comm‸");
        assert_eq!(place, None);
        let (_, place) = at("text: |\n  some ‸");
        assert_eq!(place, None);
    }
}
