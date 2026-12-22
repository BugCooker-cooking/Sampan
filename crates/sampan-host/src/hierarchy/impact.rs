//! Follow statically resolved calls back to Spring handlers and tests.
//! This is an explicit query over saved project sources. Do not run a build
//! or retain a second project index after the query.

use super::{Spot, last_name};
use crate::compile::Part;
use crate::files;
use crate::index::source_path;
use crate::nav::{Document, Location};
use crate::project::{Project, Snapshot};
use crate::refactor::thing::{Thing, overridden};
use crate::search::collect_endpoints;
use crate::testing::{TestId, find};
use rayon::prelude::*;
use sampan_java::decl::{Flags, Member};
use sampan_java::infer::Symbol;
use sampan_java::syntax::{children, type_kind};
use sampan_java::types::TypeEntry;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ts_rs::TS;

const MAX_FILES: usize = 2048;
const MAX_BYTES: usize = 24 * 1024 * 1024;
const MAX_FILE: usize = 1024 * 1024;
const MAX_EDGES: usize = 50_000;
const MAX_DEPTH: usize = 8;
const MAX_PATHS: usize = 100;

#[derive(Debug, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum ImpactTarget {
    Endpoint { method: String, url: String },
    Test { test: TestId },
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ImpactPath {
    pub target: ImpactTarget,
    // From the handler or test down to the selected method, inclusive.
    pub steps: Vec<Location>,
}

#[derive(Debug, Default, Serialize, TS)]
#[ts(export)]
pub struct Impact {
    pub paths: Vec<ImpactPath>,
    pub partial: bool,
    pub outdated: bool,
}

/// Changed rows in the actual, saved source. An empty range is a deletion.
pub(crate) struct ReviewSource {
    pub text: Arc<str>,
    pub ranges: Vec<Range<usize>>,
}

#[derive(Default)]
struct Calls {
    roots: BTreeSet<Thing>,
    callers: HashMap<Thing, BTreeSet<Thing>>,
    targets: HashMap<Thing, Vec<ImpactTarget>>,
    edges: usize,
    partial: bool,
}

fn declaration<'a>(s: &'a Snapshot, key: &Thing) -> Option<(&'a TypeEntry, &'a Member)> {
    let Thing::Own(path, offset) = key else {
        return None;
    };
    for ty in &s.index.unit(path)?.types {
        let Some(member) = ty.members.iter().find(|m| {
            m.span.offset == *offset && m.kind.is_callable() && !m.flags.contains(Flags::GENERATED)
        }) else {
            continue;
        };
        let owner = s
            .index
            .named(&ty.name)
            .iter()
            .find(|t| source_path(t) == Some(path))?;
        return Some((owner, member));
    }
    None
}

fn start(s: &Snapshot, at: &Spot, title: &str) -> Option<Thing> {
    let path = Path::new(&at.path);
    let member = s
        .index
        .unit(path)?
        .types
        .iter()
        .flat_map(|t| &t.members)
        .find(|m| {
            m.kind.is_callable()
                && m.span.line == at.span.line
                && m.span.column == at.span.column
                && !m.flags.contains(Flags::GENERATED)
                && m.signature() == title
        })?;
    Some(Thing::Own(Arc::from(path), member.span.offset))
}

