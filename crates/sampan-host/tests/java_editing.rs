//! Java editing requests go through the same UTF-16 cursor as the desktop.

mod common;

use common::World;
use serde_json::{Value, json};

fn cursor(w: &World, path: &str, marked: &str) -> Value {
    let (before, after) = marked.split_once('|').unwrap();
    json!({
        "path": w.path(path),
        "text": format!("{before}{after}"),
        "offset": before.encode_utf16().count(),
    })
}

fn ask(w: &World, method: &str, path: &str, marked: &str) -> Value {
    w.call(method, cursor(w, path, marked)).unwrap()
}

fn complete(w: &World, marked: &str) -> Vec<Value> {
    ask(w, "java.complete", "client/Use.java", marked)["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn labels(items: &[Value]) -> Vec<&str> {
    items.iter().map(|i| i["label"].as_str().unwrap()).collect()
}

const TOOLS: &str = r#"package api;
public class Tools extends Parent implements Helpers {
    public static int limitValue;
    public static String lookup(int number) { return ""; }
    public static String lookup(String text) { return text; }
    public static int length() { return 1; }
    public int localOnly;
    public int lowerCase() { return 0; }
    private static int locked;
    protected static int level;
    static int libraryOnly;
    public static class Label {}
    public class Link {}
    private static class Lost {}
}
class Parent {
    public static int legacy;
    protected int inherited;
    int internal;
}
interface Helpers {
    static void listen() {}
}
class HiddenTool { public static int leaked; }
"#;

#[test]
fn static_imports_offer_visible_names_and_insert_bare_method_names() {
    let w = World::project(&[("api/Tools.java", TOOLS)]);
    let imports = complete(&w, "package client; import static api.Tools.l|; class Use {}");
    let names = labels(&imports);
    assert_eq!(names.iter().filter(|n| **n == "lookup").count(), 1, "{names:?}");
    assert!(names.contains(&"legacy") && names.contains(&"Label"), "{names:?}");
    for invalid in [
        "localOnly",
        "lowerCase",
        "locked",
        "level",
        "libraryOnly",
        "Link",
        "Lost",
        "listen",
    ] {
        assert!(!names.contains(&invalid), "{invalid} in {names:?}");
    }
    let method = imports.iter().find(|i| i["label"] == "lookup").unwrap();
    assert_eq!(method["insert"], "lookup");
    assert!(method["import"].is_null());
    let all = complete(&w, "package client;\nimport static api.Tools.|\nclass Use {}");
    assert!(labels(&all).contains(&"*"), "{all:?}");
    let spaced = complete(
        &w,
        "package client; import static api . Tools . loo|; class Use {}",
    );
    assert!(labels(&spaced).contains(&"lookup"));
    let hidden = complete(
        &w,
        "package client; import static api.HiddenTool.le|; class Use {}",
    );
    assert!(hidden.is_empty(), "{hidden:?}");
    let plain = complete(&w, "package client; import api.Tools.lo|; class Use {}");
    assert!(!labels(&plain).contains(&"lookup"));
}

#[test]
fn explicitly_imported_and_wildcard_static_members_are_available_in_code() {
    let w = World::project(&[
        ("api/Tools.java", TOOLS),
        (
            "api/Second.java",
            "package api; public class Second { public static String limitValue; }",
        ),
    ]);
    let body = |imports: &str, marked: &str| {
        complete(
            &w,
            &format!("package client;\n{imports}\nclass Use {{ static void run() {{ {marked}; }} }}"),
        )
    };
    let direct = body("import static api.Tools.lookup;", "lo|");
    let calls: Vec<_> = direct.iter().filter(|i| i["label"] == "lookup").collect();
    assert_eq!(calls.len(), 2, "{direct:?}");
    assert!(
        calls
            .iter()
            .all(|i| i["insert"] == "lookup(${})" && i["import"].is_null())
    );
    assert!(!labels(&body("import static api.Tools.lookup;", "lim|")).contains(&"limitValue"));
    let all = body("import static api.Tools.*;", "l|");
    let names = labels(&all);
    for valid in ["lookup", "limitValue", "length", "legacy", "Label"] {
        assert!(names.contains(&valid), "{valid} missing from {names:?}");
    }
    for invalid in [
        "localOnly",
        "lowerCase",
        "locked",
        "level",
        "libraryOnly",
        "Lost",
        "listen",
    ] {
        assert!(!names.contains(&invalid), "{invalid} in {names:?}");
    }
    assert!(all.iter().find(|i| i["label"] == "Label").unwrap()["import"].is_null());
    let existing = body("import static api.Tools.*;", "loo|(42)");
    assert!(
        existing
            .iter()
            .any(|i| i["label"] == "lookup" && i["insert"] == "lookup")
    );
    let shadow = body("import static api.Tools.*;", "String limitValue = null; lim|");
    let visible: Vec<_> = shadow.iter().filter(|i| i["label"] == "limitValue").collect();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0]["kind"], "variable");
    let ambiguous = body("import static api.Tools.*; import static api.Second.*;", "lim|");
    assert!(!labels(&ambiguous).contains(&"limitValue"));
    let explicit = body(
        "import static api.Second.*; import static api.Tools.limitValue;",
        "lim|",
    );
    assert!(
        explicit
            .iter()
            .any(|i| i["label"] == "limitValue" && i["detail"] == "int")
    );
}

