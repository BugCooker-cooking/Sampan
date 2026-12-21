//! A project-local class graph. Resolve references just as navigation does,
//! without counting imports, comments or similarly named library classes.
//! The graph is lazy: only opening the view pays for analysing method bodies.
use crate::files;
use crate::index::{Index, source_path};
use crate::project::{Classes, Project, Snapshot, View};
use crate::search::HitKind;
use parking_lot::Mutex;
use rayon::prelude::*;
use sampan_java::decl::{Flags, SourceUnit, Span};
use sampan_java::infer::{Analysis, Symbol};
use sampan_java::syntax::{parse, span_of, text_of};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Weak};
use tree_sitter::Node;
use ts_rs::TS;

const MAX_SITES: usize = 16;

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassGraph {
    pub nodes: Vec<ClassNode>,
    pub edges: Vec<ClassEdge>,
    pub skipped_files: usize,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassNode {
    pub name: String,
    pub qualified: String,
    pub package: String,
    pub module: String,
    pub test: bool,
    pub kind: HitKind,
    pub path: String,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Relation {
    Extends,
    Implements,
    Uses,
    Calls,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassEdge {
    /// Indices in ClassGraph.nodes. Sites are in the source class.
    pub from: usize,
    pub to: usize,
    pub kind: Relation,
    pub count: usize,
    pub sites: Vec<Span>,
}

struct Cached {
    index: Weak<Index>,
    classes: Weak<Classes>,
    graph: Arc<ClassGraph>,
}

#[derive(Default)]
pub(crate) struct Cache(Mutex<Option<Cached>>);

impl Project {
    pub fn class_graph(&self) -> Arc<ClassGraph> {
        let mut cache = self.relations.0.lock();
        let snap = self.snapshot();
        let index = Arc::downgrade(&snap.index);
        let classes = Arc::downgrade(&snap.classes);
        if let Some(old) = &*cache
            && old.index.ptr_eq(&index)
            && old.classes.ptr_eq(&classes)
        {
            return old.graph.clone();
        }
        let graph = Arc::new(build(&self.root, &snap));
        *cache = Some(Cached {
            index,
            classes,
            graph: graph.clone(),
        });
        graph
    }
}

fn build(root: &Path, snap: &Snapshot) -> ClassGraph {
    let mut nodes = Vec::new();
    let mut names = HashSet::new();
    for entry in snap
        .index
        .types()
        .filter(|e| !e.decl.flags.contains(Flags::GENERATED))
    {
        let (Some(path), Some(unit)) = (source_path(entry), entry.unit()) else {
            continue;
        };
        names.insert(entry.decl.simple_name());
        names.extend(entry.decl.members.iter().map(|m| m.name.as_str()));
        let module = snap.reactor.module_of(path);
        nodes.push(ClassNode {
            name: entry.decl.simple_name().to_owned(),
            qualified: entry.decl.name.clone(),
            package: unit.package.clone(),
            module: module.map(|m| m.name.clone()).unwrap_or_default(),
            test: module.is_some_and(|m| m.test_sources.iter().any(|dir| path.starts_with(dir))),
            kind: entry.decl.kind.into(),
            path: path.to_string_lossy().into_owned(),
            span: entry.decl.span,
        });
    }
    nodes.sort_by(|a, b| (&a.qualified, &a.path).cmp(&(&b.qualified, &b.path)));
    let ids: HashMap<_, _> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| ((n.path.as_str(), n.qualified.as_str()), i))
        .collect();
    let mut files: Vec<_> = snap.index.java_files().collect();
    files.sort_by_key(|(path, _)| *path);
    let per_file = files
        .par_iter()
        .map(|(path, unit)| {
            let path = files::resolve(root, &path.to_string_lossy()).ok()?;
            let source = files::read(&path).ok()?;
            let view = View::new(snap, &path);
            let tree = parse(&source.text);
            let analysis = Analysis::new(&view, &source.text, &tree, unit);
            let mut edges = BTreeMap::new();
            let mut cursor = tree.walk();
            loop {
                let node = cursor.node();
                if matches!(node.kind(), "type_identifier" | "identifier")
                    && names.contains(text_of(node, &source.text))
                    && let Some((from, to, kind)) = relation(&source.path, node, &analysis, unit, &ids, snap)
                {
                    let edge = edges.entry((from, to, kind)).or_insert_with(|| ClassEdge {
                        from,
                        to,
                        kind,
                        count: 0,
                        sites: Vec::new(),
                    });
                    edge.count += 1;
                    if edge.sites.len() < MAX_SITES {
                        edge.sites.push(span_of(node, &source.text));
                    }
                }
                if !matches!(
                    node.kind(),
                    "import_declaration" | "package_declaration" | "line_comment" | "block_comment"
                ) && cursor.goto_first_child()
                {
                    continue;
                }
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        return Some(edges.into_values().collect::<Vec<_>>());
                    }
                }
            }
        })
        .collect::<Vec<_>>();
    let skipped_files = per_file.iter().filter(|x| x.is_none()).count();
    let edges = per_file.into_iter().flatten().flatten().collect();
    ClassGraph {
        nodes,
        edges,
        skipped_files,
    }
}

fn relation<'a>(
    path: &str,
    node: Node<'a>,
    analysis: &Analysis<'a>,
    unit: &SourceUnit,
    ids: &HashMap<(&str, &str), usize>,
    snap: &Snapshot,
) -> Option<(usize, usize, Relation)> {
    let parent = node.parent()?;
    if node.kind() == "identifier"
        && !matches!(
            parent.kind(),
            "method_invocation" | "method_reference" | "field_access" | "marker_annotation" | "annotation"
        )
    {
        return None;
    }
    let enclosing = analysis.enclosing_type(node);
    let from = *ids.get(&(path, enclosing.as_str()))?;
    let (target, kind) = match analysis.symbol(node)? {
        Symbol::Type(t) => (t, type_relation(node)),
        Symbol::Member(m) => {
            let kind = if m.member().kind.is_callable() {
                Relation::Calls
            } else {
                Relation::Uses
            };
            (m.owner, kind)
        }
        _ => return None,
    };
    let name = &target.decl.name;
    let target_path = source_path(&target)?.to_str()?;
    let to = *ids.get(&(target_path, name.as_str()))?;
    if from == to || snap.index.named(name).len() != 1 {
        return None;
    }
    // A pair of wildcard imports may make a simple type ambiguous. Do not
    // attribute it to whichever package happened to be read first.
    if node.kind() == "type_identifier" && unit.imports.iter().filter(|i| i.wildcard).count() > 1 {
        let simple = target.decl.simple_name();
        if unit
            .imports
            .iter()
            .filter(|i| i.wildcard && !snap.index.named(&format!("{}.{simple}", i.path)).is_empty())
            .take(2)
            .count()
            > 1
        {
            return None;
        }
    }
    Some((from, to, kind))
}

fn type_relation(mut node: Node) -> Relation {
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "superclass" | "extends_interfaces" => return Relation::Extends,
            "super_interfaces" => return Relation::Implements,
            "generic_type" | "type_list" | "annotated_type" => node = parent,
            "scoped_type_identifier" if node.end_byte() == parent.end_byte() => node = parent,
            _ => break,
        }
    }
    Relation::Uses
}
