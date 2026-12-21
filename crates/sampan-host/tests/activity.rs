//! Exercise the same session boundaries as the desktop and the web server.
mod common;

use common::{PRICE_JAVA, World};
use sampan_host::{ErrorCode, Event};
use serde_json::{Value, json};
use std::fs;

fn start(w: &World) -> Value {
    w.call("activity.start", json!({"kind": "watch"})).unwrap()
}

fn status(w: &World) -> Value {
    w.call("activity.status", json!({})).unwrap()
}

fn diff(w: &World, path: &str) -> Value {
    w.call("activity.diff", json!({"session": 1, "path": w.path(path)}))
        .unwrap()
}

#[test]
fn captures_disk_including_uncommitted_text_without_git_and_freezes_on_stop() {
    let w = World::with(&[("draft.txt", "first\r\nlocal change\r\nlast\r\n")]);
    assert_eq!(status(&w), Value::Null);
    let state = start(&w);
    assert!(state["files"].as_array().unwrap().is_empty());
    assert_eq!(state["terminal"], Value::Null);
    assert_eq!(
        w.call("activity.start", json!({"kind": "watch"}))
            .unwrap_err()
            .code,
        ErrorCode::Exists
    );
    fs::write(w.path("draft.txt"), "first\nupdated\nlast\n").unwrap();
    fs::write(w.path("new.txt"), "notes\nfor review").unwrap();
    fs::remove_file(w.path(PRICE_JAVA)).unwrap();

    // Even changes too new for the watcher have to make it into the review.
    let stopped = w.call("activity.stop", json!({"session": 1})).unwrap();
    assert_eq!(stopped["running"], false);
    assert_eq!(stopped["files"].as_array().unwrap().len(), 3);
    let draft = diff(&w, "draft.txt");
    assert_eq!(draft["before"], "first\nlocal change\nlast\n");
    assert_eq!(draft["after"], "first\nupdated\nlast\n");
    assert_eq!(draft["file"]["kind"], "modified");
    assert_eq!(draft["file"]["line"], 2);
    assert_eq!(draft["file"]["added"], 1);
    assert_eq!(draft["file"]["removed"], 1);
    let created = diff(&w, "new.txt");
    assert_eq!(created["file"]["kind"], "added");
    assert_eq!(created["file"]["added"], 2);
    assert_eq!(created["before"], "");
    let deleted = diff(&w, PRICE_JAVA);
    assert_eq!(deleted["file"]["kind"], "deleted");
    assert_eq!(deleted["after"], "");
    assert_eq!(deleted["before"], common::PRICE);
    fs::write(w.path("draft.txt"), "another edit").unwrap();
    assert_eq!(diff(&w, "draft.txt"), draft);
    assert_eq!(start(&w)["session"], 2);
    for method in [
        "activity.stop",
        "activity.clear",
        "activity.diff",
        "activity.share",
    ] {
        assert_eq!(
            w.call(
                method,
                json!({"session":1, "path": w.path("draft.txt"), "location":null})
            )
            .unwrap_err()
            .code,
            ErrorCode::Gone
        );
    }
    w.call("activity.clear", json!({"session":2})).unwrap();
    assert_eq!(status(&w), Value::Null);
}

#[test]
fn reports_live_net_changes_and_ignores_ordinary_editor_saves() {
    let mut w = World::with(&[("notes.txt", "one\ntwo\nthree\n")]);
    start(&w);
    let mut file = w.call("fs.read", json!({"path":w.path("notes.txt")})).unwrap();
    file["text"] = json!("saved from editor\ntwo\nthree\n");
    file["expected"] = file["version"].clone();
    w.call("fs.write", file).unwrap();
    w.wait(
        |e| matches!(e, Event::FilesChanged { paths, .. } if paths.iter().any(|p| p.ends_with("notes.txt"))),
    );
    assert!(status(&w)["files"].as_array().unwrap().is_empty());
    let path = w.path("notes.txt");
    fs::write(&path, "from outside\ntwo\nthree\n").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged { paths, .. } if paths.contains(&path)));
    assert_eq!(diff(&w, "notes.txt")["before"], "saved from editor\ntwo\nthree\n");
    fs::write(&path, "from outside\ntwo\nlast changed\n").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged { paths, .. } if paths.contains(&path)));
    assert_eq!(diff(&w, "notes.txt")["file"]["line"], 3);
    assert_eq!(diff(&w, "notes.txt")["file"]["added"], 2);
    fs::write(&path, "saved from editor\ntwo\nthree\n").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged { paths, .. } if paths.contains(&path)));
    assert_eq!(status(&w)["files"], json!([]));
}

