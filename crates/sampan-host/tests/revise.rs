//! Refactor through the real RPC boundary and ask javac to check the result.
mod common;
use common::*;
use sampan_host::ErrorCode;
use serde_json::{Value, json};
use std::fs;

const API: &str = "core/src/main/java/shop/core/Tags.java";
const USER: &str = "app/src/main/java/shop/app/Users.java";
const CLASS: &str = "package shop.core;\r\n/** 标签：😀 */\r\npublic class Tags {\r\n    private int discarded = 0;\r\n    private int count;\r\n    private void unused() { count++; }\r\n    public static String tag(String prefix, int code) { return prefix + code; }\r\n}\r\n";
const CALL: &str = "package shop.app;\nimport shop.core.Tags;\nclass Users { String use(int n) { return Tags.tag(\"编号\", n); } }\n";

fn at(w: &World, file: &str, marker: &str, request: Value) -> Value {
    let text = fs::read_to_string(w.path(file)).unwrap().replace("\r\n", "\n");
    let offset = text.find(&marker.replace('|', "")).unwrap() + marker.find('|').unwrap();
    json!({"path":w.path(file),"offset":text[..offset].encode_utf16().count(),"text":text,"request":request})
}

fn preview(w: &World, args: &Value) -> Value {
    w.call("refactor.preview", args.clone()).unwrap()
}

fn checked(w: &World, args: &Value) -> Value {
    let plan = preview(w, args);
    assert!(plan["issue"].is_null(), "{plan}");
    assert!(plan["files"].as_array().is_some_and(|f| !f.is_empty()));
    let mut next = args.clone();
    next["token"] = plan["token"].clone();
    next
}

fn apply(w: &World, args: &Value) -> Value {
    let done = w.call("refactor.apply", checked(w, args)).unwrap();
    if w.has_jdk() {
        let report = w.build();
        assert_eq!(report["ok"], true, "{report}");
    }
    done
}

fn undo(w: &World, done: &Value) {
    w.call("changes.undo", json!({"undo":done["undo"]})).unwrap();
}

fn reorder() -> Value {
    json!({"kind":"signature","parameters":[
        {"source":1,"ty":"int","name":"number","value":""},
        {"source":0,"ty":"String","name":"prefix","value":""},
        {"source":null,"ty":"boolean","name":"enabled","value":"true"}
    ]})
}

#[test]
fn signature_from_a_call_keeps_crlf_and_renames_only_bound_uses() {
    let w = World::with(&[(API, CLASS), (USER, CALL)]);
    let args = at(&w, USER, "Tags.t|ag(", reorder());
    let details = w.call("refactor.inspect", args.clone()).unwrap();
    assert_eq!(details["parameters"][0]["name"], "prefix");
    assert_eq!(details["parameters"][1]["ty"], "int");
    assert_eq!(details["kind"], "method");
    let done = apply(&w, &args);
    assert_eq!(done["files"].as_array().unwrap().len(), 2);
    let text = fs::read_to_string(w.path(API)).unwrap();
    assert!(
        text.contains("tag(int number, String prefix, boolean enabled) { return prefix + number; }"),
        "{text}"
    );
    assert!(!text.replace("\r\n", "").contains('\n'));
    assert!(
        fs::read_to_string(w.path(USER))
            .unwrap()
            .contains("Tags.tag(n, \"编号\", true)")
    );
    undo(&w, &done);
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), CLASS);
    assert_eq!(fs::read_to_string(w.path(USER)).unwrap(), CALL);
}

#[test]
fn preview_cannot_be_reused_after_another_file_changes() {
    let w = World::with(&[(API, CLASS), (USER, CALL)]);
    let args = checked(&w, &at(&w, API, "String |tag(", reorder()));
    w.edit(USER, "编号", "新");
    assert_eq!(
        w.call("refactor.apply", args).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), CLASS);
    assert!(fs::read_to_string(w.path(USER)).unwrap().contains("新"));
}

