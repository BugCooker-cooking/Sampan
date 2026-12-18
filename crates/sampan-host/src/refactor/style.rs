//! How code is laid out in a project, and bringing it into that shape.

use super::code::{CodeChange, Selection, TextEdit};
use crate::error::{ErrorCode, HostError, Result};
use crate::project::Project;
use sampan_java::format::{self, Style};
use std::path::Path;

impl Project {
    /// What `.editorconfig` wants, or else what the file does already.
    pub fn style_of(&self, path: &Path, text: &str) -> Style {
        let mut style = Style::of(text);
        let root = &self.root;
        let folders: Vec<_> = path
            .ancestors()
            .skip(1)
            .take_while(|f| f.starts_with(root))
            .collect();
        let mut found = Vec::new();
        for folder in folders {
            let Ok(config) = std::fs::read_to_string(folder.join(".editorconfig")) else {
                continue;
            };
            let inside = path
                .strip_prefix(folder)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            let (is_root, settings) = read_config(&config, &inside);
            found.push(settings);
            if is_root {
                break;
            }
        }
        let mut width = None;
        // The nearest file has the last word.
        for (key, value) in found.into_iter().rev().flatten() {
            let number = value.parse::<usize>().ok().filter(|n| (1..=16).contains(n));
            match (key.as_str(), value.as_str()) {
                ("indent_style", "tab") => style.tab = style.tab.or(Some(4)),
                ("indent_style", "space") => style.tab = None,
                ("indent_size", "tab") => width = width.or(Some(style.indent)),
                ("indent_size", _) => {
                    if let Some(n) = number {
                        let ratio = style.continuation / style.indent.max(1);
                        style.indent = n;
                        style.continuation = n * ratio.max(1);
                    }
                }
                ("tab_width", _) => width = number,
                ("ij_continuation_indent_size" | "ij_java_continuation_indent_size", _) => {
                    style.continuation = number.unwrap_or(style.continuation);
                }
                _ => {}
            }
        }
        if style.tab.is_some() {
            style.tab = width.or(Some(style.indent));
        }
        style
    }

    /// Formats a file or the selected lines.
    pub fn format(&self, at: &Selection) -> Result<CodeChange> {
        let style = self.style_of(Path::new(&at.path), &at.text);
        let edits = format::format(&at.text, &style)
            .ok_or_else(|| HostError::new(ErrorCode::Syntax, "the code has mistakes"))?;
        let wanted = at.bytes();
        let lines = if wanted.is_empty() {
            0..at.text.len()
        } else {
            let start = at.text[..wanted.start].rfind('\n').unwrap_or(0);
            let end = at.text[wanted.end..]
                .find('\n')
                .map_or(at.text.len(), |i| wanted.end + i);
            start..end
        };
        let (mut byte, mut unit) = (0, 0);
        let mut position = |to: usize| {
            unit += at.text[byte..to].encode_utf16().count();
            byte = to;
            unit
        };
        let edits = edits
            .into_iter()
            .filter(|(r, _)| r.start >= lines.start && r.end <= lines.end)
            .map(|(r, text)| TextEdit {
                from: position(r.start),
                to: position(r.end),
                text,
            })
            .collect();
        Ok(CodeChange {
            edits,
            ..Default::default()
        })
    }
}

/// Whether a file is the topmost one, and what it says about a path.
fn read_config(config: &str, path: &str) -> (bool, Vec<(String, String)>) {
    let mut is_root = false;
    // Before the first section.
    let mut applies = None;
    let mut out = Vec::new();
    for line in config.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(pattern) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            applies = Some(fits(pattern, path));
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim().to_lowercase(), value.trim().to_lowercase());
        match applies {
            None if key == "root" => is_root = value == "true",
            Some(true) => out.push((key, value)),
            _ => {}
        }
    }
    (is_root, out)
}

/// `*.java`, `{*.java,*.kt}` or `src/**/*.java`
fn fits(pattern: &str, path: &str) -> bool {
    let mut regex = String::from("^");
    // Without a slash it means files in all folders.
    if !pattern.contains('/') {
        regex += "(?:.*/)?";
    }
    let mut depth = 0;
    let mut chars = pattern.trim_start_matches('/').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' if chars.peek() == Some(&'*') => {
                chars.next();
                regex += ".*";
            }
            '*' => regex += "[^/]*",
            '?' => regex += "[^/]",
            '{' => {
                depth += 1;
                regex += "(?:";
            }
            '}' if depth > 0 => {
                depth -= 1;
                regex += ")";
            }
            ',' if depth > 0 => regex += "|",
            '[' | ']' => regex.push(c),
            _ => regex += &regex::escape(&c.to_string()),
        }
    }
    regex += "$";
    regex::Regex::new(&regex).is_ok_and(|r| r.is_match(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_of_an_editorconfig() {
        let config = "root = true\n[*]\nindent_size = 2\n[*.java]\nindent_size=4\n[{*.xml,*.yml}]\nindent_style = tab\n[src/**.kt]\nindent_size = 3\n";
        let of = |path: &str| {
            let (root, found) = read_config(config, path);
            assert!(root);
            found
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(of("a/B.java"), "indent_size=2 indent_size=4");
        assert_eq!(of("pom.xml"), "indent_size=2 indent_style=tab");
        assert_eq!(of("src/a/b/C.kt"), "indent_size=2 indent_size=3");
        assert_eq!(of("other/C.kt"), "indent_size=2");
    }
}
