//! Ranking signals local to the editor buffer. No persistent usage history
//! or extra classpath scan. Reorder valid results, never invent a candidate.
use super::{CompletionItem, CompletionKind};
use sampan_java::decl::{Flags, TypeRef};
use sampan_java::infer::Analysis;
use std::collections::HashMap;
use tree_sitter::Node;

/// A completion after a dot replaces the last name, but the expected type
/// belongs to the entire expression. Keep ambiguous overloads neutral.
pub(super) fn expected<'a>(analysis: &Analysis<'a>, node: Node<'a>) -> Option<TypeRef> {
    let mut at = node;
    while let Some(parent) = at.parent() {
        match parent.kind() {
            "field_access" if parent.child_by_field_name("field") == Some(at) => at = parent,
            "method_invocation" if parent.child_by_field_name("name") == Some(at) => at = parent,
            "object_creation_expression" if parent.child_by_field_name("type") == Some(at) => at = parent,
            "parenthesized_expression" => at = parent,
            "ternary_expression" if parent.child_by_field_name("condition") != Some(at) => at = parent,
            _ => break,
        }
    }
    let parent = at.parent()?;
    let ty = match parent.kind() {
        "argument_list" => {
            let call = parent.parent()?;
            let args = Analysis::args(call);
            let pos = args.iter().position(|a| *a == at)?;
            let mut choices = analysis
                .overloads(call, pos)
                .into_iter()
                .filter_map(|(found, possible)| {
                    let method = found.member();
                    if !possible || !method.accepts(args.len()) {
                        return None;
                    }
                    if method.flags.contains(Flags::VARARGS) && pos + 1 >= method.params.len() {
                        return Some(TypeRef::unknown());
                    }
                    Some(analysis.graph.member_type(&found, &method.params.get(pos)?.ty))
                });
            let first = choices.next()?;
            if choices.any(|ty| ty != first) {
                return None;
            }
            first
        }
        "if_statement" | "while_statement" | "do_statement" | "ternary_expression"
            if parent.child_by_field_name("condition") == Some(at) =>
        {
            TypeRef::new("boolean")
        }
        "variable_declarator" if parent.child_by_field_name("value") != Some(at) => return None,
        _ => analysis.expected_type(at)?,
    };
    (!ty.is_unknown() && ty.variable().is_none() && ty.name != "void").then_some(ty)
}

/// Only identifiers from syntax nodes count. A repeated name in a comment,
/// string or import must not change the order. Stop well before a large file
/// could make completion noticeably slower.
pub(super) fn prioritize(items: &mut [CompletionItem], text: &str, at: Node, typed: &str) {
    if items.is_empty() {
        return;
    }
    let mut used = HashMap::<&str, i32>::new();
    let end = at.start_byte();
    let start = end.saturating_sub(4096);
    let mut node = at;
    let mut budget = 384;
    while budget > 0 {
        budget -= 1;
        if let Some(prev) = node.prev_named_sibling() {
            node = prev;
            while budget > 0 && node.named_child_count() > 0 {
                budget -= 1;
                let Some(last) = node.named_child(node.named_child_count() as u32 - 1) else {
                    break;
                };
                node = last;
            }
        } else if let Some(parent) = node.parent() {
            node = parent;
            continue;
        } else {
            break;
        }
        if node.end_byte() <= start {
            break;
        }
        if !matches!(node.kind(), "identifier" | "type_identifier") {
            continue;
        }
        let Some(parent) = node.parent() else {
            continue;
        };
        if parent.child_by_field_name("name") == Some(node)
            && !matches!(parent.kind(), "method_invocation" | "method_reference")
        {
            continue;
        }
        let distance = end.saturating_sub(node.start_byte());
        let score = used.entry(&text[node.byte_range()]).or_default();
        *score = (*score + if distance <= 300 { 7 } else { 3 }).min(12);
    }
    for item in items {
        if !typed.is_empty() && item.label == typed {
            item.score += 65;
        }
        if !matches!(item.kind, CompletionKind::Snippet | CompletionKind::Keyword) {
            item.score += used.get(item.label.as_str()).copied().unwrap_or_default();
        }
    }
}
