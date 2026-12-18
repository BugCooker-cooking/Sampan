//! "Search Everywhere" and "Find in Files".

use crate::error::{HostError, Result};
use crate::files::decode;
use crate::index::{Index, source_path};
use crate::project::Classes;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use sampan_java::decl::{Flags, MemberKind, Span, TypeKind};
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
    scored.sort_by(|(x, a), (y, b)| (Reverse(x), name(a)).cmp(&(Reverse(y), name(b))));
    scored.truncate(limit);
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
    let query = query.trim();
    if query.is_empty() {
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

    if wants(SearchScope::Types) && !query.contains('/') {
        let own: Vec<_> = index
            .types()
            .filter(|t| !t.decl.flags.contains(Flags::GENERATED))
            .collect();
        let found = best(own.into_par_iter(), &scorer, limit, |t| t.decl.simple_name());
        let shown: HashSet<String> = found.iter().map(|(_, t)| t.decl.name.clone()).collect();
        hits.extend(found.into_iter().map(|(score, t)| {
            let path = source_path(t).unwrap_or(root).to_string_lossy().into_owned();
            files_of_types.insert(path.clone());
            let hit = Hit {
                kind: t.decl.kind.into(),
                name: t.decl.simple_name().to_owned(),
                container: t.decl.name.rsplit_once('.').map_or("", |(p, _)| p).to_owned(),
                path,
                library_type: None,
                span: t.decl.span,
            };
            (score + OWN_TYPE, hit)
        }));
        // Libraries hold tens of thousands of types, so they are left out
        // until the query says something.
        if query.chars().count() >= 3 {
            let left = limit.saturating_sub(shown.len()).max(5);
            hits.extend(library_hits(classes, &scorer, left, &shown));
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
        hits.extend(found.into_iter().filter_map(|(score, (path, rel))| {
            let path = path.to_string_lossy().into_owned();
            // Its class is there already.
            if files_of_types.contains(&path) {
                return None;
            }
            let (folder, name) = rel.rsplit_once('/').unwrap_or(("", &rel));
            let hit = Hit {
                kind: HitKind::File,
                name: name.to_owned(),
                container: folder.to_owned(),
                path,
                library_type: None,
                span: Span::default(),
            };
            Some((score + OWN_FILE, hit))
        }));
    }
    if wants(SearchScope::Members) && query.chars().count() >= 2 {
        let members: Vec<_> = index
            .types()
            .flat_map(|t| t.decl.members.iter().map(move |m| (t, m)))
            .filter(|(_, m)| !m.flags.contains(Flags::GENERATED) && m.kind != MemberKind::Constructor)
            .collect();
        let found = best(members.into_par_iter(), &scorer, limit, |(_, m)| &m.name);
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
    hits.sort_by_key(|(score, _)| Reverse(*score));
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
        n.rsplit('.').next().unwrap_or(n)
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
        let is_controller = ["RestController", "Controller", "FeignClient"]
            .iter()
            .any(|a| t.decl.annotation(a).is_some());
        if !is_controller {
            continue;
        }
        let urls = |a: &sampan_java::decl::Annotation| -> Vec<String> {
            let text = a.arg("value").or_else(|| a.arg("path")).unwrap_or("");
            let parts: Vec<String> = text.split('"').skip(1).step_by(2).map(str::to_owned).collect();
            if parts.is_empty() {
                vec![String::new()]
            } else {
                parts
            }
        };
        let bases = t
            .decl
            .annotation("RequestMapping")
            .map_or_else(|| vec![String::new()], urls);
        for m in t.decl.members.iter().filter(|m| m.kind == MemberKind::Method) {
            for a in &m.annotations {
                let method = match a.simple_name() {
                    "GetMapping" => "GET",
                    "PostMapping" => "POST",
                    "PutMapping" => "PUT",
                    "DeleteMapping" => "DELETE",
                    "PatchMapping" => "PATCH",
                    "RequestMapping" => {
                        let named = a.arg("method").unwrap_or("");
                        ["GET", "POST", "PUT", "DELETE", "PATCH"]
                            .into_iter()
                            .find(|v| named.contains(v))
                            .unwrap_or("ANY")
                    }
                    _ => continue,
                };
                for base in &bases {
                    for url in urls(a) {
                        let joined = format!("/{}/{}", base.trim_matches('/'), url.trim_matches('/'));
                        found.push(Endpoint {
                            method: method.to_owned(),
                            url: joined.replace("//", "/").trim_end_matches('/').to_owned(),
                            handler: format!("{}.{}", t.decl.simple_name(), m.name),
                            path: source_path(t)
                                .unwrap_or(Path::new(""))
                                .to_string_lossy()
                                .into_owned(),
                            span: m.span,
                        });
                    }
                }
            }
        }
    }
    found.sort_by(|a, b| (&a.url, &a.method).cmp(&(&b.url, &b.method)));
    found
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
    /// File name endings, such as `java,xml`. Empty means all files.
    pub extensions: String,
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

pub fn in_files(index: &Index, query: &TextQuery) -> Result<TextMatches> {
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
    let extensions: Vec<&str> = query
        .extensions
        .split(',')
        .map(|e| e.trim().trim_start_matches(['*', '.']))
        .filter(|e| !e.is_empty())
        .collect();

    let mut files: Vec<_> = index.files().collect();
    files.sort();
    let mut matches: Vec<TextMatch> = files
        .into_par_iter()
        .filter(|p| {
            extensions.is_empty()
                || p.extension()
                    .is_some_and(|x| extensions.iter().any(|e| x.eq_ignore_ascii_case(e)))
        })
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= MAX_SEARCHED_FILE))
        .filter_map(|p| Some((p, decode(std::fs::read(p).ok()?)?.0)))
        .flat_map_iter(|(path, text)| find_in(&text, &pattern, &path.to_string_lossy()))
        .collect();
    let truncated = matches.len() > MAX_MATCHES;
    matches.truncate(MAX_MATCHES);
    Ok(TextMatches { matches, truncated })
}

fn find_in(text: &str, pattern: &regex::Regex, path: &str) -> Vec<TextMatch> {
    let mut out = Vec::new();
    let (mut line, mut counted) = (0u32, 0usize);
    for found in pattern
        .find_iter(text)
        .filter(|m| !m.is_empty())
        .take(MAX_MATCHES)
    {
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
    fn text_search() {
        let (_tmp, index) = index(&[
            ("a.txt", "first\n\t订单 Order orders\nORDER"),
            ("b.xml", "<order/>"),
        ]);
        let query = |text: &str, case: bool, word: bool, regex: bool, ext: &str| TextQuery {
            text: text.into(),
            case_sensitive: case,
            whole_word: word,
            regex,
            extensions: ext.into(),
        };
        assert_eq!(
            in_files(&index, &query("order", false, false, false, ""))
                .unwrap()
                .matches
                .len(),
            4
        );
        assert_eq!(
            in_files(&index, &query("order", false, true, false, "txt"))
                .unwrap()
                .matches
                .len(),
            2
        );
        let m = &in_files(&index, &query("Ord.r", true, false, true, ""))
            .unwrap()
            .matches[0];
        assert_eq!((m.span.line, m.span.column, m.span.end_column), (1, 4, 9));
        assert_eq!(
            (m.line_text.as_str(), m.start, m.end),
            ("订单 Order orders", 3, 8)
        );
        assert!(in_files(&index, &query("(", false, false, true, "")).is_err());
    }
}
