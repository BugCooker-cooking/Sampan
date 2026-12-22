mod common;
use common::World;
use sampan_host::ErrorCode;
use serde_json::{Value, json};
use std::fs;

fn save(w: &World, path: &str, text: &str) {
    let mut file = w.call("fs.read", json!({"path":w.path(path)})).unwrap();
    file["text"] = json!(text);
    file["expected"] = file["version"].clone();
    w.call("fs.write", file).unwrap();
}

fn entries(w: &World) -> Value {
    w.call("history.list", json!({})).unwrap()
}

#[test]
fn local_versions_guard_edits_after_preview_and_can_recreate_a_missing_source() {
    let w = World::project(&[
        ("src/甲.java", "class A {}\r\n"),
        (".env", "PASS=secret"),
        ("application.yml", "password: verysecret"),
    ]);
    let path = "src/甲.java";
    save(&w, ".env", "changed");
    save(&w, "application.yml", "changed");
    assert_eq!(entries(&w), json!([]));
    save(&w, path, "class B {}\n");
    let id = entries(&w)[0]["id"].clone();
    let preview = w.call("history.preview", json!({"id":id})).unwrap();
    assert_eq!(preview["text"], "class A {}\n");
    assert_eq!(preview["current"], "class B {}\n");
    fs::write(w.path(path), "edited by someone else").unwrap();
    assert_eq!(
        w.call("history.restore", json!({"id":id,"version":preview["version"]}))
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    assert_eq!(
        fs::read_to_string(w.path(path)).unwrap(),
        "edited by someone else"
    );
    fs::remove_file(w.path(path)).unwrap();
    w.call("history.restore", json!({"id":id,"version":null}))
        .unwrap();
    assert_eq!(fs::read_to_string(w.path(path)).unwrap(), "class A {}\r\n");
    assert!(
        w.call("history.restore", json!({"id":id,"version":null}))
            .is_err()
    );
    assert!(w.call("history.preview", json!({"id":"../../outside"})).is_err());
    w.call("history.clear", json!({"confirmed":true})).unwrap();
    assert_eq!(entries(&w), json!([]));
}

#[test]
fn versions_are_bounded_and_restore_does_not_destroy_the_replaced_content() {
    let w = World::project(&[("A.java", "class A {}")]);
    for i in 0..35 {
        save(&w, "A.java", &format!("class A{i} {{}}"));
    }
    let list = entries(&w);
    assert_eq!(list.as_array().unwrap().len(), 30);
    let id = list[0]["id"].clone();
    let preview = w.call("history.preview", json!({"id":id})).unwrap();
    assert_eq!(preview["text"], "class A33 {}");
    w.call("history.restore", json!({"id":id,"version":preview["version"]}))
        .unwrap();
    assert_eq!(fs::read_to_string(w.path("A.java")).unwrap(), "class A33 {}");
    let previous = w
        .call("history.preview", json!({"id":entries(&w)[0]["id"]}))
        .unwrap();
    assert_eq!(previous["text"], "class A34 {}");
    assert_eq!(fs::read_dir(&w.root).unwrap().count(), 1);
}

#[test]
fn a_rejected_save_does_not_keep_the_other_editors_text() {
    let w = World::project(&[("A.java", "class A {}\n")]);
    let path = w.path("A.java");
    let mut file = w.call("fs.read", json!({"path": path})).unwrap();
    file["expected"] = file["version"].clone();
    file["text"] = json!("class C {}\n");
    fs::write(&path, "class B {}\n").unwrap();
    assert_eq!(w.call("fs.write", file).unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(entries(&w), json!([]));
    assert_eq!(fs::read_to_string(path).unwrap(), "class B {}\n");
}

#[cfg(unix)]
#[test]
fn a_replaced_parent_cannot_redirect_a_restore_to_a_different_package() {
    let w = World::project(&[
        ("src/old/A.java", "class Old {}\n"),
        ("src/new/B.java", "class B {}\n"),
    ]);
    save(&w, "src/old/A.java", "class A {}\n");
    let id = entries(&w)[0]["id"].clone();
    fs::remove_file(w.path("src/old/A.java")).unwrap();
    fs::remove_dir(w.path("src/old")).unwrap();
    let view = w.call("history.preview", json!({"id":id})).unwrap();
    assert!(view["version"].is_null());
    std::os::unix::fs::symlink(w.path("src/new"), w.path("src/old")).unwrap();
    assert_eq!(
        w.call("history.restore", json!({"id":id,"version":null}))
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    assert!(!std::path::Path::new(&w.path("src/new/A.java")).exists());
    assert_eq!(
        fs::read_to_string(w.path("src/new/B.java")).unwrap(),
        "class B {}\n"
    );
}
