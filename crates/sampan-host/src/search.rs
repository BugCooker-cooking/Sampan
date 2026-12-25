//! "Search Everywhere" and "Find in Files".

use crate::error::{HostError, Result};
use crate::files::{self, decode};
use crate::index::{Index, source_path};
use crate::project::Classes;
use globset::{GlobBuilder, GlobSetBuilder};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use sampan_java::decl::{Annotation, Flags, MemberKind, Span, TypeDecl, TypeKind};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Hit {
    pub kind: HitKind,
    pub name: String,
    /// Package, folder or declaring class.
    pub container: String,
    /// The file, or the archive for a library type.
    pub path: String,
    /// Set for types that come from a library.
    pub library_type: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HitKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
    File,
    Method,
    Field,
    Endpoint,
}

impl From<TypeKind> for HitKind {
    fn from(kind: TypeKind) -> Self {
        match kind {
            TypeKind::Class => HitKind::Class,
            TypeKind::Interface => HitKind::Interface,
            TypeKind::Enum => HitKind::Enum,
            TypeKind::Record => HitKind::Record,
            TypeKind::Annotation => HitKind::Annotation,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SearchScope {
    All,
    Types,
    Files,
    Members,
    Endpoints,
}

/// Scores names against what was typed. `ordSer` finds `OrderService`.
pub struct Scorer {
    pattern: Pattern,
    query: String,
}

impl Scorer {
    pub fn new(query: &str) -> Self {
        let query = query.trim().to_owned();
        Scorer {
            pattern: Pattern::parse(&query, CaseMatching::Smart, Normalization::Smart),
            query,
        }
    }

    pub fn score(&self, name: &str, matcher: &mut Matcher, buffer: &mut Vec<char>) -> Option<i32> {
        let base = self.pattern.score(Utf32Str::new(name, buffer), matcher)? as i32;
        // `application` means `application.yml` as much as a class of that name.
        let stem = match name.rsplit_once('.') {
            Some((stem, _)) if !stem.is_empty() && !self.query.contains('.') => stem,
            _ => name,
        };
        let bonus = if name == self.query || stem == self.query {
            400
        } else if name.eq_ignore_ascii_case(&self.query) || stem.eq_ignore_ascii_case(&self.query) {
            300
        } else if name
            .get(..self.query.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(&self.query))
        {
            100
        } else {
            0
        };
        Some(base + bonus - (name.len() as i32 / 4).min(15))
    }
}

thread_local! {
    static MATCHER: std::cell::RefCell<(Matcher, Vec<char>)> =
        std::cell::RefCell::new((Matcher::new(Config::DEFAULT), Vec::new()));
}

fn best<T: Send>(
    items: impl ParallelIterator<Item = T>,
    scorer: &Scorer,
    limit: usize,
    name: impl Fn(&T) -> &str + Sync,
) -> Vec<(i32, T)> {
    let mut scored: Vec<(i32, T)> = items
        .filter_map(|item| {
            let score = MATCHER.with_borrow_mut(|(m, b)| scorer.score(name(&item), m, b))?;
            Some((score, item))
        })
        .collect();
    let order = |(x, a): &(i32, T), (y, b): &(i32, T)| (Reverse(x), name(a)).cmp(&(Reverse(y), name(b)));
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, order);
        scored.truncate(limit);
    }
    scored.sort_by(order);
    scored
}

/// What is in the project is more likely to be meant than what is in a library.
const OWN_TYPE: i32 = 60;
const OWN_FILE: i32 = 40;
const OWN_MEMBER: i32 = 10;

pub fn everywhere(
    root: &Path,
    index: &Index,
    classes: &Classes,
    query: &str,
    scope: SearchScope,
    limit: usize,
) -> Vec<Hit> {
    let normalized = query.trim().replace('\\', "/");
    let query = normalized.as_str();
    if query.is_empty() && scope != SearchScope::Endpoints {
        return Vec::new();
    }
    let wants = |s: SearchScope| scope == SearchScope::All || scope == s;
    let mut hits: Vec<(i32, Hit)> = Vec::new();
    if query.starts_with('/') && wants(SearchScope::Endpoints) || scope == SearchScope::Endpoints {
        let found = endpoint_hits(index, query, limit);
        hits.extend(found.into_iter().map(|hit| (i32::MAX, hit)));
    }
    let scorer = Scorer::new(query);
    let mut files_of_types = HashSet::new();

    // A copied import, a source path and a JVM binary name can denote the same
    // class. Never normalize the file, endpoint or member searches this way.
    let name = query
        .strip_prefix("import ")
        .map_or(query, |import| import.trim().trim_end_matches(';').trim_end());
    let path = name.strip_suffix(".java").or_else(|| name.strip_suffix(".class"));
    let typ = path.unwrap_or(name);
    let typ = typ.rsplit_once("/java/").map_or(typ, |(_, rest)| rest);
    let typ = typ.trim_start_matches('/').replace(['/', '$'], ".");
    let endpoint = query.starts_with('/') && path.is_none() && scope != SearchScope::Types;
    if wants(SearchScope::Types) && !typ.trim_matches('.').is_empty() && !endpoint {
        let qualified = typ.contains('.');
        let type_scorer = Scorer {
            pattern: Pattern::parse(&typ, CaseMatching::Ignore, Normalization::Smart),
            query: typ,
        };
        let own: Vec<_> = index
            .types()
            .filter(|t| !t.decl.flags.contains(Flags::GENERATED))
            .collect();
        let found = best(own.into_par_iter(), &type_scorer, limit, |t| {
            if qualified {
                &t.decl.name
            } else {
                t.decl.simple_name()
            }
        });
        let shown: HashSet<String> = found.iter().map(|(_, t)| t.decl.name.clone()).collect();
        hits.extend(found.into_iter().map(|(score, t)| {
            let source = source_path(t).unwrap_or(root);
            let path = source.to_string_lossy().into_owned();
            let package = t.decl.name.rsplit_once('.').map_or("", |(p, _)| p);
            let container = if index.named(&t.decl.name).len() > 1 {
                format!("{package} · {}", relative(root, source))
            } else {
                package.to_owned()
            };
            files_of_types.insert(path.clone());
            let hit = Hit {
                kind: t.decl.kind.into(),
                name: t.decl.simple_name().to_owned(),
                container,
                path,
                library_type: None,
                span: t.decl.span,
            };
            (score + OWN_TYPE, hit)
        }));
        // Libraries hold tens of thousands of types, so they are left out
        // until the query says something.
        if type_scorer.query.chars().count() >= 3 {
            let left = limit.saturating_sub(shown.len()).max(5);
            hits.extend(library_hits(classes, &type_scorer, left, &shown));
        }
    }
    if wants(SearchScope::Files) {
        let files: Vec<_> = index.files().map(|p| (p, relative(root, p))).collect();
        let by_path = query.contains('/');
        let found = best(files.into_par_iter(), &scorer, limit, |(_, rel)| {
            if by_path {
                rel
            } else {
                rel.rsplit('/').next().unwrap_or(rel)
            }
        });
        let filename = query.rsplit('/').next().unwrap_or(query);
        for (score, (path, rel)) in found {
            let path = path.to_string_lossy().into_owned();
            let (folder, name) = rel.rsplit_once('/').unwrap_or(("", &rel));
            if files_of_types.contains(&path) {
                // `Order` jumps to the class. `Order.java` reopens the file at
                // this pane's saved position. Only show one result for either.
                if !name.eq_ignore_ascii_case(filename) {
                    continue;
                }
                hits.retain(|(_, hit)| hit.path != path);
            }
            let hit = Hit {
                kind: HitKind::File,
                name: name.to_owned(),
                container: folder.to_owned(),
                path,
                library_type: None,
                span: Span::default(),
            };
            hits.push((score + OWN_FILE, hit));
        }
    }
    if wants(SearchScope::Members) && query.chars().count() >= 2 {
        let members: Vec<_> = index
            .types()
            .flat_map(|t| t.decl.members.iter().map(move |m| (t, m)))
            .filter(|(_, m)| !m.flags.contains(Flags::GENERATED) && m.kind != MemberKind::Constructor)
            .collect();
        let qualified_member = query.rsplit_once(['#', '.']);
        let member_scorer = Scorer::new(qualified_member.map_or(query, |(_, name)| name));
        let members = members.into_par_iter().filter(|(t, _)| {
            qualified_member.is_none_or(|(owner, _)| {
                let full = &t.decl.name;
                full.eq_ignore_ascii_case(owner)
                    || full
                        .get(..full.len().saturating_sub(owner.len()))
                        .is_some_and(|prefix| {
                            prefix.ends_with('.') && full[prefix.len()..].eq_ignore_ascii_case(owner)
                        })
            })
        });
        let found = best(members, &member_scorer, limit, |(_, m)| &m.name);
        hits.extend(found.into_iter().map(|(score, (t, m))| {
            let hit = Hit {
                kind: if m.kind.is_callable() {
                    HitKind::Method
                } else {
                    HitKind::Field
                },
                name: m.signature(),
                container: t.decl.name.clone(),
                path: source_path(t).unwrap_or(root).to_string_lossy().into_owned(),
                library_type: None,
                span: m.span,
            };
            (score + OWN_MEMBER, hit)
        }));
    }
    // Whatever kind of thing it is: what fits best comes first.
    hits.sort_by(|(x, a), (y, b)| {
        (Reverse(*x), &a.name, &a.path, a.span.line).cmp(&(Reverse(*y), &b.name, &b.path, b.span.line))
    });
    hits.into_iter().map(|(_, hit)| hit).collect()
}

fn library_hits(
    classes: &Classes,
    scorer: &Scorer,
    limit: usize,
    shown: &HashSet<String>,
) -> Vec<(i32, Hit)> {
    let names: Vec<(&str, u32)> = classes
        .library
        .archives
        .iter()
        .enumerate()
        .flat_map(|(i, a)| a.type_names().map(move |n| (n, i as u32)))
        .filter(|(n, _)| !is_internal(n))
        .collect();
    // Some of the best names turn out not to be public, so a few more are taken.
    let found = best(names.into_par_iter(), scorer, limit * 4, |(n, _)| {
        if scorer.query.contains('.') {
            n
        } else {
            n.rsplit('.').next().unwrap_or(n)
        }
    });
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter(|(_, (name, _))| !shown.contains(*name) && seen.insert(*name))
        .filter_map(|(score, (name, i))| {
            let archive = &classes.library.archives[i as usize];
            let decl = archive.load(name).filter(|d| d.flags.contains(Flags::PUBLIC))?;
            let hit = Hit {
                kind: decl.kind.into(),
                name: decl.simple_name().to_owned(),
                container: name.rsplit_once('.').map_or("", |(p, _)| p).to_owned(),
                path: archive.path.to_string_lossy().into_owned(),
                library_type: Some(name.to_owned()),
                span: Span::default(),
            };
            Some((score, hit))
        })
        .take(limit)
        .collect()
}

/// Packages nobody is supposed to use.
pub fn is_internal(name: &str) -> bool {
    [
        "sun.",
        "com.sun.",
        "jdk.internal.",
        "jdk.vm.",
        "com.oracle.",
        "org.graalvm.",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// A request a Spring controller answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub method: String,
    pub url: String,
    pub handler: String,
    pub path: String,
    pub span: Span,
}

pub fn endpoints(index: &Index) -> Vec<Endpoint> {
    let mut found = Vec::new();
    for t in index.types() {
        collect_endpoints(
            &t.decl,
            source_path(t).unwrap_or(Path::new("")),
            &mut found,
            usize::MAX,
        );
    }
    found.sort_by(|a, b| (&a.url, &a.method).cmp(&(&b.url, &b.method)));
    found
}

/// Search can use a partial list. Comparing two versions requires a complete
/// list on both sides, or an unresolved expression could look like a deletion.
pub(crate) fn collect_endpoints(
    decl: &TypeDecl,
    path: &Path,
    found: &mut Vec<Endpoint>,
    limit: usize,
) -> bool {
    if !["RestController", "Controller", "FeignClient"]
        .iter()
        .any(|a| decl.annotation(a).is_some())
    {
        return true;
    }
    let base = decl.annotation("RequestMapping");
    let Some(bases) = mapping_paths(base) else {
        return false;
    };
    let Some(class_verbs) = request_methods(base.and_then(|a| a.arg("method"))) else {
        return false;
    };
    let mut complete = true;
    for m in decl.members.iter().filter(|m| m.kind == MemberKind::Method) {
        for a in &m.annotations {
            let methods = match a.simple_name() {
                "GetMapping" => Some(vec!["GET"]),
                "PostMapping" => Some(vec!["POST"]),
                "PutMapping" => Some(vec!["PUT"]),
                "DeleteMapping" => Some(vec!["DELETE"]),
                "PatchMapping" => Some(vec!["PATCH"]),
                "RequestMapping" => request_methods(a.arg("method")),
                _ => continue,
            };
            let (Some(mut methods), Some(paths)) = (methods, mapping_paths(Some(a))) else {
                complete = false;
                continue;
            };
            if !class_verbs.is_empty() {
                methods.extend_from_slice(&class_verbs);
                methods.sort_unstable();
                methods.dedup();
            }
            if methods.is_empty() {
                methods.push("ANY");
            }
            for base in &bases {
                for url in &paths {
                    let parts = [base.trim_matches('/'), url.trim_matches('/')];
                    let joined = parts
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("/");
                    for method in &methods {
                        if found.len() >= limit {
                            return false;
                        }
                        found.push(Endpoint {
                            method: (*method).to_owned(),
                            url: format!("/{joined}"),
                            handler: format!("{}.{}", decl.simple_name(), m.name),
                            path: path.to_string_lossy().into_owned(),
                            span: m.span,
                        });
                    }
                }
            }
        }
    }
    complete
}

fn array_contents(s: &str) -> &str {
    s.strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(s)
        .trim()
}

/// Only literal paths are known. A comma inside a quoted pattern is part of the path.
fn mapping_paths(a: Option<&Annotation>) -> Option<Vec<&str>> {
    let Some(raw) = a.and_then(|a| a.arg("value").or_else(|| a.arg("path"))) else {
        return Some(vec![""]);
    };
    let mut rest = array_contents(raw);
    let mut paths = Vec::new();
    while !rest.is_empty() {
        let (value, tail) = rest.strip_prefix('"')?.split_once('"')?;
        if value.contains('\\') || value.contains("${") || value.contains("#{") {
            return None;
        }
        paths.push(value);
        rest = tail.trim();
        if !rest.is_empty() {
            rest = rest.strip_prefix(',')?.trim();
        }
    }
    if paths.is_empty() {
        paths.push("");
    }
    Some(paths)
}

fn request_methods(raw: Option<&str>) -> Option<Vec<&str>> {
    array_contents(raw.unwrap_or(""))
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let method = s
                .strip_prefix("org.springframework.web.bind.annotation.")
                .unwrap_or(s);
            let method = method.strip_prefix("RequestMethod.").unwrap_or(method);
            matches!(
                method,
                "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS" | "TRACE"
            )
            .then_some(method)
        })
        .collect()
}

