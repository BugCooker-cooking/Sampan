//! Repositories of a project, through the interface the app uses.

mod common;

use common::*;
use sampan_host::git::GitState;
use sampan_host::{ErrorCode, Event};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

fn git(folder: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Whatever the settings of the computer are.
fn set_up(folder: &Path) {
    for (name, value) in [
        ("user.name", "Li"),
        ("user.email", "li@example.com"),
        ("commit.gpgSign", "false"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", "no-hooks"),
    ] {
        git(folder, &["config", name, value]);
    }
}

impl World {
    fn git(&mut self, wanted: impl Fn(&GitState) -> bool) -> GitState {
        match self.wait(|e| matches!(e, Event::Git { state, .. } if wanted(state))) {
            Event::Git { state, .. } => *state,
            _ => unreachable!(),
        }
    }

    fn act(&self, action: Value) -> sampan_host::Result<Value> {
        self.call(
            "git.act",
            json!({ "repo": self.root, "task": 7, "action": action }),
        )
    }
}

fn paths(state: &GitState) -> Vec<&str> {
    let changes = &state.repositories[0].status.changes;
    changes.iter().map(|c| c.path.as_str()).collect()
}

#[test]
fn a_project_becomes_a_repository() {
    let mut w = World::open();
    let state = w.call("git.refresh", json!({})).unwrap();
    assert!(state["version"].is_string());
    assert_eq!(state["repositories"], json!([]));

    let state = w.call("git.init", json!({ "task": 1 })).unwrap();
    assert_eq!(state["repositories"][0]["name"], "shop");
    assert_eq!(
        state["repositories"][0]["status"]["changes"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    set_up(&w.root);
    w.act(json!({ "kind": "commit", "request": { "paths": ["pom.xml", PRICE_JAVA], "message": "第一次" } }))
        .unwrap();
    let state = w.git(|s| s.repositories[0].status.commit.is_some());
    assert_eq!(paths(&state).len(), 7);
    let log = w
        .call("git.log", json!({ "repo": w.root, "query": { "count": 10 } }))
        .unwrap();
    assert_eq!(
        (&log[0]["subject"], &log[0]["author"]),
        (&json!("第一次"), &json!("Li"))
    );

    // Someone else changes a file.
    w.edit(PRICE_JAVA, "LIMIT = 10", "LIMIT = 20");
    w.git(|s| paths(s).contains(&PRICE_JAVA));
    let before = json!({ "repo": w.root, "at": "HEAD", "path": PRICE_JAVA });
    let before = w.call("git.text", before).unwrap();
    assert_eq!(before["text"], PRICE);
    let refused = w.act(json!({ "kind": "merge", "name": "nothing" })).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Git);

    // What is ignored is not looked at any more.
    std::fs::write(w.root.join("notes.txt"), "1").unwrap();
    w.git(|s| paths(s).contains(&"notes.txt"));
    w.call("git.ignore", json!({ "repo": w.root, "path": "notes.txt" }))
        .unwrap();
    let state = w.git(|s| !paths(s).contains(&"notes.txt"));
    assert_eq!(state.repositories[0].status.ignored, ["notes.txt"]);
    assert!(paths(&state).contains(&".gitignore"));
    std::thread::sleep(Duration::from_millis(500));
    while w.events.try_recv().is_ok() {}
    std::fs::write(w.root.join("notes.txt"), "2").unwrap();
    std::thread::sleep(Duration::from_millis(900));
    let more: Vec<Event> = w.events.try_iter().collect();
    assert!(!more.iter().any(|e| matches!(e, Event::Git { .. })), "{more:?}");
}

#[test]
fn several_repositories_can_be_in_one_project() {
    let mut w = World::open();
    for name in ["core", "app"] {
        git(&w.root.join(name), &["init", "-b", name]);
        set_up(&w.root.join(name));
    }
    let state = w.git(|s| s.repositories.len() == 2);
    let names: Vec<_> = state
        .repositories
        .iter()
        .map(|r| (r.name.as_str(), r.status.branch.as_deref().unwrap()))
        .collect();
    assert_eq!(names, [("app", "app"), ("core", "core")]);

    // Everything is asked of one of them.
    let outside = json!({ "repo": w.tmp.path(), "at": "HEAD", "path": "pom.xml" });
    assert_eq!(w.call("git.text", outside).unwrap_err().code, ErrorCode::NotFound);
    let missing = json!({ "repo": w.root.join("app"), "at": "HEAD", "path": "pom.xml" });
    assert_eq!(
        w.call("git.text", missing).unwrap(),
        json!({ "text": null, "missing": true })
    );
}

#[test]
fn a_project_can_be_one_folder_of_a_repository() {
    let mut w = World::open();
    let top = w.root.parent().unwrap().to_path_buf();
    std::fs::write(top.join("other.txt"), "").unwrap();
    git(&top, &["init", "-b", "main"]);
    let state = w.call("git.refresh", json!({})).unwrap();
    assert_eq!(state["repositories"][0]["root"], json!(top));
    let changes = state["repositories"][0]["status"]["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .all(|c| c["path"].as_str().unwrap().starts_with("shop/")),
        "{changes:?}"
    );

    // Its folder is not watched with the project.
    git(&top, &["checkout", "-b", "elsewhere"]);
    w.git(|s| s.repositories[0].status.branch.as_deref() == Some("elsewhere"));
}