#[test]
fn static_boundaries_keep_instances_of_inner_classes_and_explicit_receivers() {
    let w = World::project(&[("api/Tools.java", TOOLS)]);
    let at = |body: &str| {
        complete(
            &w,
            &format!(
                "package client; class Use extends api.Tools {{
            static int ownStatic;
            int ownField;
            void ownMethod() {{}}
            {body}
        }}"
            ),
        )
    };
    for body in [
        "static void run() { |; }",
        "static { |; }",
        "static Object value = |;",
        "static void run() { Runnable r = () -> { |; }; }",
    ] {
        let items = at(body);
        let names = labels(&items);
        for valid in ["ownStatic", "limitValue", "level"] {
            assert!(names.contains(&valid), "{valid} missing in {body}: {names:?}");
        }
        for invalid in [
            "ownField",
            "ownMethod",
            "this",
            "super",
            "localOnly",
            "inherited",
            "internal",
            "listen",
            "libraryOnly",
        ] {
            assert!(!names.contains(&invalid), "{invalid} in {body}: {names:?}");
        }
    }
    let inner = at("static class Inner { int inside; void f() { |; } }");
    let names = labels(&inner);
    assert!(
        names.contains(&"inside") && names.contains(&"ownStatic") && names.contains(&"this"),
        "{names:?}"
    );
    assert!(
        !names.contains(&"ownField") && !names.contains(&"inherited"),
        "{names:?}"
    );
    let instance = at("class Inner { void f() { |; } }");
    assert!(labels(&instance).contains(&"ownField"));
    assert!(labels(&instance).contains(&"inherited"));
    assert!(!labels(&instance).contains(&"internal"));
    let other = at("static void f(Use u) { u.own|; }");
    assert!(labels(&other).contains(&"ownMethod"));
    assert!(at("static void f() { this.|; }").is_empty());
    assert!(at("Use instance; static void f() { instance.own|; }").is_empty());
    assert!(at("Use get() {return this;} static void f() { get().own|; }").is_empty());
    assert!(!labels(&at("static void f() { Use.|; }")).contains(&"this"));
}

