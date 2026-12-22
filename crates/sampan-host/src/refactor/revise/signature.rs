//! Change parameters without guessing which calls belong to a method. Keep
//! existing annotations and type spelling, and update bound uses in the body.
use super::*;
use sampan_java::infer::Analysis;
use sampan_java::types::Graph;

pub(super) fn describe(list: Node, text: &str) -> Check<Vec<SignatureParameter>> {
    children(list)
        .enumerate()
        .map(|(i, n)| {
            if n.kind() != "formal_parameter" || n.child_by_field_name("dimensions").is_some() {
                return Err(Issue::Unsupported.into());
            }
            let name = syntax::param_name(n).ok_or(Issue::Unsupported)?;
            let ty = n.child_by_field_name("type").ok_or(Issue::Unsupported)?;
            Ok(SignatureParameter {
                source: Some(i),
                ty: text_of(ty, text).to_owned(),
                name: text_of(name, text).to_owned(),
                value: String::new(),
            })
        })
        .collect()
}

// Insert only typed literal defaults. A name or an expression would have to
// mean the same thing and be safe to evaluate at every call site.
fn valid_default(p: &SignatureParameter, doc: &Document, owner: &str) -> bool {
    let value = p.value.trim();
    if value.is_empty() || value.len() > 1024 || value.contains(['\n', '\r']) || p.ty.len() > 200 {
        return false;
    }
    let code = format!("class C {{ Object v = {value}; }}");
    let tree = syntax::parse(&code);
    let root = tree.root_node();
    let from = "class C { Object v = ".len();
    let Ok(node) = identifier(root, from..from + value.len()) else {
        return false;
    };
    if root.has_error() || !pure(node) || value.contains("\\u") {
        return false;
    }
    let number = value.replace('_', "");
    let integer = number.parse::<i32>().is_ok() && !(number.starts_with('0') && number.len() > 1);
    let long = number
        .strip_suffix(['l', 'L'])
        .is_some_and(|v| v.parse::<i64>().is_ok());
    let decimal = number
        .trim_end_matches(['f', 'F', 'd', 'D'])
        .parse::<f64>()
        .is_ok_and(f64::is_finite);
    match p.ty.as_str() {
        "boolean" => matches!(value, "true" | "false"),
        "char" => node.kind() == "character_literal" && value.chars().count() >= 3,
        "int" => integer,
        "long" => integer || long,
        "double" => integer || long || decimal && number.contains(['.', 'd', 'D', 'f', 'F', 'e', 'E']),
        "float" => integer || long || number.ends_with(['f', 'F']) && decimal,
        "String" | "java.lang.String" => value == "null" || node.kind() == "string_literal",
        name if value == "null" && name.split('.').all(syntax::is_name) => Graph { types: &doc.view }
            .resolve_name(name, &doc.unit, owner)
            .is_some(),
        _ => false,
    }
}

struct Order<'a> {
    params: &'a [SignatureParameter],
    original: Vec<SignatureParameter>,
    /// The new position, if kept, of each original parameter.
    positions: Vec<Option<usize>>,
    calls: bool,
}

impl<'a> Order<'a> {
    fn new(
        params: &'a [SignatureParameter],
        original: Vec<SignatureParameter>,
        doc: &Document,
        owner: &str,
    ) -> Check<Self> {
        if params.len() > 127 {
            return Err(Issue::Limit.into());
        }
        let mut seen = HashSet::new();
        let mut positions = vec![None; original.len()];
        for (index, p) in params.iter().enumerate() {
            if p.name.len() > 256 || !syntax::is_name(&p.name) || !seen.insert(&p.name) {
                return Err(Issue::InvalidName.into());
            }
            if let Some(source) = p.source {
                if source >= original.len()
                    || positions[source].replace(index).is_some()
                    || original[source].ty != p.ty
                {
                    return Err(Issue::InvalidParameter.into());
                }
            } else if !valid_default(p, doc, owner) {
                return Err(Issue::InvalidParameter.into());
            }
        }
        let calls =
            original.len() != params.len() || positions.iter().enumerate().any(|(i, p)| *p != Some(i));
        if !calls && original.iter().zip(params).all(|(a, b)| a.name == b.name) {
            return Err(Issue::Same.into());
        }
        Ok(Self {
            params,
            original,
            positions,
            calls,
        })
    }

