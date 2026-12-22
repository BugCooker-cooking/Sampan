//! Safe delete and the on-demand unused private declaration inspection.
//! The inspection is a cheap candidate search. Safe delete independently
//! resolves references and always rechecks the proposed change on apply.
use super::*;
use rayon::prelude::*;

fn implicit(m: &Member) -> bool {
    !m.annotations.is_empty()
        || m.flags.intersects(Flags::GENERATED | Flags::ABSTRACT)
        || matches!(
            m.name.as_str(),
            "main"
                | "serialVersionUID"
                | "serialPersistentFields"
                | "readObject"
                | "writeObject"
                | "readObjectNoData"
                | "readResolve"
                | "writeReplace"
                | "finalize"
        )
        || !matches!(m.kind, MemberKind::Field | MemberKind::Method)
}

fn decorated(decl: &TypeDecl) -> bool {
    !decl.annotations.is_empty() || decl.members.iter().any(|m| m.flags.contains(Flags::GENERATED))
}

// A field declaration can declare several names. Removing the entire
// declaration or an initializer that does work would not be a safe fix.
fn whole(node: Node) -> Check<Node> {
    match node.kind() {
        "variable_declarator" => {
            let parent = node.parent().ok_or(Issue::Unsupported)?;
            if !matches!(parent.kind(), "field_declaration" | "local_variable_declaration")
                || children(parent)
                    .filter(|n| n.kind() == "variable_declarator")
                    .count()
                    != 1
                || !parent
                    .parent()
                    .is_some_and(|p| matches!(p.kind(), "class_body" | "enum_body_declarations" | "block"))
            {
                return Err(Issue::Unsupported.into());
            }
            if node
                .child_by_field_name("value")
                .is_some_and(|value| !pure(value))
            {
                return Err(Issue::SideEffects.into());
            }
            Ok(parent)
        }
        "method_declaration" => Ok(node),
        _ if syntax::type_kind(node).is_some() => Ok(node),
        _ => Err(Issue::Unsupported.into()),
    }
}

fn extent(node: Node, text: &str) -> Range<usize> {
    let mut range = node.byte_range();
    if let Some(doc) = node.prev_named_sibling()
        && doc.kind() == "block_comment"
        && text_of(doc, text).starts_with("/**")
        && text[doc.end_byte()..range.start].trim().is_empty()
    {
        range.start = doc.start_byte();
    }
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[range.end..]
        .find('\n')
        .map_or(text.len(), |i| range.end + i + 1);
    if text[start..range.start].trim().is_empty() && text[range.end..end].trim().is_empty() {
        start..end
    } else {
        range
    }
}

fn implicit_uses(target: &Target, snapshot: &Snapshot) -> Check<()> {
    match &target.symbol {
        Symbol::Member(f) => {
            let m = f.member();
            if implicit(m) || decorated(&f.owner.decl) {
                return Err(Issue::Framework.into());
            }
            let group = family(snapshot, f);
            if group.members.len() != 1 || !group.library.is_empty() {
                return Err(Issue::Hierarchy.into());
            }
        }
        Symbol::Type(t) => {
            let decl = &t.decl;
            if !decl.annotations.is_empty()
                || crate::index::has_main(decl)
                || decl.members.iter().any(|m| !m.annotations.is_empty())
            {
                return Err(Issue::Framework.into());
            }
            if snapshot.index.named(&decl.name).len() != 1 {
                return Err(Issue::Uncertain.into());
            }
        }
        Symbol::Local { .. } => {}
        _ => return Err(Issue::Unsupported.into()),
    }
    Ok(())
}