#[test]
fn ignores_excluded_files_and_rejects_outside_paths_and_unknown_launchers() {
    let w = World::with(&[(".gitignore", "ignored/\n"), ("bin", "a\0b"), ("large", "one")]);
    fs::write(w.path("large"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    assert_eq!(
        w.call("activity.start", json!({"kind":"sh -c whoami"}))
            .unwrap_err()
            .code,
        ErrorCode::Invalid
    );
    assert_eq!(start(&w)["skipped"], 2);
    for dir in [".git", "target", "ignored", "node_modules"] {
        fs::create_dir_all(w.path(dir)).unwrap();
        fs::write(w.root.join(dir).join("noise"), "text").unwrap();
    }
    fs::write(w.path("large"), "short").unwrap();
    fs::write(w.path("bin"), "short").unwrap();
    let outside = w.root.parent().unwrap().join("outside");
    fs::write(&outside, "other").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, w.path("link")).unwrap();
        assert_eq!(
            w.call("activity.diff", json!({"session":1,"path":w.path("link")}))
                .unwrap_err()
                .code,
            ErrorCode::Forbidden
        );
    }
    assert_eq!(
        w.call("activity.diff", json!({"session":1,"path":outside}))
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    assert_eq!(
        w.call("activity.stop", json!({"session":1})).unwrap()["files"],
        json!([])
    );
    w.call("settings.plugin", json!({"plugin":"activity","enabled":false}))
        .unwrap();
    assert_eq!(status(&w), Value::Null);
    assert_eq!(
        w.call("activity.start", json!({"kind":"watch"}))
            .unwrap_err()
            .code,
        ErrorCode::Gone
    );
}

#[test]
fn ide_creates_and_moves_rebase_the_tracked_paths_even_for_crlf_files() {
    let mut w = World::with(&[
        ("draft/original.txt", "old\r\n"),
        ("draft/unchanged.txt", "stays\r\n"),
        (".gitignore", "private/\n"),
    ]);
    start(&w);
    let old = w.path("draft/original.txt");
    fs::write(&old, "new\r\n").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged { paths, .. } if paths.contains(&old)));
    for name in ["draft/created.txt", "private/ignored.txt"] {
        w.call(
            "fs.create",
            json!({"path":w.path(name), "what":"file","text":"made by IDE\r\n"}),
        )
        .unwrap();
    }
    w.call("fs.rename", json!({"path":w.path("draft"), "to":w.path("notes")}))
        .unwrap();
    fs::write(w.path("private/ignored.txt"), "still ignored").unwrap();
    let stopped = w.call("activity.stop", json!({"session":1})).unwrap();
    assert_eq!(stopped["files"].as_array().unwrap().len(), 1);
    let change = diff(&w, "notes/original.txt");
    assert_eq!(change["before"], "old\n");
    assert_eq!(change["after"], "new\n");
    assert_eq!(change["file"]["path"], w.path("notes/original.txt"));
}

#[test]
fn a_changed_ignore_rule_drops_hidden_text_and_rebases_revealed_files() {
    let mut w = World::with(&[
        ("src/.gitignore", ""),
        ("src/note.txt", "old"),
        ("src/extra.txt", "another file"),
    ]);
    start(&w);
    let note = w.path("src/note.txt");
    let rules = w.path("src/.gitignore");
    fs::write(&note, "first edit").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged {paths,..} if paths.contains(&note)));
    assert_eq!(diff(&w, "src/note.txt")["before"], "old");
    fs::write(&rules, "*.txt\n").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged {paths,..} if paths.contains(&rules)));
    assert_eq!(status(&w)["files"].as_array().unwrap().len(), 1);
    assert_eq!(status(&w)["files"][0]["path"], rules);
    fs::write(&note, "hidden").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged {paths,..} if paths.contains(&note)));
    assert_eq!(
        w.call("activity.diff", json!({"session":1, "path":note}))
            .unwrap_err()
            .code,
        ErrorCode::Gone
    );
    fs::write(&rules, "").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged {paths,..} if paths.contains(&rules)));
    assert_eq!(status(&w)["files"], json!([]));
    fs::write(&note, "visible again").unwrap();
    w.call("activity.stop", json!({"session":1})).unwrap();
    assert_eq!(diff(&w, "src/note.txt")["before"], "hidden");
}

#[test]
fn moving_into_an_ignored_directory_does_not_keep_a_reviewable_copy() {
    let mut w = World::with(&[(".gitignore", "hidden/\n"), ("inbox/note.txt", "first")]);
    start(&w);
    let note = w.path("inbox/note.txt");
    fs::write(&note, "edit").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged {paths,..} if paths.contains(&note)));
    w.call(
        "fs.rename",
        json!({"path":w.path("inbox"), "to":w.path("hidden")}),
    )
    .unwrap();
    assert_eq!(status(&w)["files"], json!([]));
    let stop = w.call("activity.stop", json!({"session":1})).unwrap();
    assert_eq!(stop["files"], json!([]));
    assert_eq!(stop["skipped"], 0);
}

#[test]
fn a_terminal_ending_freezes_its_own_session_and_reports_its_exit_code() {
    let mut w = World::open();
    let first = w.call("activity.start", json!({"kind":"shell"})).unwrap();
    let id = first["terminal"].as_u64().unwrap() as u32;
    fs::write(w.path("out.txt"), "before exit").unwrap();
    w.call("terminal.write", json!({"terminal":id,"text":"exit 7\r"}))
        .unwrap();
    w.wait(|e| matches!(e, Event::TerminalClosed { terminal, code: Some(7) } if *terminal == id));
    assert_eq!(status(&w)["running"], false);
    assert_eq!(diff(&w, "out.txt")["after"], "before exit");
    let second = w.call("activity.start", json!({"kind":"shell"})).unwrap();
    w.call("terminal.close", json!({"terminal":second["terminal"]}))
        .unwrap();
    assert_eq!(status(&w)["running"], false);
    assert_eq!(status(&w)["session"], second["session"]);
}

#[test]
fn closing_the_project_also_closes_its_terminals() {
    let mut w = World::open();
    let id = w
        .call("terminal.open", json!({"path":w.root,"columns":90,"rows":30}))
        .unwrap();
    w.host.close_project(w.id);
    assert_eq!(
        w.call("terminal.write", json!({"terminal":id,"text":"x"}))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    w.wait(
        |e| matches!(e, Event::TerminalClosed { terminal, .. } if *terminal == id.as_u64().unwrap() as u32),
    );
}