    fn declaration(&self, target: &Target, doc: &Document, method: Node, list: Node) -> Check<Vec<Edit>> {
        let nodes: Vec<_> = children(list).collect();
        let mut args = Vec::new();
        for p in self.params {
            if let Some(i) = p.source {
                let n = nodes[i];
                let name = syntax::param_name(n).ok_or(Issue::Unsupported)?;
                args.push(format!(
                    "{}{}{}",
                    &doc.text[n.start_byte()..name.start_byte()],
                    p.name,
                    &doc.text[name.end_byte()..n.end_byte()]
                ));
            } else {
                args.push(format!("{} {}", p.ty, p.name));
            }
        }
        let mut edits = vec![replace_list(list, &doc.text, &nodes, &args)?];
        let analysis = doc.analysis();
        let Some(body) = method.child_by_field_name("body") else {
            return Ok(edits);
        };
        for p in self.params {
            if self.original.iter().any(|old| old.name == p.name) {
                continue;
            }
            let mut risk = None;
            each_identifier(body, &doc.text, &p.name, &mut |n| risk = Some(n.byte_range()));
            if let Some(r) = risk {
                return Err(Issue::Conflict.at(&target.path, &doc.text, r));
            }
        }
        for (i, old) in self.original.iter().enumerate() {
            let new = self.positions[i].map(|pos| self.params[pos].name.as_str());
            if new == Some(&old.name) {
                continue;
            }
            let offset = syntax::param_name(nodes[i]).ok_or(Issue::Uncertain)?.start_byte();
            let mut problem = None;
            each_identifier(
                body,
                &doc.text,
                &old.name,
                &mut |node| match analysis.symbol(node) {
                    Some(Symbol::Local { span, .. }) if span.offset as usize == offset => {
                        if let Some(name) = new {
                            edits.push(Edit::new(node.byte_range(), name));
                        } else {
                            problem =
                                Some(Issue::UsedParameter.at(&target.path, &doc.text, node.byte_range()));
                        }
                    }
                    None => problem = Some(Issue::Uncertain.at(&target.path, &doc.text, node.byte_range())),
                    _ => {}
                },
            );
            if let Some(problem) = problem {
                return Err(problem);
            }
            if let Some(comment) = method.prev_named_sibling()
                && comment.kind() == "block_comment"
                && text_of(comment, &doc.text).starts_with("/**")
            {
                let docstring = text_of(comment, &doc.text);
                for (start, _) in docstring.match_indices("@param") {
                    let rest = docstring[start + 6..].trim_start();
                    if rest.split_whitespace().next() != Some(&old.name) {
                        continue;
                    }
                    let start = comment.end_byte() - rest.len();
                    let range = start..start + old.name.len();
                    let Some(name) = new else {
                        return Err(Issue::UsedParameter.at(&target.path, &doc.text, range));
                    };
                    edits.push(Edit::new(range, name));
                }
            }
        }
        Ok(edits)
    }

    fn arguments(&self, analysis: &Analysis, list: Node, path: &Path) -> Check<Edit> {
        let items: Vec<_> = children(list).collect();
        if self.original.len() != items.len() || items.iter().any(|n| n.is_extra()) {
            return Err(Issue::Uncertain.at(path, analysis.text, list.byte_range()));
        }
        let reversed = !self.params.iter().filter_map(|p| p.source).is_sorted();
        for (i, &n) in items.iter().enumerate() {
            if (reversed || self.positions[i].is_none())
                && !pure(n)
                && !(n.kind() == "identifier" && matches!(analysis.symbol(n), Some(Symbol::Local { .. })))
            {
                return Err(Issue::SideEffects.at(path, analysis.text, n.byte_range()));
            }
        }
        let args = self
            .params
            .iter()
            .map(|p| match p.source {
                Some(i) => text_of(items[i], analysis.text).to_owned(),
                None => p.value.trim().to_owned(),
            })
            .collect::<Vec<_>>();
        replace_list(list, analysis.text, &items, &args)
    }
}

fn replace_list(list: Node, text: &str, nodes: &[Node], args: &[String]) -> Check<Edit> {
    let range = list.start_byte() + 1..list.end_byte() - 1;
    let Some(first) = nodes.first() else {
        return Ok(Edit::new(range, args.join(", ")));
    };
    let last = nodes.last().ok_or(Issue::Uncertain)?;
    let separator = if nodes.len() > 1 {
        &text[first.end_byte()..nodes[1].start_byte()]
    } else {
        ", "
    };
    if separator.trim() != "," {
        return Err(Issue::Unsupported.into());
    }
    let content = if args.is_empty() {
        String::new()
    } else {
        format!(
            "{}{}{}",
            &text[range.start..first.start_byte()],
            args.join(separator),
            &text[last.end_byte()..range.end]
        )
    };
    Ok(Edit::new(range, content))
}