#[test]
fn inaccessible_types_and_illegal_method_references_are_not_suggested() {
    let w = World::project(&[("api/Tools.java", TOOLS)]);
    let at = |text: &str| {
        complete(
            &w,
            &format!("package client; import api.Tools; class Use {{ void f(Tools obj) {{ {text}; }} }}"),
        )
    };
    for name in ["HiddenTool", "Lost"] {
        assert!(!labels(&at(&format!("{name}|"))).contains(&name));
    }
    let nested = at("Tools.|");
    for invalid in ["Lost", "listen", "this", "level", "libraryOnly"] {
        assert!(!labels(&nested).contains(&invalid), "{invalid} in {nested:?}");
    }
    let qualified = complete(&w, "package client; import api.Hid|; class Use {}");
    assert!(!labels(&qualified).contains(&"HiddenTool"));
    let bound = at("Object r = obj::|");
    let names = labels(&bound);
    assert!(names.contains(&"lowerCase"), "{names:?}");
    assert!(!names.contains(&"new") && !names.contains(&"lookup"), "{names:?}");
    let unbound = at("Object r = Tools::|");
    let names = labels(&unbound);
    assert!(
        names.contains(&"new") && names.contains(&"lookup") && names.contains(&"lowerCase"),
        "{names:?}"
    );
}

#[test]
fn inherited_generic_signatures_are_substituted_and_overrides_are_shown_once() {
    let w = World::project(&[(
        "api/Store.java",
        "package api; public class Store<T> {
        public T save(T value) { return value; }
        public T save(int id, T value) { return value; }
        public <T> T sample(T input) { return input; }
    }",
    )]);
    let text = "package client; import api.Store; class Use extends Store<String> {
        public String save(String item) { return item; }
        void f() { this.sa|; }
    }";
    let offered = complete(&w, text);
    let signatures: Vec<_> = offered
        .iter()
        .filter(|i| i["label"] == "save")
        .map(|i| i["signature"].as_str().unwrap())
        .collect();
    assert_eq!(signatures, ["(String item)", "(int id, String value)"]);
    let shadow = offered.iter().find(|i| i["label"] == "sample").unwrap();
    assert_eq!(shadow["signature"], "(T input)");
    assert_eq!(shadow["detail"], "T");
    assert!(
        offered
            .iter()
            .filter(|i| i["label"] == "save")
            .all(|i| i["detail"] == "String")
    );
}

#[test]
fn jdk_static_overloads_and_nested_types_work_in_imports_and_expressions() {
    let w = World::open();
    if !w.has_jdk() {
        return;
    }
    let imported = complete(
        &w,
        "package client;\nimport static java.lang.Math.ma|;\nclass Use {}",
    );
    assert_eq!(labels(&imported).iter().filter(|n| **n == "max").count(), 1);
    let bound = complete(
        &w,
        "package client;\nimport static java.lang.Math.max;\nclass Use { int f() { return ma|; } }",
    );
    assert!(bound.iter().filter(|i| i["label"] == "max").count() >= 4);
    assert_eq!(bound[0]["label"], "max");
    assert_eq!(bound[0]["detail"], "int");
    let nested = complete(
        &w,
        "package client;\nimport static java.util.Map.En|;\nclass Use {}",
    );
    assert!(labels(&nested).contains(&"Entry"), "{nested:?}");
    let map = complete(
        &w,
        "package client; import java.util.Map; class Use { void f() { Map.En|; } }",
    );
    assert!(labels(&map).contains(&"Entry"));
    let generic = complete(
        &w,
        "package client; import java.util.List; class Use { void f(List<String> l) { l.ad|; } }",
    );
    assert!(
        generic
            .iter()
            .any(|i| i["label"] == "add" && i["signature"].as_str().unwrap().starts_with("(String"))
    );
}

#[test]
fn matching_is_consistent_for_unicode_initials_and_blank_contexts() {
    let w = World::project(&[("client/Use.java", "package client; class Previous {}")]);
    let at = |word: &str| {
        let text = format!(
            "package client; class Use {{ void f(int get_order_count, int 查询订单详情) {{ int n = {word}|; }} }}"
        );
        ask(&w, "java.complete", "client/Use.java", &text)
    };
    assert_eq!(at("")["complete"], false);
    assert_eq!(at("goc")["items"][0]["label"], "get_order_count");
    assert_eq!(at("订单详")["items"][0]["label"], "查询订单详情");
    assert!(!labels(at("Previ")["items"].as_array().unwrap()).contains(&"Previous"));
    let dot = complete(&w, "package client; class Use { void run() { this.|; } }");
    assert!(labels(&dot).contains(&"run"));
}

