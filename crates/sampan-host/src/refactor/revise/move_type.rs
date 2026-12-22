//! Move one top-level compilation unit within its current source root.
//! Resolve dependencies in both directions and verify the resulting bindings.
use super::*;
use crate::index::source_path;
use sampan_java::types::TypeEntry;
use std::collections::BTreeSet;

struct Moving<'a> {
    target: &'a Target,
    old: &'a str,
    new: &'a str,
    entry: &'a TypeEntry,
    full: String,
    empty_old: bool,
}

struct Binding {
    range: Range<usize>,
    before: Thing,
}

fn valid_part(s: &str) -> bool {
    let upper = s.to_ascii_uppercase();
    syntax::is_name(s)
        && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
}

fn destination(project: &Project, path: &Path, old: &str, new: &str) -> Check<PathBuf> {
    let mut root = path.parent().ok_or(Issue::Unsupported)?;
    if !old.is_empty() {
        for part in old.split('.').rev() {
            if !root.file_name().is_some_and(|n| n == part) {
                return Err(Issue::Unsupported.into());
            }
            root = root.parent().ok_or(Issue::Unsupported)?;
        }
    }
    if !root.starts_with(&project.root) {
        return Err(Issue::Unsupported.into());
    }
    let mut out = root.to_path_buf();
    for part in new.split('.') {
        out.push(part);
        files::resolve(&project.root, &out.to_string_lossy()).map_err(|_| Issue::Conflict)?;
        if out.is_symlink() || files::is_excluded_dir(&out) || out.exists() && !out.is_dir() {
            return Err(Issue::Conflict.into());
        }
    }
    out.push(path.file_name().ok_or(Issue::Unsupported)?);
    files::resolve(&project.root, &out.to_string_lossy()).map_err(|_| Issue::Conflict)?;
    if out.symlink_metadata().is_ok() {
        return Err(Issue::Conflict.into());
    }
    Ok(out)
}

fn identifiers(root: Node) -> impl Iterator<Item = Node> {
    let mut cursor = root.walk();
    let mut done = false;
    std::iter::from_fn(move || {
        while !done {
            let current = cursor.node();
            if !cursor.goto_first_child() {
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        done = true;
                        break;
                    }
                }
            }
            if matches!(current.kind(), "identifier" | "type_identifier") {
                return Some(current);
            }
        }
        None
    })
}

fn already_imported(doc: &Document, name: &str) -> bool {
    doc.unit.imports.iter().any(|i| {
        !i.is_static
            && (i.path == name || i.wildcard && name.rsplit_once('.').is_some_and(|(p, _)| p == i.path))
    })
}

fn package_edits(doc: &Document, package: Option<&str>, imports: BTreeSet<String>) -> Check<Vec<Edit>> {
    let root = doc.tree.root_node();
    let text = &doc.text;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut edits = Vec::new();
    let mut insert = String::new();
    let at = if let Some(n) = syntax::child_of_kind(root, "package_declaration") {
        let name = children(n)
            .find(|id| matches!(id.kind(), "identifier" | "scoped_identifier"))
            .ok_or(Issue::Unsupported)?;
        if let Some(pkg) = package {
            edits.push(Edit::new(name.byte_range(), pkg));
        }
        // Keep a trailing package comment on its own line.
        let tail = &text[n.end_byte()..];
        if tail.trim_start_matches([' ', '\t']).starts_with("//") {
            n.end_byte() + tail.find('\n').unwrap_or(tail.len())
        } else {
            n.end_byte()
        }
    } else {
        if let Some(pkg) = package {
            insert.push_str(&format!("package {pkg};{newline}{newline}"));
        }
        children(root)
            .find(|n| !n.is_extra())
            .map_or(0, |n| n.start_byte())
    };
    if !imports.is_empty() {
        if syntax::child_of_kind(root, "package_declaration").is_some() {
            insert.push_str(newline);
        }
        for name in imports {
            if !insert.is_empty() && !insert.ends_with(newline) {
                insert.push_str(newline);
            }
            insert.push_str(&format!("import {name};"));
        }
        if syntax::child_of_kind(root, "package_declaration").is_none() {
            insert.push_str(&format!("{newline}{newline}"));
        }
    }
    if !insert.is_empty() {
        edits.push(Edit::new(at..at, insert));
    }
    Ok(edits)
}

