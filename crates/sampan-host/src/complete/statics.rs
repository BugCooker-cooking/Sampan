//! Complete a static import and expose the names it brings into scope.
//! Only visit the named owners, never search the class path for methods.

use super::{Collector, CompletionKind, kind_of, scope::Scope};
use sampan_java::decl::*;
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::syntax::text_of;
use sampan_java::types::{Origin, TypeEntry};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

pub(super) fn nested(scope: &Scope, owner: &TypeEntry, importing: bool, out: &mut Collector) {
    let prefix = format!("{}.", owner.decl.name);
    let mut offer = |name: &str| {
        let Some(simple) = name.strip_prefix(&prefix).filter(|s| !s.contains('.')) else {
            return;
        };
        if super::fit(out.typed, simple).is_none() {
            return;
        }
        let Some(entry) = scope.graph.types.find(name) else {
            return;
        };
        let ty = &entry.decl;
        let is_static =
            ty.flags.contains(Flags::STATIC) || ty.kind == TypeKind::Record || owner.decl.is_interface();
        if (!importing || is_static) && scope.visible_type(&entry, importing) {
            out.simple(15, ty.simple_name(), "", kind_of(ty.kind));
        }
    };
    match &owner.origin {
        Origin::Source { unit, .. } => unit.types.iter().for_each(|t| offer(&t.name)),
        Origin::Library { archive } => {
            // The index already holds all binary names. Read class files
            // only for direct nested types in the containing archive.
            let archives = &scope.snapshot.classes.library.archives;
            if let Some(found) = archives.iter().find(|a| a.path == archive.as_ref()) {
                found.type_names().for_each(offer);
            }
        }
    }
}

/// One name imports all overloads. Do not add call parentheses in imports.
pub(super) fn declaration(scope: &Scope, owner: &TypeEntry, out: &mut Collector) {
    if !scope.visible_type(owner, true) {
        return;
    }
    let ty = TypeRef::new(&owner.decl.name);
    for found in scope.graph.members(&ty) {
        let m = found.member();
        if !m.is_static() || !scope.member(&ty, &found, true, false) {
            continue;
        }
        let kind = match m.kind {
            MemberKind::Method => CompletionKind::Method,
            MemberKind::EnumConstant => CompletionKind::Constant,
            _ => CompletionKind::Field,
        };
        out.simple(25, &m.name, owner.decl.simple_name(), kind);
    }
    nested(scope, owner, true, out);
    out.simple(-10, "*", "", CompletionKind::Keyword);
}

pub(super) fn in_scope(scope: &Scope, unit: &SourceUnit, out: &mut Collector) {
    if !unit.imports.iter().any(|i| i.is_static) {
        return;
    }
    let local_methods: HashSet<_> = out
        .items
        .iter()
        .filter(|i| i.kind == CompletionKind::Method)
        .map(|i| i.label.clone())
        .collect();
    // A call can choose among different overloads. A duplicate signature
    // has no unique target even after the arguments have been supplied.
    let mut positions = HashMap::new();
    let mut choices = Vec::new();
    for (found, explicit) in scope.graph.static_imports(&unit.package, &unit.imports, None) {
        let m = found.member();
        if super::fit(out.typed, &m.name).is_none() || m.kind.is_callable() && local_methods.contains(&m.name)
        {
            continue;
        }
        let params = m.kind.is_callable().then(|| {
            m.params
                .iter()
                .map(|p| scope.graph.member_type(&found, &p.ty))
                .collect::<Vec<_>>()
        });
        let index = *positions.entry((m.name.clone(), params)).or_insert(choices.len());
        if index == choices.len() {
            choices.push(Some((found, explicit)));
        } else {
            choices[index] = None;
        }
    }
    for (found, explicit) in choices.into_iter().flatten() {
        out.member(if explicit { 41 } else { 36 }, &found, scope.graph);
    }
}

/// A single import declaration can refer to multiple overloads. Uses in
/// expressions are resolved in Analysis, including the rest of a chain.
pub(crate) fn imported_symbols<'a>(
    analysis: &Analysis<'a>,
    node: Node<'a>,
    normal: Option<&Symbol>,
) -> Option<Vec<Symbol>> {
    let parent = node.parent()?;
    if parent.kind() != "scoped_identifier"
        || parent.child_by_field_name("name") != Some(node)
        || parent.parent()?.kind() != "import_declaration"
    {
        return None;
    }
    let path: String = text_of(parent, analysis.text).split_whitespace().collect();
    let import = analysis
        .unit
        .imports
        .iter()
        .find(|i| i.is_static && !i.wildcard && i.path == path)?;
    let package = &analysis.unit.package;
    if let Some(Symbol::Type(entry)) = normal {
        return (!entry.importable(package)).then(Vec::new);
    }
    Some(
        analysis
            .graph
            .static_imports(package, std::slice::from_ref(import), None)
            .into_iter()
            .map(|(found, _)| Symbol::Member(found))
            .collect(),
    )
}
