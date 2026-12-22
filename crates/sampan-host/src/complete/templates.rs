//! Java live templates and expression postfixes. Text only, with CodeMirror
//! placeholders. No scripts, executable macros, environment or file access.
use super::{Collector, CompletionKind, item};
use crate::{HostError, Result};
use sampan_java::decl::TypeRef;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tree_sitter::Node;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LiveTemplate {
    pub key: String,
    pub body: String,
    /// In a statement block, or at class level.
    pub statement: bool,
}

const CODE: &[(&str, &str)] = &[
    ("sout", "System.out.println(${});"),
    ("serr", "System.err.println(${});"),
    ("souf", "System.out.printf(\"${format}%n\", ${});"),
    ("soutv", "System.out.println(\"${value} = \" + ${value});"),
    ("fori", "for (int ${i} = 0; ${i} < ${n}; ${i}++) {\n\t${}\n}"),
    (
        "itar",
        "for (int ${i} = 0; ${i} < ${array}.length; ${i}++) {\n\t${}\n}",
    ),
    ("iter", "for (${Type} ${item} : ${items}) {\n\t${}\n}"),
    ("ifn", "if (${value} == null) {\n\t${}\n}"),
    ("inn", "if (${value} != null) {\n\t${}\n}"),
    ("thr", "throw new ${IllegalStateException}(${});"),
    (
        "tryc",
        "try {\n\t${}\n} catch (${Exception} ${e}) {\n\tthrow new RuntimeException(${e});\n}",
    ),
];
const MEMBERS: &[(&str, &str)] = &[
    ("psvm", "public static void main(String[] args) {\n\t${}\n}"),
    ("main", "public static void main(String[] args) {\n\t${}\n}"),
    ("psf", "public static final ${Type} ${NAME} = ${};"),
    ("psfi", "public static final int ${NAME} = ${};"),
    ("psfs", "public static final String ${NAME} = \"${}\";"),
];

pub(crate) fn built_in() -> Vec<LiveTemplate> {
    [(CODE, true), (MEMBERS, false)]
        .into_iter()
        .flat_map(|(set, statement)| {
            set.iter().map(move |(key, body)| LiveTemplate {
                key: (*key).to_owned(),
                body: (*body).to_owned(),
                statement,
            })
        })
        .collect()
}

pub(crate) fn validate(templates: &[LiveTemplate]) -> Result<()> {
    let mut seen = HashSet::new();
    let invalid = |t: &LiveTemplate| {
        t.key.is_empty()
            || t.key.len() > 32
            || !t.key.as_bytes()[0].is_ascii_alphabetic()
            || !t.key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            || t.body.trim().is_empty()
            || t.body.contains('\0')
            || t.body.len() > 4096
            || !seen.insert(t.key.clone())
    };
    if templates.len() > 100 || templates.iter().any(invalid) {
        return Err(HostError::invalid("invalid live template"));
    }
    Ok(())
}

pub(super) fn offer(out: &mut Collector, statement: bool, templates: &[LiveTemplate]) {
    if out.typed.is_empty() {
        return;
    }
    let mut add = |key: &str, body: &str| {
        let preview: String = body.lines().next().unwrap_or("").chars().take(56).collect();
        out.add(23, item(key, &preview, CompletionKind::Snippet, body.to_owned()));
    };
    for t in templates.iter().filter(|t| t.statement == statement) {
        add(&t.key, &t.body);
    }
    for (key, body) in if statement { CODE } else { MEMBERS } {
        if !templates.iter().any(|t| t.key == *key) {
            add(key, body);
        }
    }
}

pub(super) fn postfix(
    out: &mut Collector,
    text: &str,
    receiver: Node,
    start: usize,
    tail: &str,
    ty: &TypeRef,
) {
    if ty.is_unknown() || ty.name == "void" || out.has_parens || receiver.end_byte() > start {
        return;
    }
    let raw = &text[receiver.byte_range()];
    if raw.len() > 1024 || raw.contains(['\n', '\r']) || raw.contains("${") || raw.contains("#{") {
        return;
    }
    // Statement templates replace a whole expression statement. Never turn
    // just the right operand of an assignment into a println or a block.
    let previous = text[..receiver.start_byte()].trim_end();
    let following = tail.lines().next().unwrap_or("").trim_start();
    let statement =
        previous.ends_with([';', '{', '}']) && (following.is_empty() || following.starts_with([';', '}']));
    let prefix = text[receiver.start_byte()..start].encode_utf16().count();
    let mut add = |key: &str, body: String| {
        let detail: String = body.lines().next().unwrap_or("").chars().take(56).collect();
        let mut candidate = item(key, &detail, CompletionKind::Snippet, body);
        candidate.replace_before = Some(prefix);
        out.add(-8, candidate);
    };
    if ty.name == "boolean" && ty.dims == 0 {
        add("not", format!("!({raw})"));
        if statement {
            add("if", format!("if ({raw}) {{\n\t${{}}\n}}"));
            add("else", format!("if (!({raw})) {{\n\t${{}}\n}}"));
        }
    }
    if !statement {
        return;
    }
    add("sout", format!("System.out.println({raw});"));
    add("serr", format!("System.err.println({raw});"));
    if !ty.is_primitive() {
        add("nn", format!("if ({raw} != null) {{\n\t${{}}\n}}"));
        add("notnull", format!("if ({raw} != null) {{\n\t${{}}\n}}"));
        add("null", format!("if ({raw} == null) {{\n\t${{}}\n}}"));
    }
    if ty.dims > 0 {
        add(
            "for",
            format!("for (${{Type}} ${{item}} : {raw}) {{\n\t${{}}\n}}"),
        );
    }
}
