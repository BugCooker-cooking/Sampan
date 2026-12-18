//! What Javadoc comments refer to.

use crate::decl::*;
use crate::infer::{Analysis, Symbol};
use crate::syntax::{children, param_name, span_of, text_of, type_kind};
use crate::types::TypeEntry;
use std::ops::Range;
use tree_sitter::Node;

/// A name in a comment, and what it stands for.
#[derive(Debug, Clone)]
pub struct DocReference {
    pub range: Range<usize>,
    pub symbol: Symbol,
}

/// Inline tags and block tags that are followed by a reference.
const REFERRING: [&str; 6] = ["link", "linkplain", "value", "see", "throws", "exception"];

impl<'a> Analysis<'a> {
    /// All names in Javadoc comments that stand for something in the code.
    pub fn doc_references(&self) -> Vec<DocReference> {
        let mut out = Vec::new();
        let mut stack = vec![self.tree.root_node()];
        while let Some(node) = stack.pop() {
            if node.kind() == "block_comment" {
                if text_of(node, self.text).starts_with("/**") {
                    self.read_comment(node, &mut out);
                }
            } else {
                stack.extend(children(node));
            }
        }
        out.sort_by_key(|r| r.range.start);
        out
    }

    fn read_comment(&self, comment: Node<'a>, out: &mut Vec<DocReference>) {
        let text = text_of(comment, self.text);
        let documented = comment.next_named_sibling();
        // `#name` in the comment of a class means a member of that class.
        let inside = match documented.filter(|d| type_kind(*d).is_some()) {
            Some(declaration) => declaration.child_by_field_name("name").unwrap_or(comment),
            None => comment,
        };
        let enclosing = self.enclosing_type(inside);
        for (at, _) in text.match_indices('@') {
            let rest = &text[at + 1..];
            let length = rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let after = &rest[length..];
            let gap = after.len() - after.trim_start_matches([' ', '\t']).len();
            if gap == 0 {
                continue;
            }
            let tag = &rest[..length];
            let start = comment.start_byte() + at + 1 + length + gap;
            let what = &after[gap..];
            if tag == "param" {
                out.extend(documented.and_then(|d| self.documented_param(d, what, start)));
            } else if REFERRING.contains(&tag) {
                self.read_reference(what, start, &enclosing, out);
            }
        }
    }

    /// `name` or `<T>` after `@param`.
    fn documented_param(&self, declaration: Node<'a>, what: &str, start: usize) -> Option<DocReference> {
        let is_type = what.starts_with('<');
        let name = word(&what[usize::from(is_type)..]);
        let start = start + usize::from(is_type);
        let range = start..start + name.len();
        if name.is_empty() {
            return None;
        }
        let node = if is_type {
            self.type_param(name, declaration)?
        } else {
            let params = declaration.child_by_field_name("parameters")?;
            children(params)
                .filter_map(param_name)
                .find(|n| text_of(*n, self.text) == name)?
        };
        Some(DocReference {
            range,
            symbol: self.symbol(node)?,
        })
    }

    /// `com.acme.Order.Item#add(String, int)`, where each part can be missing.
    fn read_reference(&self, what: &str, start: usize, enclosing: &str, out: &mut Vec<DocReference>) {
        let type_end = what.find(|c: char| !is_part(c) && c != '.').unwrap_or(what.len());
        let path = &what[..type_end];
        let named = self.read_type_name(path, start, enclosing, out);
        let Some(rest) = what[type_end..].strip_prefix('#') else {
            return;
        };
        let owner = match path {
            "" => self.graph.types.find(enclosing),
            _ => named,
        };
        let name = word(rest);
        let at = start + type_end + 1;
        let args = rest[name.len()..]
            .strip_prefix('(')
            .and_then(|a| a.split_once(')'))
            .map(|(a, _)| a);
        if let Some(args) = args {
            let mut from = at + name.len() + 1;
            for arg in args.split(',') {
                let blank = arg.len() - arg.trim_start().len();
                let ty = arg.trim_start();
                let end = ty.find(|c: char| !is_part(c) && c != '.').unwrap_or(ty.len());
                self.read_type_name(&ty[..end], from + blank, enclosing, out);
                from += arg.len() + 1;
            }
        }
        let count = args.map(|a| {
            if a.trim().is_empty() {
                0
            } else {
                a.split(',').count()
            }
        });
        let symbol = owner.and_then(|o| self.documented_member(&o, name, count));
        out.extend(symbol.map(|symbol| DocReference {
            range: at..at + name.len(),
            symbol,
        }));
    }

    /// Adds every part of a name that is a type, and returns the last one.
    fn read_type_name(
        &self,
        path: &str,
        start: usize,
        enclosing: &str,
        out: &mut Vec<DocReference>,
    ) -> Option<TypeEntry> {
        let path = path.trim_end_matches('.');
        let mut from = 0;
        let mut last = None;
        for part in path.split('.').filter(|p| !p.is_empty()) {
            let end = from + part.len();
            last = self.graph.resolve_name(&path[..end], self.unit, enclosing);
            out.extend(last.clone().map(|entry| DocReference {
                range: start + from..start + end,
                symbol: Symbol::Type(entry),
            }));
            from = end + 1;
        }
        last
    }

    fn documented_member(&self, owner: &TypeEntry, name: &str, args: Option<usize>) -> Option<Symbol> {
        if name.is_empty() {
            return None;
        }
        if name == owner.decl.simple_name() {
            return Some(Symbol::Type(owner.clone()));
        }
        let ty = TypeRef::new(owner.decl.name.clone());
        let field = args.is_none().then(|| self.graph.field(&ty, name)).flatten();
        field
            .or_else(|| {
                let methods = self.graph.methods(&ty, name);
                let same = |n: usize| methods.iter().find(|m| m.member().params.len() == n).cloned();
                args.map_or_else(|| methods.first().cloned(), same)
            })
            .map(Symbol::Member)
    }
}

impl Analysis<'_> {
    /// A name in a comment at or directly before a byte offset.
    pub fn doc_reference_at(&self, offset: usize) -> Option<(Span, Symbol)> {
        let node = self.tree.root_node().descendant_for_byte_range(offset, offset)?;
        if node.kind() != "block_comment" {
            return None;
        }
        let mut found = Vec::new();
        self.read_comment(node, &mut found);
        let hit = found
            .into_iter()
            .find(|r| r.range.start <= offset && offset <= r.range.end)?;
        // Comments have several lines, but a name is in one of them.
        let whole = span_of(node, self.text);
        let before = &self.text[node.start_byte()..hit.range.start];
        let line = before.matches('\n').count() as u32;
        let units = |s: &str| s.encode_utf16().count() as u32;
        let column = match before.rfind('\n') {
            Some(i) => units(&before[i + 1..]),
            None => whole.column + units(before),
        };
        let span = Span {
            line: whole.line + line,
            column,
            end_column: column + units(&self.text[hit.range.clone()]),
            offset: hit.range.start as u32,
        };
        Some((span, hit.symbol))
    }
}

fn is_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn word(text: &str) -> &str {
    let end = text.find(|c: char| !is_part(c)).unwrap_or(text.len());
    &text[..end]
}
