//! Walk only top-level blocks and their immediate statements. A declaration
//! with custom configuration (e.g. an exclude closure) is left to the editor.
use super::{PackageEntry, Parsed, Patch, indentation};
use crate::{HostError, Result};
use sampan_gradle::lexer::{Piece, Token, spanned};
use std::ops::Range;

type Located = (Token, Range<usize>);

fn statements(tokens: &[Located]) -> Result<Vec<&[Located]>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut ends = Vec::new();
    for (i, (token, _)) in tokens.iter().enumerate() {
        match token {
            Token::Sign("(") => ends.push(")"),
            Token::Sign("[") => ends.push("]"),
            Token::Sign("{") => ends.push("}"),
            Token::Sign(s @ (")" | "]" | "}")) => {
                if ends.pop() != Some(*s) {
                    return Err(HostError::invalid("unbalanced Gradle script"));
                }
            }
            Token::Sign(";") | Token::Newline if ends.is_empty() => {
                if start < i {
                    out.push(&tokens[start..i]);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if !ends.is_empty() {
        return Err(HostError::invalid("unbalanced Gradle script"));
    }
    if start < tokens.len() {
        out.push(&tokens[start..]);
    }
    Ok(out)
}

fn block<'a>(tokens: &'a [Located], name: &str) -> Option<&'a [Located]> {
    match tokens {
        [
            (Token::Name(n), _),
            (Token::Sign("{"), _),
            body @ ..,
            (Token::Sign("}"), _),
        ] if n == name => Some(body),
        _ => None,
    }
}

fn plain(t: &Token) -> Option<&str> {
    match t {
        Token::Text(parts) => match &parts[..] {
            [Piece::Plain(value)] => Some(value),
            _ => None,
        },
        _ => None,
    }
}

fn dependency(tokens: &[Located]) -> Option<PackageEntry> {
    let (scope, arg) = match tokens {
        [(Token::Name(scope), _), (value, _)]
        | [
            (Token::Name(scope), _),
            (Token::Sign("("), _),
            (value, _),
            (Token::Sign(")"), _),
        ] => (scope, plain(value)?),
        _ => return None,
    };
    let parts: Vec<_> = arg.split(':').collect();
    let (name, value) = match parts.as_slice() {
        [g, a] => (format!("{g}:{a}"), String::new()),
        [g, a, v] => (format!("{g}:{a}"), v.to_string()),
        _ => return None,
    };
    Some(PackageEntry {
        name,
        value,
        scope: scope.clone(),
        repository: false,
    })
}

fn repository(tokens: &[Located]) -> Option<PackageEntry> {
    let mut name = "maven".to_owned();
    let mut value = None;
    let body = block(tokens, "maven")?;
    for statement in statements(body).ok()? {
        match statement {
            [(Token::Name(key), _), (Token::Sign("="), _), (v, _)] if key == "name" => {
                name = plain(v)?.into()
            }
            [
                (Token::Name(key), _),
                (Token::Sign("="), _),
                (Token::Name(uri), _),
                (Token::Sign("("), _),
                (v, _),
                (Token::Sign(")"), _),
            ] if key == "url" && uri == "uri" => value = Some(plain(v)?.into()),
            [(Token::Name(key), _), (Token::Sign("="), _), (v, _)] | [(Token::Name(key), _), (v, _)]
                if key == "url" =>
            {
                value = Some(plain(v)?.into())
            }
            _ => return None,
        }
    }
    Some(PackageEntry {
        name,
        value: value?,
        scope: String::new(),
        repository: true,
    })
}

pub(super) fn read(text: &str, groovy: bool) -> Result<Parsed> {
    let mut parsed = Parsed::default();
    let tokens = spanned(text, groovy);
    for statement in statements(&tokens)? {
        for (name, is_repository) in [("dependencies", false), ("repositories", true)] {
            let Some(body) = block(statement, name) else {
                continue;
            };
            for line in statements(body)? {
                let entry = if is_repository {
                    repository(line)
                } else {
                    dependency(line)
                };
                let range = line[0].1.start..line[line.len() - 1].1.end;
                // Do not lose an interleaved comment when replacing a declaration.
                if let Some(e) = entry
                    && super::check(&e, true).is_ok()
                    && line
                        .windows(2)
                        .all(|pair| text[pair[0].1.end..pair[1].1.start].trim().is_empty())
                {
                    parsed.entries.push((range, e));
                } else {
                    parsed.skipped += 1;
                }
            }
        }
    }
    Ok(parsed)
}

pub(super) fn edit(
    text: &str,
    e: &PackageEntry,
    original: Option<Range<usize>>,
    groovy: bool,
) -> Result<Patch> {
    let name = &e.name;
    let value = &e.value;
    let section = if e.repository {
        "repositories"
    } else {
        "dependencies"
    };
    let line = if e.repository {
        format!(r#"maven {{ name = "{name}"; url = uri("{value}") }}"#)
    } else {
        let gav = if value.is_empty() {
            name.clone()
        } else {
            format!("{name}:{value}")
        };
        if groovy {
            format!("{} '{gav}'", e.scope)
        } else {
            format!("{}(\"{gav}\")", e.scope)
        }
    };
    if let Some(range) = original {
        return Ok((range, line));
    }
    let tokens = spanned(text, groovy);
    for statement in statements(&tokens)? {
        if let Some(body) = block(statement, section) {
            let at = statement[statement.len() - 1].1.start;
            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let first = body.iter().find(|(t, _)| *t != Token::Newline);
            let pad = first
                .map(|(_, r)| indentation(text, r.start))
                .filter(|s| !s.is_empty())
                .unwrap_or("    ");
            return Ok(if text[start..at].trim().is_empty() {
                (start..start, format!("{pad}{line}\n"))
            } else {
                (at..at, format!("\n{pad}{line}\n"))
            });
        }
    }
    let sep = if text.is_empty() {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    Ok((
        text.len()..text.len(),
        format!("{sep}{section} {{\n    {line}\n}}\n"),
    ))
}