impl Calls {
    fn scan(
        s: &Snapshot,
        path: &Arc<Path>,
        text: String,
        names: &HashSet<&str>,
        review: Option<&ReviewSource>,
    ) -> Option<Self> {
        if let Some(change) = review
            && (if text.contains('\r') {
                files::LineEnds::split_off(text.clone()).0 != *change.text
            } else {
                text != *change.text
            })
        {
            return None;
        }
        let doc = Document::new(s, path, text, false);
        // Never combine offsets from the index with a different declaration.
        if doc.tree.root_node().has_error() || doc.unit != *s.index.unit(path)? {
            return None;
        }
        let mut calls = Calls::default();
        let mut endpoints = Vec::new();
        for ty in &doc.unit.types {
            if !collect_endpoints(ty, path, &mut endpoints, 512) {
                calls.partial = true;
            }
        }
        let own = |offset| Thing::Own(path.clone(), offset);
        for e in endpoints {
            calls
                .targets
                .entry(own(e.span.offset))
                .or_default()
                .push(ImpactTarget::Endpoint {
                    method: e.method,
                    url: e.url,
                });
        }
        if s.reactor
            .module_of(path)
            .is_some_and(|m| Part::of(m, path) == Part::Tests)
        {
            find::each_mark(&doc, |offset, mark| {
                if !mark.method.is_empty() {
                    let test = TestId {
                        class_name: mark.class_name,
                        method: mark.method,
                        params: mark.params,
                    };
                    calls
                        .targets
                        .entry(own(offset))
                        .or_default()
                        .push(ImpactTarget::Test { test });
                }
            });
        }

        let analysis = doc.analysis();
        let mut stack = vec![(doc.tree.root_node(), None)];
        while let Some((node, mut caller)) = stack.pop() {
            let name = match node.kind() {
                "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => {
                    caller = node.child_by_field_name("name").map(|n| n.start_byte() as u32);
                    if let (Some(edit), Some(offset)) = (review, caller) {
                        let line = node.start_position().row;
                        let end = node.end_position().row;
                        // An empty range is inside a method only when there
                        // is still a line of that method on either side.
                        let first = edit.ranges.partition_point(|r| r.end <= line);
                        if edit.ranges.get(first).is_some_and(|r| r.start <= end) {
                            calls.roots.insert(own(offset));
                        }
                    }
                    None
                }
                // Creating a lambda or a method reference doesn't call it.
                "lambda_expression" => continue,
                _ if node.kind() == "class_body" || type_kind(node).is_some() => {
                    caller = None;
                    None
                }
                "method_invocation" => node.child_by_field_name("name"),
                "object_creation_expression" => node.child_by_field_name("type").and_then(last_name),
                _ => None,
            };
            stack.extend(children(node).map(|n| (n, caller)));
            let (Some(name), Some(caller)) = (name, caller) else {
                continue;
            };
            // A method name absent from the project can only lead outside
            // this graph. Avoid loading JDK classes to resolve those calls.
            if !names.contains(&doc.text[name.byte_range()]) {
                continue;
            }
            let Some(Symbol::Member(found)) = analysis.symbol(name) else {
                continue;
            };
            if found.owner.unit().is_none() || found.member().flags.contains(Flags::GENERATED) {
                continue;
            }
            if calls
                .callers
                .entry(Thing::of_member(&found))
                .or_default()
                .insert(own(caller))
            {
                calls.edges += 1;
                if calls.edges >= MAX_EDGES {
                    calls.partial = true;
                    break;
                }
            }
        }
        Some(calls)
    }

    // Breadth first gives one shortest path per entry point. It also
    // handles recursion and diamonds without duplicating the same test.
    fn trace(mut self, s: &Snapshot) -> Impact {
        let mut next = HashMap::<Thing, Thing>::new();
        // For multiple changed methods, start at all of them so a test
        // reaching more than one appears just once with its shortest path.
        let mut queue: VecDeque<_> = self.roots.iter().cloned().map(|r| (r, 0usize)).collect();
        let mut paths = Vec::new();
        while let Some((key, depth)) = queue.pop_front() {
            let Some((ty, method)) = declaration(s, &key) else {
                continue;
            };
            if let Some(targets) = self.targets.remove(&key) {
                let mut steps = Vec::new();
                let mut step = Some(&key);
                while let Some(here) = step {
                    let Some((owner, m)) = declaration(s, here) else {
                        break;
                    };
                    let Thing::Own(path, _) = here else { break };
                    steps.push(Location {
                        path: path.to_string_lossy().into_owned(),
                        library_type: None,
                        span: m.span,
                        title: m.signature(),
                        container: owner.decl.name.clone(),
                    });
                    step = next.get(here);
                }
                for target in targets {
                    if paths.len() == MAX_PATHS {
                        return Impact {
                            paths,
                            partial: true,
                            outdated: false,
                        };
                    }
                    paths.push(ImpactPath {
                        target,
                        steps: steps.clone(),
                    });
                }
            }
            let inherited = overridden(s, ty, method);
            for callee in std::iter::once(&key).chain(&inherited) {
                for caller in self.callers.get(callee).into_iter().flatten() {
                    if self.roots.contains(caller) || next.contains_key(caller) {
                        continue;
                    }
                    if depth == MAX_DEPTH {
                        self.partial = true;
                        continue;
                    }
                    next.insert(caller.clone(), key.clone());
                    queue.push_back((caller.clone(), depth + 1));
                }
            }
        }
        Impact {
            paths,
            partial: self.partial,
            outdated: false,
        }
    }
}

impl Project {
    pub(crate) fn impact(&self, at: &Spot, title: &str) -> Impact {
        rayon::scope(|_| self.trace_calls(Some((at, title)), &HashMap::new()))
    }

    pub(crate) fn impact_of_edits(&self, edits: &HashMap<PathBuf, ReviewSource>) -> Impact {
        if edits.is_empty() {
            return Impact::default();
        }
        rayon::scope(|_| self.trace_calls(None, edits))
    }