#[test]
fn a_static_import_links_all_overloads_while_calls_link_their_own_declaration() {
    let path = "client/Use.java";
    let use_source = r#"package client;
import static api.Tools.lookup;
class Use {
    String first = lookup(42);
    String second = lookup("value");
}"#;
    let w = World::project(&[("api/Tools.java", TOOLS), (path, use_source)]);
    let all = w.at("java.definition", path, "Tools.loo|kup;");
    let titles: Vec<_> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["lookup(int number)", "lookup(String text)"]);
    let one = w.at("java.definition", path, "loo|kup(\"value\")");
    assert_eq!(one.as_array().unwrap().len(), 1);
    assert_eq!(one[0]["title"], "lookup(String text)");
    let references = w.at("java.references", "api/Tools.java", "loo|kup(String text)");
    let matches = references["matches"].as_array().unwrap();
    let lines: Vec<_> = matches
        .iter()
        .map(|i| i["span"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [4, 1, 4], "{matches:?}");
    let from_import = w.at("java.references", path, "Tools.loo|kup;");
    assert_eq!(
        from_import["matches"].as_array().unwrap().len(),
        5,
        "{from_import}"
    );
    let highlighted = w.at("java.occurrences", path, "loo|kup(\"value\")");
    assert_eq!(highlighted.as_array().unwrap().len(), 2, "{highlighted}");
}

#[test]
fn competing_static_imports_prefer_explicit_bindings_and_never_pick_the_first_conflict() {
    let path = "client/Use.java";
    let use_source = r#"package client;
import static api.Left.*;
import static api.Right.*;
class Use {
    int a = parse(42);
    int b = parse("x");
    int c = limit;
    int d = clash(1);
}"#;
    let w = World::project(&[
        (path, use_source),
        (
            "api/Left.java",
            "package api; public class Left { public static int limit; public static int parse(int n){return 1;} public static int clash(int n){return n;} }",
        ),
        (
            "api/Right.java",
            "package api; public class Right { public static int limit; public static int parse(String s){return 2;} public static int clash(int x){return x;} }",
        ),
    ]);
    let location = |mark: &str| w.at("java.definition", path, mark);
    assert_eq!(location("par|se(42)")[0]["container"], "api.Left");
    assert_eq!(location("par|se(\"x\")")[0]["container"], "api.Right");
    assert_eq!(location("li|mit;"), json!([]));
    assert_eq!(location("cla|sh(1)"), json!([]));
    let explicit = use_source
        .replace("Right.*", "Right.limit")
        .replace("= limit;", "= li|mit;");
    let chosen = ask(&w, "java.definition", path, &explicit);
    assert_eq!(chosen[0]["container"], "api.Right");
    let refs = w.at("java.references", "api/Right.java", "par|se(String");
    assert_eq!(refs["matches"].as_array().unwrap().len(), 2, "{refs}");
    assert_eq!(refs["matches"][1]["span"]["line"], 5);
    let clash = w.at("java.references", "api/Left.java", "cla|sh(int");
    assert_eq!(clash["matches"].as_array().unwrap().len(), 1, "{clash}");
}