fn usages(project: &Project, snapshot: &Snapshot, target: &Target, removing: &Range<usize>) -> Check<()> {
    let local = matches!(target.symbol, Symbol::Local { .. });
    let private = matches!(&target.symbol,Symbol::Member(f) if f.member().flags.contains(Flags::PRIVATE));
    let literal = format!("\"{}\"", target.name);
    let canonical = match &target.symbol {
        Symbol::Type(t) => Some(t.decl.name.as_str()),
        _ => None,
    };
    let mut places = Vec::new();
    let mut uncertain = Vec::new();
    let mut paths: Vec<_> = snapshot.index.files().collect();
    paths.sort();
    for path in paths {
        if local && *path != target.path {
            continue;
        }
        let java = snapshot.index.unit(path).is_some();
        if !java && !is_readable(path) {
            continue;
        }
        if canonical.is_some_and(|name| path.file_name().is_some_and(|f| f == name)) {
            return Err(Issue::Framework.into());
        }
        let text = source(project, path)?;
        if !text.contains(&target.name) {
            continue;
        }
        let included = |r: &Range<usize>| *path != target.path || !removing.contains(&r.start);
        let at = |range| usage(&path.to_string_lossy(), &text, range);
        if !java {
            // In resources even references that the Java resolver cannot
            // understand (Spring expressions, XML method names) matter.
            if let Some(name) = canonical {
                for range in qualified(&text, name) {
                    places.push(at(range));
                }
            }
            if let Some((start, _)) = text.match_indices(&literal).next() {
                uncertain.push(at(start + 1..start + 1 + target.name.len()));
            }
            if (foreign_code(path)
                || path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("xml")))
                && let Some(r) = possible_use(&text, &target.name)
            {
                uncertain.push(at(r));
            }
            continue;
        }
        if !local {
            for (start, _) in text.match_indices(&literal) {
                let r = start + 1..start + 1 + target.name.len();
                if included(&r) {
                    uncertain.push(at(r));
                }
            }
            if let Some(name) = canonical {
                for r in qualified(&text, name) {
                    if included(&r) {
                        places.push(at(r));
                    }
                }
            }
        }
        if private && *path != target.path {
            continue;
        }
        let document = Document::new(snapshot, path, text.to_string(), false);
        let analysis = document.analysis();
        each_identifier(document.tree.root_node(), &text, &target.name, &mut |id| {
            let range = id.byte_range();
            if !included(&range) {
                return;
            }
            match analysis.symbol(id) {
                Some(symbol) if Thing::of(&symbol, path) == target.thing => places.push(at(range)),
                None | Some(Symbol::Package(_)) => uncertain.push(at(range)),
                _ => {}
            }
        });
        if !local && text.contains("/**") {
            for reference in analysis.doc_references() {
                if included(&reference.range) && Thing::of(&reference.symbol, path) == target.thing {
                    places.push(at(reference.range));
                }
            }
        }
        if places.len() + uncertain.len() >= 200 {
            break;
        }
    }
    if !places.is_empty() {
        places.sort_by_key(|place| (place.path.clone(), place.span.offset));
        places.dedup_by(|a, b| {
            a.path == b.path && a.span.line == b.span.line && a.span.end_column == b.span.end_column
        });
        return Err(Blocked {
            issue: Issue::InUse,
            places,
        });
    }
    if !uncertain.is_empty() {
        return Err(Blocked {
            issue: Issue::Uncertain,
            places: uncertain,
        });
    }
    Ok(())
}

pub(super) fn plan(project: &Project, snapshot: &Snapshot, target: &Target) -> Check<Plan> {
    let tree = syntax::parse(&target.text);
    let root = tree.root_node();
    if root.has_error() {
        return Err(Issue::Syntax.into());
    }
    let declaration = whole(target.declaration(root)?)?;
    implicit_uses(target, snapshot)?;
    let range = extent(declaration, &target.text);
    usages(project, snapshot, target, &range)?;
    if declaration.parent() == Some(root)
        && children(root).filter(|n| syntax::type_kind(*n).is_some()).count() == 1
    {
        if !matches!(target.symbol, Symbol::Type(_)) || !target.path.extension().is_some_and(|x| x == "java")
        {
            return Err(Issue::Unsupported.into());
        }
        return Ok(Plan::Remove(target.path.to_path_buf(), target.text.clone()));
    }
    let mut changes = Changes::default();
    changes.files.insert(
        target.path.to_path_buf(),
        (target.text.clone(), vec![Edit::new(range, "")]),
    );
    trial(snapshot, &mut changes)?;
    Ok(Plan::Edit(changes))
}

pub(super) fn unused(project: &Project, snapshot: &Snapshot, only: Option<&Path>) -> Vec<Location> {
    let candidates: Vec<_> = snapshot
        .index
        .java_files()
        .filter(|(p, _)| only.is_none_or(|f| f == p.as_ref()))
        .collect();
    let mut result: Vec<_> = candidates
        .par_iter()
        .flat_map_iter(|(path, unit)| {
            let possible = unit
                .types
                .iter()
                .filter(|t| !decorated(t))
                .flat_map(|t| {
                    t.members
                        .iter()
                        .filter(|m| m.flags.contains(Flags::PRIVATE) && !implicit(m))
                        .map(move |m| (t, m))
                })
                .collect::<Vec<_>>();
            if possible.is_empty() {
                return Vec::new();
            }
            let Ok(text) = source(project, path) else {
                return Vec::new();
            };
            let tree = syntax::parse(&text);
            let root = tree.root_node();
            if root.has_error() {
                return Vec::new();
            }
            possible
                .into_iter()
                .filter_map(|(owner, m)| {
                    let start = m.span.offset as usize;
                    let range = start..start + m.name.len();
                    if text.get(range.clone()) != Some(m.name.as_str()) {
                        return None;
                    }
                    let declaration = identifier(root, range).ok()?.parent()?;
                    whole(declaration).ok()?;
                    // Even a textual mention in a comment, method reference, or
                    // reflective string is enough to suppress this suggestion.
                    if text
                        .match_indices(&m.name)
                        .any(|(at, _)| at != start && word(&text, at..at + m.name.len()))
                    {
                        return None;
                    }
                    Some(Location {
                        path: path.to_string_lossy().into_owned(),
                        library_type: None,
                        span: m.span,
                        title: if m.kind.is_callable() {
                            format!("{}()", m.name)
                        } else {
                            m.name.clone()
                        },
                        container: owner.name.clone(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect();
    result.sort_by(|a, b| (&a.path, a.span.offset).cmp(&(&b.path, b.span.offset)));
    result
}

fn word(text: &str, range: Range<usize>) -> bool {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    !text[..range.start].chars().next_back().is_some_and(part)
        && !text[range.end..].chars().next().is_some_and(part)
}