#[test]
fn refuses_reordered_side_effects_used_parameters_method_references_and_unsafe_defaults() {
    let call = CALL.replace("\"编号\"", "String.valueOf(n)");
    let w = World::with(&[(API, CLASS), (USER, &call)]);
    let args = at(&w, API, "String |tag(", reorder());
    assert_eq!(preview(&w, &args)["issue"], "sideEffects");
    let mut invalid = args.clone();
    invalid["request"]["parameters"][2]["value"] = json!("evil()");
    assert_eq!(preview(&w, &invalid)["issue"], "invalidParameter");
    let mut remove = args.clone();
    remove["request"]["parameters"] = json!([]);
    assert_eq!(preview(&w, &remove)["issue"], "usedParameter");
    w.edit(
        USER,
        "String use(int n) { return Tags.tag(String.valueOf(n), n); }",
        "java.util.function.BiFunction<String,Integer,String> f = Tags::tag;",
    );
    assert_eq!(preview(&w, &args)["issue"], "methodReference");
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), CLASS);
}

#[test]
fn unused_is_scoped_and_safe_delete_rechecks_references() {
    let w = World::with(&[(API, CLASS), (USER, CALL)]);
    let unused = w.call("refactor.unused", json!({"path":w.path(API)})).unwrap();
    assert_eq!(unused.as_array().unwrap().len(), 2, "{unused}");
    assert_eq!(unused[0]["title"], "discarded");
    let delete = |marker| at(&w, API, marker, json!({"kind":"delete"}));
    for marker in ["class T|ags", "int c|ount", "String t|ag("] {
        let check = preview(&w, &delete(marker));
        assert_eq!(check["issue"], "inUse", "{check}");
        assert!(!check["places"].as_array().unwrap().is_empty());
    }
    let done = apply(&w, &delete("void |unused"));
    assert!(!fs::read_to_string(w.path(API)).unwrap().contains("unused"));
    undo(&w, &done);
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), CLASS);
}

#[test]
fn delete_does_not_drop_a_whole_group_or_side_effects() {
    let file = "class X { private int a = f(); private int x, y; private int f(){return 1;} private void log(){ } String s=\"log\"; }";
    let w = World::project(&[("X.java", file)]);
    let issue = |s| preview(&w, &at(&w, "X.java", s, json!({"kind":"delete"})))["issue"].clone();
    assert_eq!(issue("int |a"), "sideEffects");
    assert_eq!(issue("int |x"), "unsupported");
    assert_eq!(issue("void |log"), "uncertain");
    assert_eq!(fs::read_to_string(w.path("X.java")).unwrap(), file);
}

#[test]
fn move_updates_qualified_uses_resources_old_package_dependencies_and_undo() {
    const A: &str = "package shop.core;\r\npublic class Tags {\r\n    public Price price() { return new Price(10); }\r\n}\r\n";
    const OLD: &str = "core/src/main/java/shop/core/Factory.java";
    const OTHER: &str = "package shop.core;\nclass Factory { Tags create(){ return new Tags(); } }\n";
    const XML: &str = "app/src/main/resources/tags.xml";
    let call =
        "package shop.app;\nimport shop.core.Tags;\nclass Users { Tags tags = new shop.core.Tags(); }\n";
    let w = World::with(&[
        (API, A),
        (USER, call),
        (OLD, OTHER),
        (XML, "<item class=\"shop.core.Tags\"/>\n"),
    ]);
    let args = at(
        &w,
        API,
        "class T|ags",
        json!({"kind":"move","package":"shop.domain.tags"}),
    );
    let first = preview(&w, &args);
    assert_eq!(first["files"].as_array().unwrap().len(), 4, "{first}");
    assert!(!w.root.join("core/src/main/java/shop/domain").exists());
    let done = apply(&w, &args);
    let to = w.root.join("core/src/main/java/shop/domain/tags/Tags.java");
    assert!(!w.root.join(API).exists());
    let moved = fs::read_to_string(&to).unwrap();
    assert!(
        moved.contains("package shop.domain.tags;\r\nimport shop.core.Price;"),
        "{moved}"
    );
    assert!(
        fs::read_to_string(w.path(OLD))
            .unwrap()
            .contains("import shop.domain.tags.Tags;")
    );
    assert!(
        fs::read_to_string(w.path(USER))
            .unwrap()
            .contains("new shop.domain.tags.Tags()")
    );
    assert!(
        fs::read_to_string(w.path(XML))
            .unwrap()
            .contains("shop.domain.tags.Tags")
    );
    undo(&w, &done);
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), A);
    assert_eq!(fs::read_to_string(w.path(OLD)).unwrap(), OTHER);
    assert!(!to.exists());
    assert!(!w.root.join("core/src/main/java/shop/domain").exists());
}

