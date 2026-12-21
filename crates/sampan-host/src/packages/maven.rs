//! Work only on direct children of project/dependencies and project/repositories.
//! Plugin dependencies, profiles and dependencyManagement have different meanings.
use super::{PackageEntry, Parsed, Patch, indentation};
use crate::{HostError, Result};
use roxmltree::{Document, Node};
use std::ops::Range;

fn document(text: &str) -> Result<Document<'_>> {
    let doc = Document::parse(text).map_err(|e| HostError::invalid(e.to_string()))?;
    let root = doc.root_element();
    if !root.has_tag_name("project") || !text[root.range()].starts_with("<project") {
        return Err(HostError::invalid(
            "expected a Maven project with unprefixed elements",
        ));
    }
    Ok(doc)
}

fn child<'a>(node: Node<'a, 'a>, tag: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| n.has_tag_name(tag))
}

fn get<'a>(node: Node<'a, 'a>, tag: &str) -> &'a str {
    child(node, tag).and_then(|n| n.text()).unwrap_or_default().trim()
}

pub(super) fn read(text: &str) -> Result<Parsed> {
    let doc = document(text)?;
    let mut out = Parsed::default();
    for (section, tag, repository) in [
        ("dependencies", "dependency", false),
        ("repositories", "repository", true),
    ] {
        for block in doc.root_element().children().filter(|n| n.has_tag_name(section)) {
            for node in block.children().filter(|n| n.has_tag_name(tag)) {
                let entry = if repository {
                    PackageEntry {
                        name: get(node, "id").into(),
                        value: get(node, "url").into(),
                        scope: String::new(),
                        repository,
                    }
                } else {
                    let scope = get(node, "scope");
                    PackageEntry {
                        name: format!("{}:{}", get(node, "groupId"), get(node, "artifactId")),
                        value: get(node, "version").into(),
                        scope: if scope.is_empty() { "compile" } else { scope }.into(),
                        repository,
                    }
                };
                // An update must not silently replace e.g. a property holding an
                // endpoint, or turn a system-scoped jar into a different dependency.
                if super::check(&entry, false).is_err() {
                    out.skipped += 1;
                } else {
                    out.entries.push((node.range(), entry));
                }
            }
        }
    }
    Ok(out)
}

fn close_at(text: &str, node: Node) -> Result<usize> {
    let range = node.range();
    text[range.clone()]
        .rfind("</")
        .map(|n| range.start + n)
        .ok_or_else(|| HostError::invalid("cannot insert into this element"))
}

fn field_values(e: &PackageEntry) -> Vec<(&'static str, &str)> {
    if e.repository {
        vec![("id", &e.name), ("url", &e.value)]
    } else {
        let (g, a) = e.name.split_once(':').expect("coordinates have been checked");
        vec![
            ("groupId", g),
            ("artifactId", a),
            ("version", &e.value),
            ("scope", if e.scope == "compile" { "" } else { &e.scope }),
        ]
    }
}

pub(super) fn edit(text: &str, e: &PackageEntry, original: Option<Range<usize>>) -> Result<Patch> {
    let doc = document(text)?;
    let root = doc.root_element();
    let (section, tag) = if e.repository {
        ("repositories", "repository")
    } else {
        ("dependencies", "dependency")
    };
    let unit = root
        .children()
        .filter(Node::is_element)
        .map(|n| indentation(text, n.range().start))
        .find(|s| !s.is_empty())
        .unwrap_or("  ");
    let fields = field_values(e);
    if let Some(range) = original {
        let node = root
            .descendants()
            .find(|n| n.range() == range && n.has_tag_name(tag))
            .ok_or_else(|| HostError::invalid("unknown declaration"))?;
        let mut replacement = text[range.clone()].to_string();
        let mut changes = vec![];
        let mut inserts = String::new();
        let pad = indentation(text, range.start);
        for (field, value) in fields {
            if let Some(n) = child(node, field) {
                if get(node, field) == value
                    || field == "scope" && value.is_empty() && get(node, field) == "compile"
                {
                    continue;
                }
                if n.children().any(|part| !part.is_text()) || n.attributes().len() != 0 {
                    return Err(HostError::invalid("this element must be edited directly"));
                }
                let (r, to) = if value.is_empty() {
                    super::removal(text, n.range())
                } else {
                    (n.range(), format!("<{field}>{value}</{field}>"))
                };
                changes.push((r, to));
            } else if !value.is_empty() {
                inserts.push_str(&format!("{unit}<{field}>{value}</{field}>\n{pad}"));
            }
        }
        if !inserts.is_empty() {
            let at = close_at(text, node)?;
            changes.push((at..at, inserts));
        }
        changes.sort_by_key(|(r, _)| r.start);
        for (r, to) in changes.into_iter().rev() {
            replacement.replace_range(r.start - range.start..r.end - range.start, &to);
        }
        return Ok((range, replacement));
    }
    let section_node = child(root, section);
    let pad = section_node
        .map(|n| indentation(text, n.range().start))
        .filter(|p| !p.is_empty())
        .unwrap_or(unit);
    let mut body = format!("{pad}{unit}<{tag}>\n");
    for (field, value) in fields {
        if !value.is_empty() {
            body.push_str(&format!("{pad}{unit}{unit}<{field}>{value}</{field}>\n"));
        }
    }
    body.push_str(&format!("{pad}{unit}</{tag}>\n"));
    if let Some(block) = section_node {
        let range = block.range();
        if let Some(start) = text[range.clone()].strip_suffix("/>") {
            return Ok((range, format!("{start}>\n{body}{pad}</{section}>")));
        }
        let at = close_at(text, block)?;
        return Ok(insert_before_close(text, at, pad, body));
    }
    let whole = format!("{pad}<{section}>\n{body}{pad}</{section}>\n");
    Ok(insert_before_close(
        text,
        close_at(text, root)?,
        indentation(text, root.range().start),
        whole,
    ))
}

fn insert_before_close(text: &str, at: usize, pad: &str, body: String) -> Patch {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    if text[start..at].trim().is_empty() {
        (start..start, body)
    } else {
        (at..at, format!("\n{body}{pad}"))
    }
}