impl Moving<'_> {
    fn qualified_edits(&self, text: &str) -> Vec<Edit> {
        if self.old.is_empty() {
            return Vec::new();
        }
        qualified(text, &self.entry.decl.name)
            .into_iter()
            .map(|r| Edit::new(r, self.full.clone()))
            .collect()
    }

    // Replace only the package part of a resolved type. Keep the identifier
    // itself available for verification in the candidate tree. A field access,
    // comment or literal can have the exact same spelling as a qualified type.
    fn prefix(&self, id: Node, text: &str) -> Option<Range<usize>> {
        let parent = id.parent()?;
        if self.old.is_empty()
            || !matches!(
                parent.kind(),
                "scoped_identifier" | "scoped_type_identifier" | "field_access"
            )
        {
            return None;
        }
        let start = parent.start_byte();
        let spelled = &text[start..id.end_byte()];
        (start < id.start_byte()
            && spelled
                .chars()
                .filter(|c| !c.is_whitespace())
                .eq(self.entry.decl.name.chars()))
        .then_some(start..id.start_byte())
    }

    fn java(
        &self,
        snapshot: &Snapshot,
        path: &Arc<Path>,
        text: &str,
        edits: &mut Vec<Edit>,
    ) -> Check<Vec<Binding>> {
        let moving = path == &self.target.path;
        let doc = Document::new(snapshot, path, text.to_owned(), false);
        let root = doc.tree.root_node();
        let analysis = doc.analysis();
        let mut imports = BTreeSet::new();
        let mut checks = Vec::new();
        // javac rejects an import of a package that no longer exists, even
        // when the importing file never used the type. Leave other packages
        // and imports with inline comments alone.
        if self.empty_old
            && doc
                .unit
                .imports
                .iter()
                .any(|i| !i.is_static && i.wildcard && i.path == self.old)
        {
            let expected = format!("import{}.*;", self.old);
            let old_count = edits.len();
            for node in children(root).filter(|n| n.kind() == "import_declaration") {
                if text_of(node, text)
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .eq(expected.chars())
                {
                    let mut range = node.byte_range();
                    if range.start == 0 || text[..range.start].ends_with('\n') {
                        let tail = &text[range.end..];
                        range.end += if tail.starts_with("\r\n") {
                            2
                        } else {
                            usize::from(tail.starts_with('\n'))
                        };
                    }
                    edits.push(Edit::new(range, ""));
                }
            }
            if edits.len() == old_count {
                return Err(Issue::Uncertain.into());
            }
        }
        let sees_new = doc.unit.package == self.new
            || doc
                .unit
                .imports
                .iter()
                .any(|i| !i.is_static && i.wildcard && i.path == self.new);
        if moving && children(root).filter(|n| syntax::type_kind(*n).is_some()).count() != 1 {
            return Err(Issue::Unsupported.into());
        }
        for id in identifiers(root) {
            let simple = text_of(id, text);
            let direct = simple == self.target.name;
            if !moving && !direct && doc.unit.package != self.old {
                continue;
            }
            let prefix = direct.then(|| self.prefix(id, text)).flatten();
            let Some(symbol) = analysis.symbol(id) else {
                if direct && (id.kind() == "type_identifier" || prefix.is_some()) {
                    return Err(Issue::Uncertain.at(path, text, id.byte_range()));
                }
                continue;
            };
            let (owner, member) = match &symbol {
                Symbol::Type(t) => (t, None),
                Symbol::Member(f) => (&f.owner, Some(f.member())),
                Symbol::Package(_) if prefix.is_some() => {
                    return Err(Issue::Uncertain.at(path, text, id.byte_range()));
                }
                _ => continue,
            };
            let owned = source_path(owner) == Some(&self.target.path);
            let in_old = owner.unit().is_some_and(|u| u.package == self.old);
            if !moving && !owned && !direct {
                continue;
            }
            let through_move = owned != moving && in_old;
            if through_move
                && (!owner.decl.flags.contains(Flags::PUBLIC)
                    || member.is_some_and(|m| !m.flags.contains(Flags::PUBLIC) && !owner.decl.is_interface()))
            {
                return Err(Issue::Inaccessible.at(path, text, id.byte_range()));
            }
            let names_type = member.is_none_or(|m| m.kind == MemberKind::Constructor);
            let spelled = prefix.is_some()
                || text[..id.end_byte()].ends_with(&owner.decl.name) && owner.decl.name.contains('.');
            if names_type
                && owned
                && let Some(range) = prefix
            {
                edits.push(Edit::new(range, format!("{}.", self.new)));
            }
            if sees_new
                && direct
                && names_type
                && !owned
                && !spelled
                && !doc
                    .unit
                    .imports
                    .iter()
                    .any(|i| !i.is_static && !i.wildcard && i.path == owner.decl.name)
                && doc.unit.imports.iter().any(|i| {
                    !i.is_static
                        && i.wildcard
                        && owner
                            .decl
                            .name
                            .rsplit_once('.')
                            .is_some_and(|(p, _)| i.path == p && p != doc.unit.package)
                })
            {
                // A new same-package declaration can shadow an on-demand
                // import. Two on-demand imports can also become ambiguous.
                return Err(Issue::Uncertain.at(path, text, id.byte_range()));
            }
            if names_type && through_move && !spelled {
                if owned
                    && direct
                    && doc.unit.package != self.new
                    && !doc
                        .unit
                        .imports
                        .iter()
                        .any(|i| !i.is_static && i.path == self.entry.decl.name)
                    && !already_imported(&doc, &self.full)
                {
                    imports.insert(self.full.clone());
                } else if moving
                    && !owned
                    && simple == owner.decl.simple_name()
                    && !already_imported(&doc, &owner.decl.name)
                {
                    if self.old.is_empty() {
                        return Err(Issue::Inaccessible.at(path, text, id.byte_range()));
                    }
                    imports.insert(owner.decl.name.clone());
                }
            }
            checks.push(Binding {
                range: id.byte_range(),
                before: Thing::of(&symbol, path),
            });
        }
        if moving || !imports.is_empty() {
            edits.extend(package_edits(&doc, moving.then_some(self.new), imports)?);
        }
        if !edits.is_empty() && root.has_error() {
            return Err(Issue::Syntax.into());
        }
        Ok(checks)
    }

    fn verify(
        &self,
        project: &Project,
        changed: &Snapshot,
        changes: &Changes,
        bindings: BTreeMap<Arc<Path>, Vec<Binding>>,
    ) -> Check<()> {
        if changed.index.named(&self.full).len() != 1 {
            return Err(Issue::Conflict.into());
        }
        for (path, checks) in bindings {
            let after = changes
                .moves
                .get(path.as_ref())
                .map_or(path.clone(), |p| Arc::from(p.as_path()));
            let (before, edits): (Arc<str>, &[Edit]) = match changes.files.get(path.as_ref()) {
                Some((text, edits)) => (text.clone(), edits),
                None => (source(project, &path)?, &[]),
            };
            let doc = Document::new(changed, &after, edited(&before, edits), false);
            let analysis = doc.analysis();
            for binding in checks {
                let expected = match binding.before {
                    Thing::Own(p, pos) => {
                        let new_path = changes
                            .moves
                            .get(p.as_ref())
                            .map_or(p.clone(), |p| Arc::from(p.as_path()));
                        let new_pos = changes
                            .files
                            .get(p.as_ref())
                            .map_or(pos, |(_, edits)| shifted(pos as usize, edits) as u32);
                        Thing::Own(new_path, new_pos)
                    }
                    other => other,
                };
                let start = shifted(binding.range.start, edits);
                let symbol = identifier(doc.tree.root_node(), start..start + binding.range.len())
                    .ok()
                    .and_then(|n| analysis.symbol(n));
                if !symbol.is_some_and(|s| Thing::of(&s, &after) == expected) {
                    return Err(Issue::Uncertain.at(&path, &before, binding.range));
                }
            }
        }
        Ok(())
    }
}