pub(super) fn plan(
    project: &Project,
    snapshot: &Snapshot,
    target: &Target,
    params: &[SignatureParameter],
) -> Check<Plan> {
    let Symbol::Member(found) = &target.symbol else {
        return Err(Issue::Unsupported.into());
    };
    let member = found.member();
    if member.kind != MemberKind::Method
        || member.flags.intersects(Flags::VARARGS | Flags::GENERATED)
        || member.name == "main"
    {
        return Err(Issue::Unsupported.into());
    }
    let doc = Document::new(snapshot, &target.path, target.text.to_string(), false);
    let root = doc.tree.root_node();
    if root.has_error() {
        return Err(Issue::Syntax.into());
    }
    let method = target.declaration(root)?;
    let list = method
        .child_by_field_name("parameters")
        .ok_or(Issue::Unsupported)?;
    let order = Order::new(params, describe(list, &doc.text)?, &doc, &found.owner.decl.name)?;
    if order.calls {
        let group = family(snapshot, found);
        if group.members.len() > 1 || !group.library.is_empty() || member.annotation("Override").is_some() {
            return Err(Issue::Hierarchy.into());
        }
        if found.owner.decl.is_interface() && method.child_by_field_name("body").is_none() {
            return Err(Issue::Functional.into());
        }
        if found
            .owner
            .decl
            .members
            .iter()
            .any(|m| m.kind == MemberKind::Method && m.name == member.name && m.span != member.span)
        {
            return Err(Issue::Conflict.into());
        }
        if !member.annotations.is_empty() {
            return Err(Issue::Framework.into());
        }
    }
    let mut changes = Changes::default();
    let declaration = order.declaration(target, &doc, method, list)?;
    changes
        .files
        .insert(target.path.to_path_buf(), (target.text.clone(), declaration));
    if !order.calls {
        trial(snapshot, &mut changes)?;
        return Ok(Plan::Edit(changes));
    }
    let mut positions = BTreeMap::new();
    let private = member.flags.contains(Flags::PRIVATE);
    let mut paths: Vec<_> = snapshot.index.files().collect();
    paths.sort();
    for path in paths {
        if snapshot.index.unit(path).is_none() {
            if !private && foreign_code(path) {
                let text = source(project, path)?;
                if let Some(range) = possible_use(&text, &target.name) {
                    return Err(Issue::Uncertain.at(path, &text, range));
                }
            }
            continue;
        }
        let path = path.clone();
        let text = source(project, &path)?;
        if !text.contains(&target.name) {
            continue;
        }
        let document = Document::new(snapshot, &path, text.to_string(), false);
        let analysis = document.analysis();
        let mut edits = Vec::new();
        let mut calls = Vec::new();
        let mut problem = None;
        each_identifier(document.tree.root_node(), &text, &target.name, &mut |id| {
            if problem.is_some() {
                return;
            }
            let Some(parent) = id.parent() else {
                return;
            };
            let reference = parent.kind() == "method_reference" && children(parent).next() != Some(id);
            let call = parent.kind() == "method_invocation" && parent.child_by_field_name("name") == Some(id);
            if !call && !reference {
                return;
            }
            let hit = analysis.symbol(id);
            if hit
                .as_ref()
                .is_some_and(|s| Thing::of(s, &path) != target.thing && !matches!(s, Symbol::Package(_)))
            {
                return;
            }
            let error = |issue: Issue| issue.at(&path, &text, id.byte_range());
            if reference {
                problem = Some(error(Issue::MethodReference));
                return;
            }
            if !matches!(hit, Some(Symbol::Member(_))) {
                problem = Some(error(Issue::Uncertain));
                return;
            }
            let Some(list) = parent.child_by_field_name("arguments") else {
                problem = Some(error(Issue::Syntax));
                return;
            };
            match order.arguments(&analysis, list, &path) {
                Ok(edit) => {
                    edits.push(edit);
                    calls.push(id.start_byte());
                }
                Err(e) => problem = Some(e),
            }
        });
        if let Some(problem) = problem {
            return Err(problem);
        }
        if !edits.is_empty() {
            if document.tree.root_node().has_error() {
                return Err(Issue::Syntax.into());
            }
            changes
                .files
                .entry(path.to_path_buf())
                .or_insert((text, Vec::new()))
                .1
                .extend(edits);
            positions.insert(path, calls);
        }
    }
    let changed = trial(snapshot, &mut changes)?;
    // A change may *create* a new override even if the original method was
    // unrelated. Check the candidate hierarchy, including library methods.
    let (text, edits) = &changes.files[target.path.as_ref()];
    let moved = shifted(target.offset, edits);
    let document = Document::new(&changed, &target.path, edited(text, edits), false);
    let Some((_, Symbol::Member(after))) = symbol_at(&document.analysis(), moved) else {
        return Err(Issue::Uncertain.into());
    };
    let expected = Thing::Own(target.path.clone(), moved as u32);
    if Thing::of_member(&after) != expected {
        return Err(Issue::Uncertain.into());
    }
    let group = family(&changed, &after);
    if group.members.len() > 1 || !group.library.is_empty() {
        return Err(Issue::Hierarchy.into());
    }
    for (path, calls) in positions {
        let (text, edits) = &changes.files[path.as_ref()];
        let document = Document::new(&changed, &path, edited(text, edits), false);
        let analysis = document.analysis();
        for at in calls {
            let start = shifted(at, edits);
            let symbol = symbol_at(&analysis, start);
            if !symbol.is_some_and(|(_, s)| Thing::of(&s, &path) == expected) {
                return Err(Issue::Uncertain.at(&path, text, at..at + target.name.len()));
            }
        }
    }
    Ok(Plan::Edit(changes))
}