#[test]
fn usages_resolve_the_editor_declarations_and_search_the_actual_buffer() {
    let source = "package p;\npublic class Box {\n    public int size() { return 1; }\n}\n";
    let disk = source.replace('\n', "\r\n");
    let calls = "package p;\nclass Use { int f(Box box) { return box.size(); } }";
    let w = World::project(&[("p/Box.java", &disk), ("p/Use.java", calls)]);
    let usages = |path: &str, marked: &str| {
        let result = ask(&w, "java.references", path, marked);
        result["matches"].as_array().unwrap().clone()
    };

    // The editor normalizes line endings. Byte offsets after CRLF differ
    // even if the user has not touched the file.
    let normalized = source.replace("size", "si|ze");
    let found = usages("p/Box.java", &normalized);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0]["span"]["line"], 2);
    assert_eq!(found[1]["path"], w.path("p/Use.java"));

    let edited = "package p;\npublic class Box {\n    /** 🍒 current */\n    public int si|ze() { return 2; }\n    int twice() { return size() * 2; }\n}";
    let found = usages("p/Box.java", edited);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found[0]["span"]["line"], 3);
    assert_eq!(found[1]["span"]["line"], 4);
    assert_eq!(found[2]["path"], w.path("p/Use.java"));
    assert_eq!(ask(&w, "java.hover", "p/Box.java", edited)["doc"], "🍒 current");

    // Only the current caller has changed, including a supplementary
    // character before the first occurrence on the same line.
    let caller = "package p;\nclass Use { int f(Box x) { /* 🍒 */ return x.si|ze() + x.size(); } }";
    let found = usages("p/Use.java", caller);
    assert_eq!(found.len(), 3, "{found:?}");
    let first = caller.lines().nth(1).unwrap().split_once("si|ze").unwrap().0;
    assert_eq!(found[1]["span"]["column"], first.encode_utf16().count());
    assert!(
        found[1]["lineText"]
            .as_str()
            .unwrap()
            .contains("x.size() + x.size()")
    );
    assert_eq!(
        found[0]["span"]["line"], 2,
        "an earlier request must not mutate the index"
    );
    assert_eq!(std::fs::read_to_string(w.root.join("p/Box.java")).unwrap(), disk);
}

#[test]
fn usages_of_unsaved_constructor_and_new_type_do_not_mix_overloads() {
    let saved = "package p;\nclass Entry { Entry() {} }";
    let edited = "package p;\nclass Entry { Entry() {} Ent|ry(int n) {} }";
    let calls = "package p;\nclass Use { Entry a = new Entry(); Entry b = new Entry(42); }";
    let w = World::project(&[("p/Entry.java", saved), ("p/Use.java", calls)]);
    let result = ask(&w, "java.references", "p/Entry.java", edited);
    let matches = result["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 2, "{matches:?}");
    assert_eq!(
        matches[1]["span"]["column"],
        calls.lines().nth(1).unwrap().find("Entry(42)").unwrap()
    );
    let fresh = "package p; class New|Type { NewType other; }";
    let result = ask(&w, "java.references", "p/NewType.java", fresh);
    assert_eq!(result["matches"].as_array().unwrap().len(), 2, "{result}");
}

#[test]
fn find_implementations_follows_specialized_parameters_instead_of_arity() {
    let api = "package api; public interface Port<T> { void send(T value); }";
    let paths = [
        ("api/Port.java", api),
        (
            "app/Layer.java",
            "package app; import api.Port; abstract class Layer<U> implements Port<U> {}",
        ),
        (
            "app/NumberPort.java",
            "package app; class NumberPort extends Layer<Integer> {
    public void send(String other) {}
    public void send(Integer number) {}
}",
        ),
        (
            "app/DoublePort.java",
            "package app; class DoublePort extends Layer<Double> {
    public void send(Double number) {}
}",
        ),
        (
            "app/Overload.java",
            "package app; abstract class Overload extends Layer<Integer> {
    public void send(String text) {}
}",
        ),
        (
            "app/Forward.java",
            "package app; abstract class Forward<V> extends Layer<V> {
    public void send(long other) {}
    public void send(V item) {}
}",
        ),
    ];
    let w = World::project(&paths);
    let declarations = ask(
        &w,
        "java.implementations",
        "api/Port.java",
        &api.replace("send", "se|nd"),
    );
    let titles: Vec<_> = declarations
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        ["send(Double number)", "send(V item)", "send(Integer number)"]
    );
    let above = w.at("java.overridden", "app/Forward.java", "void se|nd(long");
    assert!(above.as_array().unwrap().is_empty(), "{above}");
    let above = w.at("java.overridden", "app/Forward.java", "void se|nd(V");
    assert_eq!(above[0]["title"], "send(T value)");
    let receiver = "package app; import api.Port; class Use { void f(Port<Integer> p) { p.se|nd(1); } }";
    let typed = ask(&w, "java.implementations", "app/Use.java", receiver);
    let typed: Vec<_> = typed
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["title"].as_str().unwrap())
        .collect();
    assert_eq!(typed, ["send(V item)", "send(Integer number)"]);

    let references = ask(
        &w,
        "java.references",
        "api/Port.java",
        &api.replace("send", "se|nd"),
    );
    assert_eq!(references["matches"].as_array().unwrap().len(), 4, "{references}");

    let replacement = format!(
        "{}\nclass NewPort implements Port<String> {{ public void send(String name) {{}} }}",
        api.replace("send", "se|nd")
    );
    let current = ask(&w, "java.implementations", "api/Port.java", &replacement);
    assert_eq!(current[0]["title"], "send(String name)");
    assert_eq!(current[0]["span"]["line"], 1);
    assert_eq!(current.as_array().unwrap().len(), 4);
}

