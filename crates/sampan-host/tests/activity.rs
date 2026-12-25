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
fn frozen_review_is_optional_and_remembers_only_the_marked_revision() {
    let mut w = World::with(&[("draft.txt", "before")]);
    let reopen = |w: &mut World| {
        w.host.close_project(w.id);
        w.id = w.host.open_project(w.root.to_str().unwrap()).unwrap().id;
        w.wait(|e| matches!(e,Event::ProjectStatus{status} if status.id > 1 && !status.loading));
    };
    start(&w);
    fs::write(w.path("draft.txt"), "midway").unwrap();
    reopen(&mut w);
    assert!(status(&w).is_null());
    let keep = |w: &World, on| {
        w.call("settings.agents", json!({"agents":{"keepReview":on}}))
            .unwrap()
    };
    keep(&w, true);
    start(&w);
    fs::write(w.path("draft.txt"), "after").unwrap();
    let end = w.call("activity.stop", json!({"session":1})).unwrap();
    w.call("activity.reviewed",json!({"session":1,"path":w.path("draft.txt"),"revision":end["files"][0]["revision"],"reviewed":true})).unwrap();
    reopen(&mut w);
    let review = status(&w);
    assert_eq!(review["running"], false);
    assert_eq!(review["terminal"], Value::Null);
    assert_eq!(review["files"][0]["reviewed"], true);
    assert_eq!(diff(&w, "draft.txt")["before"], "midway");
    assert_eq!(diff(&w, "draft.txt")["after"], "after");
    keep(&w, false);
    reopen(&mut w);
    keep(&w, true);
    assert!(status(&w).is_null());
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
    // In the desktop, xterm answers ConPTY's cursor position request before
    // PowerShell reads the first command. The raw RPC test has no xterm.
    #[cfg(windows)]
    {
        let mut seen = String::new();
        while !seen.contains("> ") {
            let Event::TerminalOutput { text, .. } =
                w.wait(|e| matches!(e, Event::TerminalOutput { terminal, .. } if *terminal == id))
            else {
                unreachable!()
            };
            seen.push_str(&text);
            if seen.contains("\x1b[6n") {
                w.call("terminal.write", json!({"terminal":id,"text":"\x1b[1;1R"}))
                    .unwrap();
                seen = seen.replace("\x1b[6n", "");
            }
        }
    }
    w.call("terminal.write", json!({"terminal":id,"text":"exit 7\r"}))
        .unwrap();
    w.wait(|e| matches!(e, Event::TerminalClosed { terminal, code: Some(7) } if *terminal == id));
    assert_eq!(status(&w)["running"], false);
    assert_eq!(diff(&w, "out.txt")["after"], "before exit");
    let resize = |id: u32| w.call("terminal.resize", json!({"terminal":id,"columns":102,"rows":31}));
    let ended = |id: u32| {
        assert_eq!(resize(id).unwrap(), Value::Null);
        let write = w.call("terminal.write", json!({"terminal":id,"text":"never delivered"}));
        assert_eq!(write.unwrap_err().code, ErrorCode::NotFound);
    };
    ended(id);
    assert_eq!(resize(0).unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(resize(id + 1).unwrap_err().code, ErrorCode::NotFound);
    let second = w.call("activity.start", json!({"kind":"shell"})).unwrap();
    let active = second["terminal"].as_u64().unwrap() as u32;
    ended(id);
    resize(active).unwrap();
    w.call("terminal.close", json!({"terminal":second["terminal"]}))
        .unwrap();
    assert_eq!(status(&w)["running"], false);
    assert_eq!(status(&w)["session"], second["session"]);
    ended(active);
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

#[test]
fn review_decisions_keep_and_restore_separate_hunks_even_after_reopening() {
    let mut w = World::with(&[("config.txt", "first\r\nmiddle\r\nlast\r\n")]);
    w.call("settings.agents", json!({"agents":{"keepReview":true}}))
        .unwrap();
    let path = w.path("config.txt");
    start(&w);
    fs::write(&path, "A\r\nmiddle\r\nB\r\n").unwrap();
    w.call("activity.stop", json!({"session":1})).unwrap();
    let before = diff(&w, "config.txt");
    assert_eq!(
        before["hunks"],
        json!([
            {"before":1,"after":1,"removed":1,"added":1},
            {"before":3,"after":3,"removed":1,"added":1}
        ])
    );
    let first = json!({"session":1,"revision":before["file"]["revision"],"path":path,"hunk":0,"keep":true});
    let partial = w.call("activity.decide", first.clone()).unwrap();
    assert_eq!(partial["files"][0]["added"], 1);
    assert_eq!(
        w.call("activity.decide", first).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(diff(&w, "config.txt")["before"], "A\nmiddle\nlast\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), "A\r\nmiddle\r\nB\r\n");
    w.host.close_project(w.id);
    w.id = w.host.open_project(w.root.to_str().unwrap()).unwrap().id;
    w.wait(|e| matches!(e,Event::ProjectStatus{status} if status.id > 1 && !status.loading));
    let remaining = status(&w);
    let result = w.call("activity.decide",json!({"session":1,"path":path, "revision":remaining["files"][0]["revision"],"hunk":0,"keep":false})).unwrap();
    assert_eq!(result["files"], json!([]));
    assert_eq!(fs::read_to_string(&path).unwrap(), "A\r\nmiddle\r\nlast\r\n");
    assert!(
        w.call("history.list", json!({}))
            .unwrap()
            .as_array()
            .is_some_and(|list| !list.is_empty())
    );
}

#[test]
fn review_preflights_all_files_and_restores_the_original_format() {
    let w = World::with(&[
        ("one.txt", "unchanged\r\n"),
        ("two.txt", "deleted\r\n"),
        ("three.txt", "base"),
    ]);
    start(&w);
    fs::write(w.path("one.txt"), "replaced\n").unwrap();
    fs::remove_file(w.path("two.txt")).unwrap();
    fs::write(w.path("three.txt"), "changes").unwrap();
    let end = w.call("activity.stop", json!({"session":1})).unwrap();
    let all = json!({"revision":end["revision"],"session":1,"keep":false});
    fs::write(w.path("three.txt"), "later user edit").unwrap();
    assert_eq!(
        w.call("activity.decide", all.clone()).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(fs::read_to_string(w.path("one.txt")).unwrap(), "replaced\n");
    assert!(!std::path::Path::new(&w.path("two.txt")).exists());
    fs::write(w.path("three.txt"), "changes").unwrap();
    assert_eq!(w.call("activity.decide", all).unwrap()["files"], json!([]));
    assert_eq!(fs::read_to_string(w.path("one.txt")).unwrap(), "unchanged\r\n");
    assert_eq!(fs::read_to_string(w.path("two.txt")).unwrap(), "deleted\r\n");
    assert_eq!(fs::read_to_string(w.path("three.txt")).unwrap(), "base");
}

#[test]
fn review_never_bulk_reverts_ide_edits_and_rebases_kept_files() {
    let mut w = World::with(&[("work.txt", "one\nmiddle\nthree\n")]);
    let path = w.path("work.txt");
    start(&w);
    fs::write(&path, "changed\nmiddle\nthree\n").unwrap();
    w.wait(|e| matches!(e, Event::FilesChanged{paths,..} if paths.contains(&path)));
    let mut file = w.call("fs.read", json!({"path":path})).unwrap();
    file["expected"] = file["version"].clone();
    file["text"] = json!("changed\nmiddle\nmine\n");
    w.call("fs.write", file).unwrap();
    let now = status(&w);
    assert_eq!(now["files"][0]["mixed"], true);
    assert_eq!(
        w.call(
            "activity.decide",
            json!({"session":1,"revision":now["revision"],"keep":false})
        )
        .unwrap_err()
        .code,
        ErrorCode::Conflict
    );
    let result = w
        .call(
            "activity.decide",
            json!({"session":1,"revision":now["files"][0]["revision"],"path":path,"hunk":0,"keep":false}),
        )
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\nmiddle\nmine\n");
    let accepted = w
        .call(
            "activity.decide",
            json!({"session":1,"revision":result["revision"],"keep":true}),
        )
        .unwrap();
    assert_eq!(accepted["files"], json!([]));
    fs::write(&path, "second change").unwrap();
    w.call("activity.stop", json!({"session":1})).unwrap();
    assert_eq!(diff(&w, "work.txt")["before"], "one\nmiddle\nmine\n");
}

#[test]
fn deleting_right_after_an_ide_save_restores_its_current_encoding_and_line_ends() {
    let w = World::project(&[("label.txt", "initial\n")]);
    let path = w.path("label.txt");
    start(&w);
    let mut file = w.call("fs.read", json!({"path":path})).unwrap();
    file["expected"] = file["version"].clone();
    file["text"] = json!("中文标签\n下一行\n");
    file["encoding"] = json!("GB18030");
    file["lineEnds"] = json!("crlf");
    w.call("fs.write", file).unwrap();
    let before = fs::read(&path).unwrap();
    assert!(before.ends_with(b"\r\n"));
    assert!(std::str::from_utf8(&before).is_err());
    fs::remove_file(&path).unwrap();
    let end = w.call("activity.stop", json!({"session":1})).unwrap();
    assert_eq!(end["files"][0]["kind"], "deleted");
    let erased = end["files"][0]["revision"].clone();
    w.call(
        "activity.decide",
        json!({"session":1, "revision":end["revision"], "keep":false}),
    )
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    // Late gutter queries must not report a conflict to the editor.
    let late = w
        .call(
            "activity.lines",
            json!({"session":1,"path":path,"revision":erased,"version":"old"}),
        )
        .unwrap();
    assert_eq!(late, json!([]));
}

#[test]
fn frozen_decisions_compare_original_bytes_after_reopening_and_preserve_later_edits() {
    let mut w = World::with(&[("old.txt", "old\n")]);
    w.call("settings.agents", json!({"agents":{"keepReview":true}}))
        .unwrap();
    start(&w);
    let path = w.path("new.java");
    let old = w.path("old.txt");
    fs::write(&path, "class 新 {}\n").unwrap();
    fs::write(&old, "改动\n").unwrap();
    let end = w.call("activity.stop", json!({"session":1})).unwrap();
    assert_eq!(end["files"].as_array().unwrap().len(), 2);
    // Neither of these changes affects the normalized editor text.
    fs::write(&path, "class 新 {}\r\n").unwrap();
    let gb = encoding_rs::GB18030.encode("改动\n").0;
    fs::write(&old, &gb).unwrap();
    w.host.close_project(w.id);
    w.id = w.host.open_project(w.root.to_str().unwrap()).unwrap().id;
    w.wait(|e| matches!(e,Event::ProjectStatus{status} if status.id > 1 && !status.loading));
    let frozen = status(&w);
    assert_eq!(frozen["files"].as_array().unwrap().len(), 2);
    for file in frozen["files"].as_array().unwrap() {
        let disk = w.call("fs.read", json!({"path":file["path"]})).unwrap();
        let request = json!({"session":1, "revision":file["revision"], "path":file["path"],
                             "version":disk["version"],"keep":false});
        assert_eq!(w.call("activity.lines", request.clone()).unwrap(), json!([]));
        assert_eq!(
            w.call("activity.decide", request).unwrap_err().code,
            ErrorCode::Conflict
        );
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "class 新 {}\r\n");
    assert_eq!(fs::read(&old).unwrap(), gb.as_ref());
}

#[test]
fn successive_hunk_undo_uses_the_bytes_written_by_the_first_decision() {
    let w = World::with(&[("sample.txt", "a\r\nb\r\nc\r\n")]);
    start(&w);
    fs::write(w.path("sample.txt"), "first\r\nb\r\nlast\r\n").unwrap();
    w.call("activity.stop", json!({"session":1})).unwrap();
    for _ in 0..2 {
        let file = diff(&w, "sample.txt");
        w.call(
            "activity.decide",
            json!({"session":1,"revision":file["file"]["revision"],
             "path":w.path("sample.txt"),"hunk":0,"keep":false}),
        )
        .unwrap();
    }
    assert_eq!(
        fs::read_to_string(w.path("sample.txt")).unwrap(),
        "a\r\nb\r\nc\r\n"
    );
}

#[test]
fn desktop_apps_only_belong_to_a_live_native_watch() {
    let mut w = World::open();
    let session = start(&w)["session"].as_u64().unwrap();
    let apps = |w: &World, id: u64| w.call("activity.desktopApps", json!({"session": id})).unwrap();
    assert_eq!(apps(&w, session), json!([]));
    assert!(
        w.call(
            "activity.chooseDesktop",
            json!({"clear":false,"title":"choose", "path":"C:/app.exe"})
        )
        .is_err()
    );
    assert_eq!(
        w.call(
            "activity.localChat",
            json!({"session":session,"action":"attach","app":"custom"})
        )
        .unwrap(),
        "unsupported"
    );
    w.host = w.host.clone().with_desktop_companion();
    assert_eq!(apps(&w, session + 1), json!([]));
    let allowed = apps(&w, session);
    assert!(allowed.as_array().unwrap().iter().all(|name| {
        cfg!(any(windows, target_os = "macos"))
            && matches!(name.as_str(), Some("ChatGPT" | "Claude" | "DeepSeek Harness"))
    }));
    for name in [
        "unknown",
        "--help",
        "/Applications/ChatGPT.app",
        "Claude --args",
        "",
    ] {
        assert_eq!(
            w.call("activity.openDesktop", json!({"session":session, "app":name}))
                .unwrap(),
            json!(false)
        );
    }
    w.call("activity.stop", json!({"session":session})).unwrap();
    assert_eq!(apps(&w, session), json!([]));
}

#[test]
fn local_chat_is_limited_to_desktop_and_the_matching_watch() {
    let mut w = World::open();
    let session = start(&w)["session"].as_u64().unwrap();
    let run = |w: &World, id: u64, action: &str| {
        w.call("activity.localChat", json!({"session":id,"action":action}))
    };
    // The HTTP host never probes, starts or manipulates a local application.
    for action in ["probe", "authorize", "attach", "check", "cover", "detach"] {
        assert_eq!(run(&w, session, action).unwrap(), "unsupported");
    }
    assert_eq!(run(&w, session, "openURL").unwrap_err().code, ErrorCode::Invalid);
    w.host = w.host.clone().with_desktop_companion();
    let inactive = if cfg!(any(windows, target_os = "macos")) {
        "detached"
    } else {
        "unsupported"
    };
    for action in ["attach", "check", "cover", "authorize"] {
        assert_eq!(run(&w, session + 1, action).unwrap(), inactive);
        assert_eq!(run(&w, 0, action).unwrap(), inactive);
    }
    w.call("activity.stop", json!({"session":session})).unwrap();
    assert_eq!(run(&w, session, "attach").unwrap(), inactive);
}