fn endpoint_hits(index: &Index, query: &str, limit: usize) -> Vec<Hit> {
    let wanted: Vec<&str> = query.split('/').filter(|s| !s.is_empty()).collect();
    // `/orders/42` finds `/orders/{id}`.
    let rank = |url: &str| -> Option<usize> {
        let parts: Vec<&str> = url.split('/').filter(|s| !s.is_empty()).collect();
        if wanted.is_empty() {
            return Some(0);
        }
        (0..parts.len()).find(|&start| {
            wanted.iter().enumerate().all(|(i, w)| {
                parts.get(start + i).is_some_and(|p| {
                    let last = i + 1 == wanted.len();
                    p.starts_with('{')
                        || p.eq_ignore_ascii_case(w)
                        || last && p.to_lowercase().contains(&w.to_lowercase())
                })
            })
        })
    };
    let mut found: Vec<(usize, Endpoint)> = endpoints(index)
        .into_iter()
        .filter_map(|e| Some((rank(&e.url)?, e)))
        .collect();
    found.sort_by_key(|(r, e)| (*r, e.url.len()));
    let hit = |(_, e): (usize, Endpoint)| Hit {
        kind: HitKind::Endpoint,
        name: format!("{} {}", e.method, e.url),
        container: e.handler,
        path: e.path,
        library_type: None,
        span: e.span,
    };
    found.into_iter().take(limit).map(hit).collect()
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextQuery {
    pub text: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Comma separated masks. `java` is short for `*.java`; `!` excludes.
    pub extensions: String,
    /// Project-relative folder. Empty searches the entire project.
    #[serde(default)]
    pub directory: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextMatch {
    pub path: String,
    pub span: Span,
    /// The line, shortened if it is very long.
    pub line_text: String,
    /// Where the match is in `line_text`, in UTF-16 units.
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextMatches {
    pub matches: Vec<TextMatch>,
    /// There are more matches than are listed.
    pub truncated: bool,
}

const MAX_MATCHES: usize = 2000;
const MAX_SEARCHED_FILE: u64 = 2 * 1024 * 1024;

pub fn in_files(root: &Path, index: &Index, query: &TextQuery) -> Result<TextMatches> {
    if query.text.is_empty() {
        return Ok(TextMatches {
            matches: Vec::new(),
            truncated: false,
        });
    }
    let mut pattern = if query.regex {
        query.text.clone()
    } else {
        regex::escape(&query.text)
    };
    if query.whole_word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    let pattern = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!query.case_sensitive)
        .multi_line(true)
        .build()
        .map_err(|e| HostError::invalid(e.to_string()))?;
    let directory = root.join(query.directory.trim().replace('\\', "/"));
    let directory = files::resolve(root, &directory.to_string_lossy())?;
    let mut include = GlobSetBuilder::new();
    let mut exclude = GlobSetBuilder::new();
    let invalid = |e: globset::Error| HostError::invalid(e.to_string());
    for mask in query
        .extensions
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (builder, mask) = match mask.strip_prefix('!') {
            Some(skip) => (&mut exclude, skip.trim()),
            None => (&mut include, mask),
        };
        let mask = mask.replace('\\', "/");
        let glob = if !mask.contains(['*', '?', '[', '/']) && !mask.trim_start_matches('.').contains('.') {
            format!("*.{}", mask.trim_start_matches('.'))
        } else {
            mask
        };
        let full = if glob.contains('/') {
            glob
        } else {
            format!("**/{glob}")
        };
        builder.add(
            GlobBuilder::new(&full)
                .case_insensitive(true)
                .literal_separator(true)
                .build()
                .map_err(invalid)?,
        );
    }
    let (include, exclude) = (
        include.build().map_err(invalid)?,
        exclude.build().map_err(invalid)?,
    );
    let mut files: Vec<_> = index
        .files()
        .filter(|p| {
            let rel = p.strip_prefix(root).unwrap_or(p);
            p.starts_with(&directory)
                && (include.is_empty() || include.is_match(rel))
                && !exclude.is_match(rel)
        })
        .collect();
    files.sort();
    // Preserve file order and stop walking once we know the list is full.
    // A common one-letter search used to allocate every match in the project.
    let mut matches = Vec::new();
    for batch in files.chunks(16) {
        let remaining = MAX_MATCHES + 1 - matches.len();
        let found = batch
            .par_iter()
            .map(|path| {
                let path = files::resolve(root, &path.to_string_lossy()).ok()?;
                if std::fs::metadata(&path).ok()?.len() > MAX_SEARCHED_FILE {
                    return None;
                }
                let text = decode(std::fs::read(&path).ok()?)?.0;
                Some(find_in(&text, &pattern, &path.to_string_lossy(), remaining))
            })
            .collect::<Vec<_>>();
        matches.extend(found.into_iter().flatten().flatten().take(remaining));
        if matches.len() > MAX_MATCHES {
            break;
        }
    }
    let truncated = matches.len() > MAX_MATCHES;
    matches.truncate(MAX_MATCHES);
    Ok(TextMatches { matches, truncated })
}

fn find_in(text: &str, pattern: &regex::Regex, path: &str, limit: usize) -> Vec<TextMatch> {
    let mut out = Vec::new();
    let (mut line, mut counted) = (0u32, 0usize);
    for found in pattern.find_iter(text).filter(|m| !m.is_empty()).take(limit) {
        line += text[counted..found.start()].matches('\n').count() as u32;
        counted = found.start();
        let line_start = text[..found.start()].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[found.start()..]
            .find('\n')
            .map_or(text.len(), |i| found.start() + i);
        let end = found.end().min(line_end);
        let units = |s: &str| s.encode_utf16().count() as u32;
        let (column, length) = (
            units(&text[line_start..found.start()]),
            units(&text[found.start()..end]),
        );

        // Show the part of the line around the match.
        let mut from =
            line_start + text[line_start..line_end].len() - text[line_start..line_end].trim_start().len();
        from = from.min(found.start());
        if found.start() - from > 120 {
            from = found.start() - 80;
            while !text.is_char_boundary(from) {
                from += 1;
            }
        }
        let mut to = line_end.min(end + 200);
        while !text.is_char_boundary(to) {
            to -= 1;
        }
        let start = units(&text[from..found.start()]);
        out.push(TextMatch {
            path: path.to_owned(),
            span: Span {
                line,
                column,
                end_column: column + length,
                offset: found.start() as u32,
            },
            line_text: text[from..to].trim_end().to_owned(),
            start,
            end: start + length,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(files: &[(&str, &str)]) -> (tempfile::TempDir, Index) {
        let tmp = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = tmp.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let index = Index::scan(tmp.path());
        (tmp, index)
    }

    #[test]
    fn exact_and_shorter_names_come_first() {
        let (tmp, index) = index(&[
            (
                "a/OrderService.java",
                "package a; interface OrderService { void createOrder(); }",
            ),
            ("a/OrderServiceImpl.java", "package a; class OrderServiceImpl {}"),
            ("a/BorderStyle.java", "package a; class BorderStyle {}"),
        ]);
        let names = |q: &str, scope| -> Vec<String> {
            everywhere(tmp.path(), &index, &Classes::default(), q, scope, 10)
                .into_iter()
                .map(|h| h.name)
                .collect()
        };
        assert_eq!(
            names("OrderService", SearchScope::Types),
            ["OrderService", "OrderServiceImpl"]
        );
        assert_eq!(names("osi", SearchScope::Types)[0], "OrderServiceImpl");
        assert_eq!(names("a/Border", SearchScope::Files), ["BorderStyle.java"]);
        assert_eq!(names("create", SearchScope::Members), ["createOrder()"]);
        assert_eq!(
            names("OrderService#create", SearchScope::Members),
            ["createOrder()"]
        );
        assert_eq!(names("a.OrderService", SearchScope::Types)[0], "OrderService");
        assert_eq!(names("a\\Border", SearchScope::Files), ["BorderStyle.java"]);
    }

    #[test]
    fn a_file_fits_by_its_name_without_the_extension() {
        let scorer = Scorer::new("application");
        let mut matcher = Matcher::new(Config::DEFAULT);
        let mut score = |name: &str| scorer.score(name, &mut matcher, &mut Vec::new()).unwrap();
        // A class of a library with that name gets no bonus for being the project's own.
        assert!(score("application.yml") + OWN_FILE > score("Application"));
        assert!(score("application.yml") > score("application-dev.yml"));
        assert!(score("Application") > score("ApplicationLayout"));
    }

    #[test]
    fn what_fits_best_comes_first_whatever_it_is() {
        let (tmp, index) = index(&[
            (
                "a/NotificationResults.java",
                "package a; class NotificationResults { void notes() {} }",
            ),
            ("notes.txt", "later"),
        ]);
        let hits = |q: &str| -> Vec<String> {
            everywhere(tmp.path(), &index, &Classes::default(), q, SearchScope::All, 10)
                .into_iter()
                .map(|h| h.name)
                .collect()
        };
        // As in IDEA, a file comes before a member that fits as well.
        assert_eq!(hits("notes"), ["notes.txt", "notes()", "NotificationResults"]);
        // The class stands for its file.
        assert_eq!(hits("NotificationResults"), ["NotificationResults"]);
    }

    #[test]
    fn explicit_java_file_opens_the_document_instead_of_revealing_its_type() {
        let (tmp, index) = index(&[("a/Order.java", "package a; public class Order {}")]);
        let first = |q, scope| {
            let hits = everywhere(tmp.path(), &index, &Classes::default(), q, scope, 10);
            assert_eq!(hits.len(), 1, "{q}: {hits:?}");
            hits.into_iter().next().unwrap()
        };
        for q in ["Order.java", "a/Order.java", r"a\Order.java"] {
            let file = first(q, SearchScope::All);
            assert_eq!(file.kind, HitKind::File);
            assert_eq!(file.name, "Order.java");
        }
        assert_eq!(first("Order", SearchScope::All).kind, HitKind::Class);
        assert_eq!(first("Order.java", SearchScope::Types).kind, HitKind::Class);
        assert_eq!(first("a.Order", SearchScope::All).kind, HitKind::Class);
    }

    #[test]
    fn spring_endpoints() {
        let (tmp, index) = index(&[(
            "C.java",
            r#"@RestController @RequestMapping("/api/orders/") class C {
                @GetMapping("/{id}") Object get() {}
                @PostMapping Object create() {}
                @RequestMapping(value = {"/a", "/b"}, method = RequestMethod.PUT) Object two() {}
            }"#,
        )]);
        let all: Vec<_> = endpoints(&index)
            .into_iter()
            .map(|e| format!("{} {}", e.method, e.url))
            .collect();
        assert_eq!(
            all,
            [
                "POST /api/orders",
                "PUT /api/orders/a",
                "PUT /api/orders/b",
                "GET /api/orders/{id}"
            ]
        );
        let hits = everywhere(
            tmp.path(),
            &index,
            &Classes::default(),
            "/orders/42",
            SearchScope::All,
            10,
        );
        assert_eq!(hits[0].name, "GET /api/orders/{id}");
        assert_eq!(hits[0].container, "C.get");
    }

    #[test]
    fn literal_root_paths_method_arrays_and_partial_mappings() {
        let (_tmp, index) = index(&[(
            "Api.java",
            r#"
            @Controller class Api {
                @GetMapping void home() {}
                @RequestMapping(path = "/a,b", method = {RequestMethod.HEAD, RequestMethod.GET}) void one() {}
                @PostMapping(PREFIX + "/bar") void unresolved() {}
                @RequestMapping(method = SOMETHING) void unknownVerb() {}
            }"#,
        )]);
        let all: Vec<_> = endpoints(&index)
            .into_iter()
            .map(|e| format!("{} {}", e.method, e.url))
            .collect();
        assert_eq!(all, ["GET /", "GET /a,b", "HEAD /a,b"]);
    }

    #[test]
    fn scopes_masks_and_limits_are_applied_before_returning_results() {
        let many = "hit\n".repeat(MAX_MATCHES + 2);
        let (tmp, index) = index(&[
            ("app/A.java", "hit"),
            ("app/ATest.java", "hit"),
            ("app/B.xml", "hit"),
            ("other/file.txt", &many),
        ]);
        let mut q = TextQuery {
            text: "hit".into(),
            case_sensitive: true,
            whole_word: false,
            regex: false,
            extensions: "*.java,!*Test.java,xml".into(),
            directory: "app".into(),
        };
        let result = in_files(tmp.path(), &index, &q).unwrap();
        assert_eq!(result.matches.len(), 2);
        assert!(result.matches[0].path.ends_with("A.java"));
        q.directory = "../other".into();
        assert!(in_files(tmp.path(), &index, &q).is_err());
        q.directory.clear();
        q.extensions = "txt".into();
        let result = in_files(tmp.path(), &index, &q).unwrap();
        assert_eq!(result.matches.len(), MAX_MATCHES);
        assert!(result.truncated);
    }

    #[test]
    fn text_search() {
        let (tmp, index) = index(&[
            ("a.txt", "first\n\t订单 Order orders\nORDER"),
            ("b.xml", "<order/>"),
        ]);
        let query = |text: &str, case: bool, word: bool, regex: bool, ext: &str| TextQuery {
            text: text.into(),
            case_sensitive: case,
            whole_word: word,
            regex,
            extensions: ext.into(),
            directory: String::new(),
        };
        assert_eq!(
            in_files(tmp.path(), &index, &query("order", false, false, false, ""))
                .unwrap()
                .matches
                .len(),
            4
        );
        assert_eq!(
            in_files(tmp.path(), &index, &query("order", false, true, false, "txt"))
                .unwrap()
                .matches
                .len(),
            2
        );
        let m = &in_files(tmp.path(), &index, &query("Ord.r", true, false, true, ""))
            .unwrap()
            .matches[0];
        assert_eq!((m.span.line, m.span.column, m.span.end_column), (1, 4, 9));
        assert_eq!(
            (m.line_text.as_str(), m.start, m.end),
            ("订单 Order orders", 3, 8)
        );
        assert!(in_files(tmp.path(), &index, &query("(", false, false, true, "")).is_err());
    }
}