#[test]
fn move_respects_visibility_package_syntax_and_existing_destinations() {
    let src = "package shop.core;\npublic class Tags { Hidden field; }\n";
    let w = World::with(&[
        (API, src),
        (
            "core/src/main/java/shop/core/Hidden.java",
            "package shop.core; class Hidden {}",
        ),
    ]);
    let issue = |name| {
        preview(
            &w,
            &at(&w, API, "class |Tags", json!({"kind":"move","package":name})),
        )["issue"]
            .clone()
    };
    assert_eq!(issue("shop.domain"), "inaccessible");
    assert_eq!(issue("..outside"), "invalidName");
    assert_eq!(issue("shop.CON"), "invalidName");
    assert_eq!(issue("shop.core"), "same");
    let taken = w.root.join("core/src/main/java/shop/domain/Tags.java");
    fs::create_dir_all(taken.parent().unwrap()).unwrap();
    fs::write(&taken, "existing").unwrap();
    assert_eq!(issue("shop.domain"), "conflict");
    assert_eq!(fs::read_to_string(taken).unwrap(), "existing");
}

#[test]
fn deleting_an_unused_compilation_unit_is_undoable_but_never_overwrites_a_replacement() {
    let w = World::with(&[(API, CLASS)]);
    let args = at(&w, API, "class T|ags", json!({"kind":"delete"}));
    assert_eq!(preview(&w, &args)["files"][0]["destination"], Value::Null);
    let done = apply(&w, &args);
    assert_eq!(done["removed"], json!([w.path(API)]));
    assert!(!w.root.join(API).exists());
    fs::write(w.path(API), "another file").unwrap();
    assert_eq!(
        w.call("changes.undo", json!({"undo":done["undo"]}))
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), "another file");
    fs::remove_file(w.path(API)).unwrap();
    undo(&w, &done);
    assert_eq!(fs::read_to_string(w.path(API)).unwrap(), CLASS);
}

#[test]
fn unused_members_skip_annotated_code_serialization_hooks_and_text_references() {
    let w = World::project(&[(
        "X.java",
        r#"class X {
    private static final long serialVersionUID = 1L;
    @Deprecated private void annotated(){}
    private void readResolve(){}
    private void actuallyUsed(){}
    String name = "actuallyUsed";
    private int candidate;
}"#,
    )]);
    let places = w.call("refactor.unused", json!({"path":null})).unwrap();
    assert_eq!(places.as_array().unwrap().len(), 1, "{places}");
    assert_eq!(places[0]["title"], "candidate");
    let issue = |s| preview(&w, &at(&w, "X.java", s, json!({"kind":"delete"})))["issue"].clone();
    assert_eq!(issue("void |annotated"), "framework");
    assert_eq!(issue("void |readResolve"), "framework");
    assert_eq!(issue("void |actuallyUsed"), "uncertain");
}

#[test]
fn removal_of_an_unused_parameter_preserves_other_annotations_and_verifies_the_call() {
    let class = CLASS.replace(
        "int code) { return prefix + code;",
        "final int code, long ignored) { return prefix + code;",
    );
    let call = CALL.replace(", n);", ", n, 8L);");
    let w = World::with(&[(API, &class), (USER, &call)]);
    let mut args = at(&w, API, "String |tag(", reorder());
    args["request"]["parameters"].as_array_mut().unwrap().pop();
    let done = apply(&w, &args);
    assert!(
        fs::read_to_string(w.path(API))
            .unwrap()
            .contains("tag(final int number, String prefix)")
    );
    assert!(
        fs::read_to_string(w.path(USER))
            .unwrap()
            .contains("Tags.tag(n, \"编号\")")
    );
    undo(&w, &done);
}