pub(super) fn plan(project: &Project, snapshot: &Snapshot, target: &Target, package: &str) -> Check<Plan> {
    let Symbol::Type(entry) = &target.symbol else {
        return Err(Issue::Unsupported.into());
    };
    let unit = entry.unit().ok_or(Issue::Unsupported)?;
    let old = unit.package.as_str();
    if old == package {
        return Err(Issue::Same.into());
    }
    if package.len() > 255 || !package.split('.').all(valid_part) || package.split('.').next() == Some("java")
    {
        return Err(Issue::InvalidName.into());
    }
    if target.path.file_stem().is_none_or(|n| n != target.name.as_str())
        || !target.path.extension().is_some_and(|e| e == "java")
        || snapshot.index.named(&entry.decl.name).len() != 1
        || entry.decl.name
            != if old.is_empty() {
                target.name.clone()
            } else {
                format!("{old}.{}", target.name)
            }
    {
        return Err(Issue::Unsupported.into());
    }
    let empty_old = !old.is_empty()
        && !snapshot
            .index
            .java_files()
            .any(|(p, u)| *p != target.path && u.package == old && !u.types.is_empty())
        && !snapshot.classes.library.archives.iter().any(|archive| {
            archive
                .type_names()
                .any(|name| name.rsplit_once('.').is_some_and(|(package, _)| package == old))
        });
    let moving = Moving {
        target,
        old,
        new: package,
        entry,
        full: format!("{package}.{}", target.name),
        empty_old,
    };
    if !snapshot.index.named(&moving.full).is_empty() {
        return Err(Issue::Conflict.into());
    }
    let mut changes = Changes::default();
    let to = destination(project, &target.path, old, package)?;
    changes.moves.insert(target.path.to_path_buf(), to);
    let mut paths: Vec<_> = snapshot.index.files().collect();
    paths.sort();
    let mut bindings = BTreeMap::new();
    for path in paths {
        let java = snapshot.index.unit(path);
        if java.is_none() && !is_readable(path) {
            continue;
        }
        if path.parent().is_some_and(|d| d.ends_with("META-INF/services"))
            && path.file_name().is_some_and(|n| n == entry.decl.name.as_str())
        {
            return Err(Issue::Framework.into());
        }
        let text = source(project, path)?;
        let imports_old = empty_old
            && java.is_some_and(|unit| {
                unit.imports
                    .iter()
                    .any(|i| !i.is_static && i.wildcard && i.path == old)
            });
        if !imports_old && !text.contains(&target.name) && java.is_none_or(|unit| unit.package != old) {
            continue;
        }
        let mut edits = Vec::new();
        if let Some(unit) = java {
            let checks = moving.java(snapshot, path, &text, &mut edits)?;
            let visible = unit.package == package
                || unit
                    .imports
                    .iter()
                    .any(|i| !i.is_static && i.wildcard && i.path == package);
            if !checks.is_empty() && (!edits.is_empty() || visible) {
                bindings.insert(path.clone(), checks);
            }
        } else if foreign_code(path) {
            if let Some(range) = possible_use(&text, &target.name) {
                return Err(Issue::Uncertain.at(path, &text, range));
            }
        } else {
            edits = moving.qualified_edits(&text);
        }
        if !edits.is_empty() {
            changes.files.insert(path.to_path_buf(), (text, edits));
        }
    }
    if !changes.files.contains_key(target.path.as_ref()) {
        return Err(Issue::Uncertain.into());
    }
    let changed = trial(snapshot, &mut changes)?;
    moving.verify(project, &changed, &changes, bindings)?;
    Ok(Plan::Edit(changes))
}
