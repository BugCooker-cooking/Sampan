//! The HTTP mappings declared in a reviewed controller. Work with the two
//! immutable texts, so a later edit on disk cannot change a frozen review.

use super::ActivityChange;
use crate::{lines::LineMap, search::collect_endpoints};
use sampan_java::syntax;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ActivityRoute {
    kind: ActivityChange,
    method: String,
    url: String,
    handler: String,
    // The line to reveal in the right hand document, counted from 1.
    line: u32,
}

struct Method<'a> {
    handler: String,
    source: &'a str,
    line: u32,
}

type Mappings<'a> = BTreeMap<(String, String), Method<'a>>;

fn mappings(text: &str) -> Option<Mappings<'_>> {
    let mut entries = Mappings::new();
    let tree = syntax::parse(text);
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let unit = syntax::read_tree(text, &tree);
    let mut endpoints = Vec::new();
    for decl in &unit.types {
        if !collect_endpoints(decl, Path::new(""), &mut endpoints, 512) {
            return None;
        }
    }
    for e in endpoints {
        let at = e.span.offset as usize;
        let mut node = root.descendant_for_byte_range(at, at)?;
        while node.kind() != "method_declaration" {
            node = node.parent()?;
        }
        let method = Method {
            handler: e.handler,
            source: text.get(node.byte_range())?,
            line: e.span.line,
        };
        // Two overloads may depend on headers or parameters. A verb and a
        // URL do not identify the handler in that case.
        if entries.insert((e.method, e.url), method).is_some() {
            return None;
        }
    }
    Some(entries)
}

pub(super) fn changes(before: &str, after: &str) -> Vec<ActivityRoute> {
    if ![before, after].iter().any(|s| s.contains("Mapping")) {
        return Vec::new();
    }
    let (Some(mut old), Some(new)) = (mappings(before), mappings(after)) else {
        return Vec::new();
    };
    let mut changes = Vec::new();
    for (key, current) in new {
        let kind = match old.remove(&key) {
            Some(previous) if previous.handler == current.handler && previous.source == current.source => {
                continue;
            }
            Some(_) => ActivityChange::Modified,
            None => ActivityChange::Added,
        };
        changes.push(ActivityRoute {
            kind,
            method: key.0,
            url: key.1,
            handler: current.handler,
            line: current.line + 1,
        });
    }
    if !old.is_empty() {
        let lines = LineMap::new(before, after);
        for ((method, url), previous) in old {
            changes.push(ActivityRoute {
                kind: ActivityChange::Deleted,
                method,
                url,
                handler: previous.handler,
                line: lines.nearest(previous.line) + 1,
            });
        }
    }
    changes.sort_by_key(|route| (route.line, !matches!(route.kind, ActivityChange::Deleted)));
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROLLER: &str = r#"@RestController @RequestMapping("/api")
        class Orders {
            @GetMapping("/orders/{id}") String one(int id) { return "one"; }
            @PostMapping("/orders") void add() {}
        }"#;

    #[test]
    fn handler_changes_ignore_unrelated_lines_and_retain_the_method_name() {
        let after = format!(
            "// new comment\n{}",
            CONTROLLER.replace("return \"one\"", "return \"order\"")
        );
        let edits = changes(CONTROLLER, &after);
        assert_eq!(edits.len(), 1);
        let route = &edits[0];
        assert_eq!(route.kind, ActivityChange::Modified);
        assert_eq!(route.method, "GET");
        assert_eq!(route.url, "/api/orders/{id}");
        assert_eq!(route.handler, "Orders.one");
        assert_eq!(route.line, 4);
    }

    #[test]
    fn changed_class_prefix_and_file_deletion_show_removed_routes() {
        let edits = changes(CONTROLLER, &CONTROLLER.replace("/api", "/v2"));
        assert_eq!(edits.len(), 4);
        assert_eq!(edits[0].kind, ActivityChange::Deleted);
        assert_eq!(edits[1].kind, ActivityChange::Added);
        assert_eq!(edits[1].url, "/v2/orders/{id}");
        let deleted = changes(CONTROLLER, "");
        assert_eq!(deleted.len(), 2);
        assert!(
            deleted
                .iter()
                .all(|r| r.kind == ActivityChange::Deleted && r.line == 1)
        );
    }

    #[test]
    fn do_not_guess_when_parsing_fails_or_routes_are_ambiguous() {
        for after in [
            CONTROLLER.replace("\"/api\"", "PREFIX"),
            CONTROLLER.replace("\"/api\"", "\"/api\" + VERSION"),
            CONTROLLER.replace("\"/api\"", "\"${prefix}\""),
            CONTROLLER.replace("class Orders", "class"),
            CONTROLLER.replace("PostMapping(\"/orders\")", "GetMapping(\"/orders/{id}\")"),
        ] {
            assert!(changes(CONTROLLER, &after).is_empty(), "{after}");
        }
    }
}