#[test]
fn hidden_and_inaccessible_methods_are_not_implementations() {
    let w = World::project(&[
        (
            "base/Base.java",
            "package base; public class Base {
    public static void utility() {}
    private void secret() {}
    void internal() {}
    protected void hook(int[] p) {}
}",
        ),
        (
            "app/Child.java",
            "package app; class Child extends base.Base {
    public static void utility() {}
    public void secret() {}
    public void internal() {}
    public void hook(int p) {}
}",
        ),
        (
            "base/Local.java",
            "package base; class Local extends Base { void internal() {} }",
        ),
    ]);
    for name in ["utility", "secret", "hook"] {
        let matches = w.at(
            "java.implementations",
            "base/Base.java",
            &format!("void |{name}("),
        );
        assert!(matches.as_array().unwrap().is_empty(), "{matches}");
    }
    let matches = w.at("java.implementations", "base/Base.java", "void int|ernal(");
    assert_eq!(matches.as_array().unwrap().len(), 1, "{matches}");
    assert_eq!(matches[0]["container"], "base.Local");
    let above = w.at("java.overridden", "app/Child.java", "void int|ernal(");
    assert!(above.as_array().unwrap().is_empty(), "{above}");
    let references = w.at("java.references", "base/Base.java", "void int|ernal(");
    assert_eq!(references["matches"].as_array().unwrap().len(), 2, "{references}");
}

#[test]
fn two_implementers_inheriting_one_generic_method_lead_to_one_source_location() {
    let w = World::project(&[
        (
            "api/Writer.java",
            "package api; public interface Writer<T> { void write(T value); }",
        ),
        (
            "app/Base.java",
            "package app; public class Base<T> { public void write(int n) {} public void write(T item) {} }",
        ),
        (
            "app/Child.java",
            "package app; class Child extends Base<String> implements api.Writer<String> {}",
        ),
        (
            "app/Other.java",
            "package app; class Other extends Base<String> implements api.Writer<String> {}",
        ),
    ]);
    let found = w.at("java.implementations", "api/Writer.java", "void wr|ite(T");
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found[0]["container"], "app.Base");
    assert_eq!(found[0]["title"], "write(T item)");
}

#[test]
fn overloaded_method_references_require_a_unique_functional_signature() {
    let path = "p/Use.java";
    let source = r#"package p;
interface Unary { String apply(String s); }
interface Binary { String apply(Use u, String s); }
class Use {
    String pick(long id) { return ""; }
    String pick(String text) { return text; }
    static String show(int x) { return ""; }
    static String show(String label) { return label; }
    Unary bound = this::pick;
    Binary unbound = Use::pick;
    Unary other = Use::show;
    Object unresolved = Use::pick;
}"#;
    let w = World::project(&[(path, source)]);
    for (mark, signature) in [
        ("bound = this::pi|ck", "pick(String text)"),
        ("unbound = Use::pi|ck", "pick(String text)"),
        ("other = Use::sh|ow", "show(String label)"),
    ] {
        let found = w.at("java.definition", path, mark);
        assert_eq!(found[0]["title"], signature, "{found}");
    }
    assert_eq!(
        w.at("java.definition", path, "unresolved = Use::pi|ck"),
        json!([])
    );
    let usages = w.at("java.references", path, "pi|ck(String text)");
    assert_eq!(usages["matches"].as_array().unwrap().len(), 3, "{usages}");
}

