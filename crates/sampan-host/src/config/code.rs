//! What the project's own code says about its configuration: the classes with
//! `@ConfigurationProperties`, the metadata files it has written itself, and
//! every `${…}` that an `@Value` reads.

use super::metadata::{Group, Metadata, Property, Source, relaxed};
use crate::files::decode;
use crate::index::source_path;
use crate::nav::plain_javadoc;
use crate::project::{Snapshot, View};
use rayon::prelude::*;
use sampan_java::decl::{Flags, MemberKind, TypeKind, TypeRef};
use sampan_java::syntax::{self, children};
use sampan_java::types::{Graph, Origin, TypeEntry};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tree_sitter::{Node, Tree};

#[derive(Debug, Default)]
pub struct Code {
    /// The `@ConfigurationProperties` classes and the project's metadata files.
    pub classes: Arc<Metadata>,
    /// What `@Value` reads, once for each key.
    pub values: Arc<Metadata>,
    /// Every key an `@Value` reads, with where.
    pub usages: Vec<(String, Source)>,
}

pub fn read(snapshot: &Snapshot) -> Code {
    let index = &snapshot.index;
    let mut classes = Metadata::default();
    for path in index.files() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_meta_inf = path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n == "META-INF");
        let is_metadata = in_meta_inf && name.ends_with("spring-configuration-metadata.json");
        if let Some(found) = is_metadata
            .then(|| std::fs::read(path).ok())
            .flatten()
            .and_then(|b| Metadata::parse(&b))
        {
            classes.properties.extend(found.properties);
            classes.groups.extend(found.groups);
            classes.hints.extend(found.hints);
        }
    }
    let mut texts = Texts::default();
    for entry in index.types() {
        let (Some(prefix), Some(path)) = (prefix_of(entry), source_path(entry)) else {
            continue;
        };
        let view = View::new(snapshot, path);
        let graph = Graph { types: &view };
        add_class(&mut classes, graph, entry, &prefix, &mut texts, &mut Vec::new());
    }
    let files: Vec<Arc<Path>> = index.java_files().map(|(p, _)| p.clone()).collect();
    let mut found: Vec<(Arc<Path>, Vec<Placeholder>)> = files
        .into_par_iter()
        .filter_map(|path| {
            let text = decode(std::fs::read(&path).ok()?)?.0;
            let found = if text.contains("${") {
                values_in(&text)
            } else {
                Vec::new()
            };
            (!found.is_empty()).then_some((path, found))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let mut values = Metadata::default();
    let mut usages = Vec::new();
    let mut seen = HashSet::new();
    for (path, placeholders) in found {
        for p in placeholders {
            let source = Source::Code {
                path: path.clone(),
                offset: p.key.start,
                length: p.key.len(),
            };
            usages.push((p.name.clone(), source.clone()));
            if seen.insert(relaxed(&p.name)) {
                values.properties.push(Property {
                    name: p.name,
                    ty: p.ty,
                    description: String::new(),
                    default: p.default,
                    deprecation: None,
                    source,
                });
            }
        }
    }
    Code {
        classes: Arc::new(classes),
        values: Arc::new(values),
        usages,
    }
}

/// `app.shop` of `@ConfigurationProperties(prefix = "app.shop")`.
fn prefix_of(entry: &TypeEntry) -> Option<String> {
    if !matches!(entry.origin, Origin::Source { .. }) {
        return None;
    }
    let annotation = entry.decl.annotation("ConfigurationProperties")?;
    let value = annotation.arg("prefix").or_else(|| annotation.arg("value"))?;
    let prefix = value.trim().strip_prefix('"')?.strip_suffix('"')?;
    (!prefix.is_empty()).then(|| prefix.to_owned())
}

/// The texts of the files the classes are in, read once.
#[derive(Default)]
struct Texts(HashMap<PathBuf, Option<(String, Tree)>>);

impl Texts {
    /// The Javadoc of a field and the value it starts with.
    fn field(&mut self, path: &Path, offset: usize, name: &str) -> (String, Option<String>) {
        let read = self.0.entry(path.to_path_buf()).or_insert_with(|| {
            let text = decode(std::fs::read(path).ok()?)?.0;
            let tree = syntax::parse(&text);
            Some((text, tree))
        });
        let Some((text, tree)) = read else {
            return (String::new(), None);
        };
        let mut node = tree.root_node().descendant_for_byte_range(offset, offset);
        while let Some(n) = node.filter(|n| n.kind() != "field_declaration") {
            node = n.parent();
        }
        let Some(field) = node else {
            return (String::new(), None);
        };
        let description = field
            .prev_sibling()
            .filter(|c| c.kind() == "block_comment")
            .and_then(|c| text.get(c.byte_range())?.strip_prefix("/**")?.strip_suffix("*/"))
            .map(plain_javadoc)
            .unwrap_or_default();
        let value = children(field)
            .filter(|c| c.kind() == "variable_declarator")
            .find(|d| {
                d.child_by_field_name("name")
                    .is_some_and(|n| &text[n.byte_range()] == name)
            })
            .and_then(|d| d.child_by_field_name("value"));
        (description, value.and_then(|v| default_of(v, text)))
    }
}

/// A field's value as the configuration would write it.
fn default_of(value: Node, text: &str) -> Option<String> {
    let written = &text[value.byte_range()];
    match value.kind() {
        "string_literal" => Some(written.trim_matches('"').to_owned()),
        "true" | "false" | "decimal_floating_point_literal" => Some(written.to_owned()),
        "decimal_integer_literal" | "hex_integer_literal" => {
            Some(written.trim_end_matches(['L', 'l']).to_owned())
        }
        // An enum constant: `Mode.CONSOLE`.
        "field_access" => {
            let last = written.rsplit('.').next()?;
            let is_constant = last
                .chars()
                .all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_');
            is_constant.then(|| last.to_lowercase().replace('_', "-"))
        }
        // `Duration.ofSeconds(30)` is written `30s`.
        "method_invocation" => {
            let (object, method) = (
                value.child_by_field_name("object")?,
                value.child_by_field_name("name")?,
            );
            let unit = match (&text[object.byte_range()], &text[method.byte_range()]) {
                ("Duration", "ofMillis") => "ms",
                ("Duration", "ofSeconds") => "s",
                ("Duration", "ofMinutes") => "m",
                ("Duration", "ofHours") => "h",
                ("Duration", "ofDays") => "d",
                ("DataSize", "ofBytes") => "B",
                ("DataSize", "ofKilobytes") => "KB",
                ("DataSize", "ofMegabytes") => "MB",
                ("DataSize", "ofGigabytes") => "GB",
                _ => return None,
            };
            let arguments = value.child_by_field_name("arguments")?;
            let amount = children(arguments).find(|c| c.is_named())?;
            matches!(amount.kind(), "decimal_integer_literal")
                .then(|| format!("{}{unit}", text[amount.byte_range()].trim_end_matches(['L', 'l'])))
        }
        _ => None,
    }
}

/// Adds the fields of a class, and those of the classes of its fields.
fn add_class(
    out: &mut Metadata,
    graph: Graph,
    entry: &TypeEntry,
    prefix: &str,
    texts: &mut Texts,
    above: &mut Vec<String>,
) {
    let Some(path) = source_path(entry) else {
        return;
    };
    if above.contains(&entry.decl.name) || above.len() > 8 {
        return;
    }
    above.push(entry.decl.name.clone());
    let path: Arc<Path> = Arc::from(path);
    let inherits = entry
        .decl
        .superclass
        .as_ref()
        .is_some_and(|s| s.name != "Object" && s.name != "java.lang.Object");
    out.groups.push(Group {
        name: prefix.to_owned(),
        source: Source::Code {
            path: path.clone(),
            offset: entry.decl.span.offset as usize,
            length: entry.decl.simple_name().len(),
        },
        // What a class of a library adds is not known.
        is_closed: !inherits,
    });
    for m in &entry.decl.members {
        if m.kind != MemberKind::Field || m.flags.contains(Flags::STATIC) {
            continue;
        }
        let name = format!("{prefix}.{}", dashed(&m.name));
        let ty = graph.canonicalize(&m.ty, entry, &[]);
        if let Some(inner) = bean(graph, &ty) {
            add_class(out, graph, &inner, &name, texts, above);
            continue;
        }
        let offset = m.span.offset as usize;
        let (description, default) = texts.field(&path, offset, &m.name);
        out.properties.push(Property {
            name,
            ty: type_text(&ty),
            description,
            default,
            deprecation: None,
            source: Source::Code {
                path: path.clone(),
                offset,
                length: m.name.len(),
            },
        });
    }
    above.pop();
}

/// A class of the project whose fields are properties of their own.
fn bean(graph: Graph, ty: &TypeRef) -> Option<TypeEntry> {
    if !ty.args.is_empty() || ty.dims > 0 || ty.is_primitive() || ty.name.starts_with("java.") {
        return None;
    }
    let entry = graph.types.find(&ty.name)?;
    let is_class = entry.decl.kind == TypeKind::Class;
    (is_class && matches!(entry.origin, Origin::Source { .. })).then_some(entry)
}

/// A type the way the metadata writes it: `java.util.List<java.lang.String>`.
pub fn type_text(ty: &TypeRef) -> String {
    let mut out = ty.name.clone();
    if !ty.args.is_empty() {
        let args: Vec<_> = ty.args.iter().map(type_text).collect();
        out = format!("{out}<{}>", args.join(","));
    }
    out + &"[]".repeat(ty.dims as usize)
}

/// `maxActive` as Spring writes it: `max-active`.
pub fn dashed(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for c in name.chars() {
        if c == '_' || c == '-' {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        } else if c.is_uppercase() {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A key that an annotation reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Placeholder {
    pub name: String,
    pub key: Range<usize>,
    pub default: Option<String>,
    /// The type of what is annotated, if it can be seen.
    pub ty: String,
}

/// The `${key:default}` of each `@Value`.
pub fn values_in(text: &str) -> Vec<Placeholder> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("@Value(") {
        let start = from + found + "@Value(".len();
        let end = closing(text, start).unwrap_or(text.len());
        let ty = declared_type(&text[(end + 1).min(text.len())..]);
        for (key, default) in placeholders(&text[start..end]) {
            let name = text[start + key.start..start + key.end].trim();
            if name.is_empty() || name.contains(char::is_whitespace) {
                continue;
            }
            out.push(Placeholder {
                name: name.to_owned(),
                key: start + key.start..start + key.end,
                default,
                ty: ty.clone(),
            });
        }
        from = end;
    }
    out
}

/// Where the parenthesis closes that was opened just before `start`.
fn closing(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' && bytes[i] != b'\n' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' => depth += 1,
            b')' if depth == 0 => return Some(i),
            b')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The keys of `${key:default}` in a text, with their defaults. Those in a
/// default count too.
pub fn placeholders(text: &str) -> Vec<(Range<usize>, Option<String>)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(found) = text[i..].find("${") {
        let start = i + found + 2;
        let (mut depth, mut j) = (0, start);
        let (mut colon, mut end) = (None, None);
        while j < bytes.len() {
            match bytes[j] {
                b'{' if bytes[j - 1] == b'$' => depth += 1,
                b'}' if depth == 0 => {
                    end = Some(j);
                    break;
                }
                b'}' => depth -= 1,
                b':' if depth == 0 && colon.is_none() => colon = Some(j),
                b'"' | b'\n' => break,
                _ => {}
            }
            j += 1;
        }
        let Some(end) = end else {
            break;
        };
        let key_end = colon.unwrap_or(end);
        out.push((start..key_end, colon.map(|c| text[c + 1..end].to_owned())));
        i = key_end;
    }
    out
}

/// The type of the field or parameter after an annotation, as written.
fn declared_type(after: &str) -> String {
    let mut rest = after;
    loop {
        rest = rest.trim_start();
        if let Some(annotation) = rest.strip_prefix('@') {
            let name = annotation
                .find(|c: char| !(c.is_alphanumeric() || c == '.' || c == '_'))
                .unwrap_or(annotation.len());
            rest = annotation[name..].trim_start();
            if rest.starts_with('(') {
                let Some(end) = closing(rest, 1) else {
                    return String::new();
                };
                rest = &rest[end + 1..];
            }
            continue;
        }
        let word = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if !matches!(
            &rest[..word],
            "private" | "protected" | "public" | "static" | "final" | "transient" | "volatile"
        ) {
            break;
        }
        rest = &rest[word..];
    }
    let mut depth = 0;
    let mut end = rest.len();
    for (i, c) in rest.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            c if c.is_alphanumeric() || matches!(c, '.' | '_' | '$' | '[' | ']') => {}
            ' ' | ',' | '?' if depth > 0 => {}
            _ => {
                end = i;
                break;
            }
        }
    }
    let written = rest[..end].trim();
    match written {
        "String" | "Integer" | "Long" | "Boolean" | "Double" | "Float" | "Short" | "Byte" | "Character" => {
            format!("java.lang.{written}")
        }
        _ => written.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_dashed() {
        assert_eq!(dashed("maxActive"), "max-active");
        assert_eq!(dashed("url"), "url");
        assert_eq!(dashed("base_url"), "base-url");
        assert_eq!(dashed("ssl2Enabled"), "ssl2-enabled");
    }

    #[test]
    fn placeholders_are_found() {
        let text = "\"${a.b:x}-${c:${d}}\"";
        let found: Vec<_> = placeholders(text)
            .into_iter()
            .map(|(r, d)| (text[r].to_owned(), d))
            .collect();
        assert_eq!(
            found,
            [
                ("a.b".to_owned(), Some("x".to_owned())),
                ("c".to_owned(), Some("${d}".to_owned())),
                ("d".to_owned(), None)
            ]
        );
    }

    #[test]
    fn values_and_their_types() {
        let text = "class A {\n    @Value(\"${jwt.secret}\")\n    private String secret;\n    @Value(\"${jwt.ttl:86400}\") @Nullable private final Long ttl;\n    A(@Value(\"${ai.url:http://x}\") String url, @Value(\"#{${n:1} + 1}\") int n) {}\n}\n";
        let found = values_in(text);
        let shown: Vec<_> = found
            .iter()
            .map(|p| (p.name.as_str(), p.default.as_deref(), p.ty.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("jwt.secret", None, "java.lang.String"),
                ("jwt.ttl", Some("86400"), "java.lang.Long"),
                ("ai.url", Some("http://x"), "java.lang.String"),
                ("n", Some("1"), "int")
            ]
        );
        assert_eq!(&text[found[0].key.clone()], "jwt.secret");
    }
}