    fn trace_calls(&self, at: Option<(&Spot, &str)>, edits: &HashMap<PathBuf, ReviewSource>) -> Impact {
        self.with_current_index(|snapshot| self.trace_snapshot(snapshot, at, edits))
    }

    /// A delayed watcher batch, even for an unrelated resource, can replace
    /// the index during the scan. Discard that scan and retry once, including
    /// all title, source and revision checks. Never mix the two call graphs.
    fn with_current_index(&self, scan: impl Fn(&Snapshot) -> Impact) -> Impact {
        let before = self.snapshot();
        let result = scan(&before);
        if result.outdated && !self.is_closed() {
            let current = self.snapshot();
            if !Arc::ptr_eq(&before.index, &current.index) {
                return scan(&current);
            }
        }
        result
    }

    fn trace_snapshot(
        &self,
        s: &Snapshot,
        at: Option<(&Spot, &str)>,
        edits: &HashMap<PathBuf, ReviewSource>,
    ) -> Impact {
        let outdated = || Impact {
            outdated: true,
            ..Impact::default()
        };
        let mut graph = Calls::default();
        if let Some((at, title)) = at {
            let Some(root) = start(s, at, title) else {
                return outdated();
            };
            graph.roots.insert(root);
        }
        let selected = |path: &Path| {
            at.is_some_and(|(spot, _)| path.to_str() == Some(&spot.path)) || edits.contains_key(path)
        };
        let names: HashSet<_> = s
            .index
            .types()
            .flat_map(|t| &t.decl.members)
            .filter(|m| m.kind.is_callable() && !m.flags.contains(Flags::GENERATED))
            .map(|m| m.name.as_str())
            .collect();
        let mut paths: Vec<_> = s.index.java_files().map(|(p, _)| p).collect();
        paths.sort_unstable_by_key(|p| (!selected(p), p.as_os_str()));
        graph.partial = paths.len() > MAX_FILES || edits.keys().any(|p| s.index.unit(p).is_none());
        paths.truncate(MAX_FILES);
        let mut bytes = 0;
        // Only a few syntax trees are live at a time. A changed project
        // invalidates the result instead of mixing two revisions.
        for batch in paths.chunks(4) {
            if self.is_closed() || !Arc::ptr_eq(&s.index, &self.snapshot().index) {
                return outdated();
            }
            let scanned: Vec<_> = batch
                .par_iter()
                .map(|p| {
                    let text = files::small_text(&self.root, p, MAX_FILE)?;
                    let size = text.len();
                    Some((size, Calls::scan(s, p, text, &names, edits.get(p.as_ref()))))
                })
                .collect();
            for (path, result) in batch.iter().zip(scanned) {
                let file = result.and_then(|(size, found)| {
                    bytes += size;
                    found
                });
                let Some(file) = file else {
                    if selected(path) {
                        return outdated();
                    }
                    graph.partial = true;
                    continue;
                };
                graph.partial |= file.partial;
                graph.edges += file.edges;
                for (callee, callers) in file.callers {
                    graph.callers.entry(callee).or_default().extend(callers);
                }
                graph.targets.extend(file.targets);
                graph.roots.extend(file.roots);
            }
            if bytes >= MAX_BYTES || graph.edges >= MAX_EDGES {
                graph.partial = true;
                break;
            }
        }
        let result = graph.trace(s);
        if self.is_closed() || !Arc::ptr_eq(&s.index, &self.snapshot().index) {
            outdated()
        } else {
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Dirs, Event, Host};
    use std::{cell::Cell, collections::HashMap, sync::mpsc, time::Duration};

    #[test]
    fn delayed_resource_notification_restarts_once_without_mixing_indexes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("App.java"), "class App { void act() {} }").unwrap();
        std::fs::write(root.join("app.properties"), "stage=test").unwrap();
        let (ready, loaded) = mpsc::channel();
        let host = Host::new(
            Dirs {
                data: tmp.path().join("data"),
                cache: tmp.path().join("cache"),
            },
            move |e| {
                if matches!(e, Event::ProjectStatus { status } if !status.loading) {
                    let _ = ready.send(());
                }
            },
        );
        let project = host.open_project(root.to_str().unwrap()).unwrap();
        loaded.recv_timeout(Duration::from_secs(30)).unwrap();
        for refreshes in [1, 2] {
            let attempts = Cell::new(0);
            let result = project.with_current_index(|snapshot| {
                attempts.set(attempts.get() + 1);
                if attempts.get() <= refreshes {
                    project.saved(&project.root.join("app.properties"));
                }
                project.trace_snapshot(snapshot, None, &HashMap::new())
            });
            assert_eq!(attempts.get(), 2);
            assert_eq!(result.outdated, refreshes == 2);
        }
        host.close_project(project.id);
    }
}