#[test]
fn static_imports_keep_the_same_binding_through_chains_completion_and_usages() {
    let path = "client/Use.java";
    let source = r#"package client;
import static api.Left.*;
import static api.Right.pick;
import static api.Right.ITEM;
class Use {
    void run() {
        pick().common();
        ITEM.common();
        pick(1).common();
        clash().common();
    }
}"#;
    let w = World::project(&[
        (path, source),
        (
            "api/Left.java",
            r#"package api;
            public class Left {
                public static Left pick() { return null; }
                public static Left pick(int n) { return null; }
                public static Left ITEM;
                public static Left clash() { return null; }
                public void common() {}
                public void onlyLeft() {}
            }"#,
        ),
        (
            "api/Right.java",
            r#"package api;
            public class Right {
                public static Right pick() { return null; }
                public static Right pick(long n) { return null; }
                public static Right ITEM;
                public void common() {}
                public void onlyRight() {}
            }"#,
        ),
    ]);
    for head in ["pick()", "ITEM", "pick(1)"] {
        let location = w.at("java.definition", path, &format!("{head}.co|mmon()"));
        assert_eq!(location[0]["container"], "api.Right", "{head}: {location}");
        let text = source.replace(&format!("{head}.common()"), &format!("{head}.on|"));
        let items = complete(&w, &text);
        assert_eq!(labels(&items), ["onlyRight"], "{head}: {items:?}");
    }
    let refs = w.at("java.references", "api/Right.java", "co|mmon()");
    assert_eq!(refs["matches"].as_array().unwrap().len(), 4, "{refs}");
    let items = complete(&w, &source.replace("pick().common()", "pic|"));
    let picks: Vec<_> = items.iter().filter(|i| i["label"] == "pick").collect();
    assert_eq!(picks.len(), 2, "{items:?}");
    assert!(picks.iter().all(|i| i["detail"] == "Right"), "{picks:?}");
    assert_eq!(
        w.at("java.definition", path, "clash().co|mmon()")[0]["container"],
        "api.Left"
    );
}

#[test]
fn class_index_handles_source_paths_binary_names_and_case() {
    let w = World::project(&[
        ("api/Tools.java", TOOLS),
        ("api/Toolset.java", "package api; public class Toolset {}"),
    ]);
    for (query, name) in [
        ("Tools.java", "Tools"),
        ("TOOLS", "Tools"),
        ("api.Tools", "Tools"),
        ("import api.Tools;", "Tools"),
        ("import api.Tools.Label;", "Label"),
        ("/repo/module/src/test/java/api/Tools.java", "Tools"),
        (r"module\src\main\java\api\Tools.java", "Tools"),
        ("api/Tools$Label.class", "Label"),
        ("Tools.Label", "Label"),
    ] {
        let hits = w
            .call(
                "search.everywhere",
                json!({"scope":"types", "query": query, "includeLibraries":false}),
            )
            .unwrap();
        assert_eq!(hits[0]["name"], name, "{query}: {hits}");
        assert_eq!(hits[0]["path"], w.path("api/Tools.java"));
    }
}

#[test]
fn class_links_use_the_live_import_and_do_not_guess_between_same_names() {
    let w = World::project(&[
        ("api/Tools.java", TOOLS),
        ("other/Tools.java", "package other; public class Tools {}"),
    ]);
    for text in [
        "package client; import api.To|ols; class Use {}",
        "package client; import api.Tools; class Use { /* 🛶 */ To|ols t; }",
        "package client; class Use { api.To|ols.Label l; }",
        "package client; import api.Tools; class Use { Tools.La|bel l; }",
    ] {
        let hits = ask(&w, "java.definition", "client/Use.java", text);
        assert_eq!(hits[0]["path"], w.path("api/Tools.java"), "{text}: {hits}");
    }
    let unknown = ask(
        &w,
        "java.definition",
        "client/Use.java",
        "package client; class Use { To|ols t; }",
    );
    assert!(unknown.as_array().unwrap().is_empty(), "{unknown}");
}
