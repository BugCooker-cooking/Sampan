//! Shared property reader for the Spring explorer and database discovery.
use super::{Format, properties, yaml};
use crate::bundle;
use std::collections::HashSet;

/// Spring takes `jdbc-url`, `jdbcUrl` and `JDBC_URL` for the same name.
pub(crate) fn normal(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Setting {
    pub name: String,
    pub value: String,
    /// Where its key is.
    pub at: usize,
}

/// What a YAML value says.
fn yaml_value(text: &str, entry: &yaml::Entry) -> String {
    let Some(range) = entry.value.clone() else {
        return String::new();
    };
    let written = &text[range.clone()];
    if let Some(rest) = written.strip_prefix(['|', '>']) {
        if !rest
            .trim_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '+')
            .is_empty()
        {
            return written.to_owned();
        }
        let lines = text[range.end..entry.end.max(range.end)].lines().map(str::trim);
        let lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
        return lines.join(if written.starts_with('|') { "\n" } else { " " });
    }
    if let Some(inside) = written.strip_prefix('\'').and_then(|w| w.strip_suffix('\'')) {
        return inside.replace("''", "'");
    }
    if let Some(inside) = written.strip_prefix('"').and_then(|w| w.strip_suffix('"')) {
        return bundle::unescape(inside);
    }
    if matches!(written, "~" | "null") {
        return String::new();
    }
    written.to_owned()
}

/// The settings of a text, by document.
pub(crate) fn settings_of(text: &str, format: Format) -> Vec<Vec<Setting>> {
    match format {
        Format::Yaml => {
            let entries = yaml::entries(text);
            let parents: HashSet<usize> = entries.iter().filter_map(|e| e.parent).collect();
            let count = entries.iter().map(|e| e.document).max().map_or(0, |d| d + 1);
            let mut documents = vec![Vec::new(); count];
            for (i, entry) in entries.iter().enumerate() {
                if !parents.contains(&i) {
                    // A list of scalar values has no child keys. Read its items
                    // without changing the cursor model used for editing.
                    if entry.value.is_none() {
                        let mut at = entry.key.end;
                        let mut count = 0;
                        for line in text[at..entry.end].split_inclusive('\n') {
                            let start = at;
                            at += line.len();
                            let Some(tail) = line.trim_start().strip_prefix("- ") else {
                                continue;
                            };
                            let value = yaml::without_comment(tail).trim();
                            documents[entry.document].push(Setting {
                                name: format!("{}[{count}]", entry.name),
                                value: yaml::unquote(value).to_owned(),
                                at: start + line.len() - tail.len(),
                            });
                            count += 1;
                        }
                        if count > 0 {
                            continue;
                        }
                    }
                    documents[entry.document].push(Setting {
                        name: entry.name.clone(),
                        value: yaml_value(text, entry),
                        at: entry.key.start,
                    });
                }
            }
            documents
        }
        Format::Properties => {
            let lines = properties::lines(text).into_iter().map(|line| {
                let raw = line.value.clone().map_or("", |v| &text[v.start..line.end]);
                Setting {
                    name: properties::key_name(text, &line),
                    value: bundle::unescape(&raw.replace("\r\n", "\n")).trim_end().to_owned(),
                    at: line.key.start,
                }
            });
            let mut documents = vec![Vec::new()];
            let mut start = 0;
            for setting in lines {
                let before = &text[start..setting.at];
                if before.lines().any(|s| matches!(s, "#---" | "!---")) {
                    documents.push(Vec::new());
                }
                start = setting.at;
                documents.last_mut().unwrap().push(setting);
            }
            documents
        }
    }
}

/// What is in front of the brace that closes, and what comes after it.
pub(crate) fn braces(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some((&text[..i], &text[i + 1..])),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// `name:default`. A name can have another placeholder in it.
pub(crate) fn split_default(inside: &str) -> (&str, Option<&str>) {
    let mut depth = 0;
    for (i, c) in inside.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ':' if depth == 0 => return (&inside[..i], Some(&inside[i + 1..])),
            _ => {}
        }
    }
    (inside, None)
}