#[test]
fn inherited_method_and_method_overload_are_not_changed_as_a_group_by_accident() {
    let w = World::open();
    let signature = json!({"kind":"signature","parameters":[]});
    let args = at(
        &w,
        "core/src/main/java/shop/core/Greeter.java",
        "String |greet",
        signature.clone(),
    );
    assert_eq!(preview(&w, &args)["issue"], "hierarchy");
    let w = World::project(&[("X.java", "class X { void f(int a){} void f(long a){} }")]);
    let args = at(&w, "X.java", "void |f(int", signature);
    assert_eq!(preview(&w, &args)["issue"], "conflict");
}

fn add_flag() -> Value {
    json!({"kind":"signature","parameters":[
        {"source":0,"ty":"int","name":"x","value":""},
        {"source":null,"ty":"boolean","name":"y","value":"false"}
    ]})
}

#[test]
fn a_signature_cannot_silently_create_an_override_or_break_an_implicit_lambda() {
    let w = World::project(&[(
        "X.java",
        "class A { void f(int x){} } class B extends A { void f(int x, boolean y){} } class X { void use() { A a = new B(); a.f(1); } }",
    )]);
    let args = at(&w, "X.java", "void |f(int x)", add_flag());
    let result = preview(&w, &args);
    assert_eq!(result["issue"], "hierarchy", "{result}");
    let w = World::project(&[(
        "X.java",
        "interface F { int map(int x); } class X { F f = x -> x + 1; }",
    )]);
    let args = at(&w, "X.java", "int |map(", add_flag());
    let result = preview(&w, &args);
    assert_eq!(result["issue"], "functional", "{result}");
    // Parameter names are not part of the function type.
    let args = at(
        &w,
        "X.java",
        "int |map(",
        json!({"kind":"signature","parameters":[
            {"source":0,"ty":"int","name":"amount","value":""}
        ]}),
    );
    checked(&w, &args);
}

#[test]
fn move_only_rewrites_qualified_references_bound_to_the_type() {
    const CLASS: &str = "package a; public class Account { public static int number=5; }";
    const OTHER: &str = r#"package q;
class Totals { int Account; }
class Existing {
    String label = "a.Account"; // a.Account
    int f(Totals a, Totals b) { return a.Account; }
    a.Account ref = new a.Account();
    int value() { return a.Account.number; }
}
"#;
    let w = World::project(&[("a/Account.java", CLASS), ("q/Existing.java", OTHER)]);
    let args = at(
        &w,
        "a/Account.java",
        "class |Account",
        json!({"kind":"move","package":"b"}),
    );
    let done = apply(&w, &args);
    let expected = OTHER
        .replace(
            "a.Account ref = new a.Account()",
            "b.Account ref = new b.Account()",
        )
        .replace("a.Account.number", "b.Account.number");
    assert_eq!(fs::read_to_string(w.path("q/Existing.java")).unwrap(), expected);
    undo(&w, &done);
    assert_eq!(fs::read_to_string(w.path("q/Existing.java")).unwrap(), OTHER);
}

#[test]
fn move_rechecks_unedited_files_that_can_see_the_destination() {
    for file in [
        "package b; import c.*; class Existing { Thing value; }",
        "package b; import b.*; import c.*; class Existing { Thing value; }",
        "package other; import b.*; import c.*; class Existing { Thing value; }",
    ] {
        let w = World::project(&[
            ("a/Thing.java", "package a; public class Thing {}"),
            ("c/Thing.java", "package c; public class Thing {}"),
            ("b/Other.java", "package b; public class Other {}"),
            ("b/Existing.java", file),
        ]);
        let args = at(
            &w,
            "a/Thing.java",
            "class |Thing",
            json!({"kind":"move","package":"b"}),
        );
        let result = preview(&w, &args);
        assert_eq!(result["issue"], "uncertain", "{file} {result}");
        assert!(!w.root.join("b/Thing.java").exists());
    }
}

