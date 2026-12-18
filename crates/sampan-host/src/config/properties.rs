//! The lines of a `.properties` file: `key=value`, `key: value` or `key value`,
//! comments with `#` or `!`, and values that go on after a backslash.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub key: Range<usize>,
    pub value: Option<Range<usize>>,
    /// Where the line ends, with the lines its value goes on to.
    pub end: usize,
}

/// What the cursor is in the middle of.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Key { typed: Range<usize> },
    Value { name: String, typed: Range<usize> },
}

/// Where a key ends and its value starts, as offsets in `line`.
fn split(line: &str) -> (usize, Option<usize>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'=' | b':' | b' ' | b'\t' => break,
            _ => {}
        }
        i += 1;
    }
    let key_end = i.min(bytes.len());
    let mut j = key_end;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if j < bytes.len() && matches!(bytes[j], b'=' | b':') {
        j += 1;
        while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
            j += 1;
        }
    }
    let has_separator = key_end < bytes.len();
    (key_end, has_separator.then_some(j))
}

fn goes_on(line: &str) -> bool {
    line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
}

pub fn lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut continued = false;
    for raw in text.split_inclusive('\n') {
        let start = at;
        at += raw.len();
        let body = raw.trim_end_matches(['\n', '\r']);
        let end = start + body.len();
        if continued {
            if let Some(last) = out.last_mut() {
                let last: &mut Line = last;
                last.end = end;
            }
            continued = goes_on(body);
            continue;
        }
        let trimmed = body.trim_start();
        if trimmed.is_empty() || trimmed.starts_with(['#', '!']) {
            continue;
        }
        let indent = body.len() - trimmed.len();
        let (key_end, value) = split(trimmed);
        let key = start + indent..start + indent + key_end;
        let value = value
            .filter(|v| *v < trimmed.trim_end().len())
            .map(|v| start + indent + v..start + indent + trimmed.trim_end().len());
        continued = goes_on(body);
        out.push(Line { key, value, end });
    }
    out
}

/// The key that a line sets, without the escapes.
pub fn key_name(text: &str, line: &Line) -> String {
    let mut out = String::new();
    let mut chars = text[line.key.clone()].chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    out
}

pub fn place_at(text: &str, offset: usize) -> Option<Place> {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    // A line that goes on from the one before is part of a value.
    let previous = text[..line_start.saturating_sub(1)]
        .rsplit('\n')
        .next()
        .unwrap_or("");
    if line_start > 0 && goes_on(previous.trim_end_matches('\r')) {
        return None;
    }
    let before = &text[line_start..offset];
    let trimmed = before.trim_start();
    if trimmed.starts_with(['#', '!']) {
        return None;
    }
    let indent = before.len() - trimmed.len();
    match split(trimmed) {
        (_, None) => Some(Place::Key {
            typed: line_start + indent..offset,
        }),
        (key_end, Some(value)) => {
            let key = line_start + indent..line_start + indent + key_end;
            let name = key_name(
                text,
                &Line {
                    key,
                    value: None,
                    end: offset,
                },
            );
            Some(Place::Value {
                name,
                typed: line_start + indent + value..offset,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_values() {
        let text = "# comment\nserver.port=8080\nspring.application.name : shop\nlist = a,\\\n  b\nempty=\nmy\\:key value\n";
        let all = lines(text);
        let keys: Vec<_> = all.iter().map(|l| key_name(text, l)).collect();
        assert_eq!(
            keys,
            [
                "server.port",
                "spring.application.name",
                "list",
                "empty",
                "my:key"
            ]
        );
        assert_eq!(&text[all[0].value.clone().unwrap()], "8080");
        assert_eq!(&text[all[1].value.clone().unwrap()], "shop");
        assert!(text[..all[2].end].ends_with("  b"));
        assert_eq!(all[3].value, None);
        assert_eq!(&text[all[4].value.clone().unwrap()], "value");
    }

    #[test]
    fn the_place_of_the_cursor() {
        let text = "server.port=80\nspring.ma";
        assert_eq!(
            place_at(text, text.len()),
            Some(Place::Key {
                typed: 15..text.len()
            })
        );
        let text = "spring.main.banner-mode=of";
        assert_eq!(
            place_at(text, text.len()),
            Some(Place::Value {
                name: "spring.main.banner-mode".into(),
                typed: 24..text.len()
            })
        );
        let text = "a=1,\\\n  b";
        assert_eq!(place_at(text, text.len()), None);
    }
}
