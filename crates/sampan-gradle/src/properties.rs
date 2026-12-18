//! `gradle.properties`, which are Java properties files.

use std::collections::HashMap;
use std::path::Path;

pub fn read(path: &Path) -> HashMap<String, String> {
    match std::fs::read(path) {
        Ok(bytes) => parse(&String::from_utf8_lossy(&bytes)),
        Err(_) => HashMap::new(),
    }
}

pub fn parse(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut line = line.trim_start().to_owned();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        // A backslash at the end goes on in the next line.
        while line.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
            line.pop();
            match lines.next() {
                Some(next) => line.push_str(next.trim_start()),
                None => break,
            }
        }
        let (key, value) = split(&line);
        out.insert(unescape(key), unescape(value));
    }
    out
}

/// The key ends at the first `=`, `:` or space that is not escaped.
fn split(line: &str) -> (&str, &str) {
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '=' | ':' => return (&line[..i], line[i + 1..].trim_start()),
            c if c.is_whitespace() => {
                let rest = line[i..].trim_start();
                let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest);
                return (&line[..i], rest.trim_start());
            }
            _ => {}
        }
    }
    (line, "")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let code: String = chars.by_ref().take(4).collect();
                out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_java() {
        let found = parse(
            "# comment\nspringBootVersion=3.2.0\n  org.gradle.jvmargs = -Xmx2g \\\n    -Dfile.encoding=UTF-8\nname: shop\nkey value\na\\=b=c\nempty\nchinese=\\u4e2d\n",
        );
        assert_eq!(found["springBootVersion"], "3.2.0");
        assert_eq!(found["org.gradle.jvmargs"], "-Xmx2g -Dfile.encoding=UTF-8");
        assert_eq!(found["name"], "shop");
        assert_eq!(found["key"], "value");
        assert_eq!(found["a=b"], "c");
        assert_eq!(found["empty"], "");
        assert_eq!(found["chinese"], "中");
    }
}