#[test]
fn a_scala_reference_blocks_delete_and_cannot_be_bypassed_by_changing_a_signature() {
    let w = World::project(&[
        (
            "p/Helper.java",
            "package p; public class Helper { public static int calc(int x) { return x; } }",
        ),
        (
            "Use.scala",
            "import p.Helper\nobject Use { val n = Helper.calc(3) }\n",
        ),
    ]);
    let delete = preview(
        &w,
        &at(&w, "p/Helper.java", "class |Helper", json!({"kind":"delete"})),
    );
    assert_eq!(delete["issue"], "inUse", "{delete}");
    let edit = preview(&w, &at(&w, "p/Helper.java", "int |calc(", add_flag()));
    assert_eq!(edit["issue"], "uncertain", "{edit}");
    assert!(edit["places"][0]["path"].as_str().unwrap().ends_with("Use.scala"));
    let moving = preview(
        &w,
        &at(
            &w,
            "p/Helper.java",
            "class |Helper",
            json!({"kind":"move","package":"q"}),
        ),
    );
    assert_eq!(moving["issue"], "uncertain", "{moving}");
}

#[test]
fn moving_the_last_class_does_not_leave_an_invalid_wildcard_import() {
    let w = World::project(&[
        ("a/Thing.java", "package a;\npublic class Thing {}\n"),
        (
            "c/Use.java",
            "package c;\nimport a.*;\npublic class Use { Thing value; }\n",
        ),
        ("c/Unused.java", "package c;\nimport a.*;\nclass Unused {}\n"),
    ]);
    let args = at(
        &w,
        "a/Thing.java",
        "class |Thing",
        json!({"kind":"move","package":"b"}),
    );
    let done = apply(&w, &args);
    for file in ["c/Use.java", "c/Unused.java"] {
        assert!(!fs::read_to_string(w.path(file)).unwrap().contains("import a.*;"));
    }
    assert!(
        fs::read_to_string(w.path("c/Use.java"))
            .unwrap()
            .contains("import b.Thing;")
    );
    undo(&w, &done);
    assert!(
        fs::read_to_string(w.path("c/Unused.java"))
            .unwrap()
            .contains("import a.*;")
    );
}

#[test]
fn a_new_caller_appearing_after_preview_blocks_deletion_even_before_the_watcher_fires() {
    let w = World::project(&[(
        "Helper.java",
        "class Helper { static int value() { return 42; } }\n",
    )]);
    let args = checked(
        &w,
        &at(&w, "Helper.java", "int |value(", json!({"kind":"delete"})),
    );
    fs::write(
        w.path("NewClient.java"),
        "class NewClient { int v = Helper.value(); }",
    )
    .unwrap();
    assert_eq!(
        w.call("refactor.apply", args).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert!(
        fs::read_to_string(w.path("Helper.java"))
            .unwrap()
            .contains("static int value")
    );
}

#[cfg(unix)]
#[test]
fn group_undo_never_writes_through_a_replaced_parent_even_for_matching_text() {
    let w = World::project(&[("a/X.java", "package a; class X { private int unused; }\n")]);
    let args = at(&w, "a/X.java", "int |unused", json!({"kind":"delete"}));
    let change = w.call("refactor.apply", checked(&w, &args)).unwrap();
    let same = fs::read_to_string(w.path("a/X.java")).unwrap();
    fs::rename(w.path("a"), w.path("original")).unwrap();
    fs::create_dir(w.path("other")).unwrap();
    fs::write(w.path("other/X.java"), &same).unwrap();
    std::os::unix::fs::symlink(w.path("other"), w.path("a")).unwrap();
    assert_eq!(
        w.call("changes.undo", json!({"undo":change["undo"]}))
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    assert_eq!(fs::read_to_string(w.path("other/X.java")).unwrap(), same);
    fs::remove_file(w.path("a")).unwrap();
    fs::rename(w.path("original"), w.path("a")).unwrap();
    undo(&w, &change);
    assert!(
        fs::read_to_string(w.path("a/X.java"))
            .unwrap()
            .contains("int unused")
    );
}
