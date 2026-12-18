//! Writes and changes code in a small project. The compiler has the last word
//! on whether the results are right.

mod common;

use common::*;
use sampan_host::ErrorCode;
use serde_json::{Value, json};

/// Cuts the marks `«` and `»` out of a text: a selection, or a cursor if only
/// the first one is there.
fn selection(marked: &str) -> (String, usize, usize) {
    let units = |text: &str| text.encode_utf16().count();
    let (before, rest) = marked.split_once('«').expect("a mark");
    let (inside, after) = rest.split_once('»').unwrap_or(("", rest));
    let from = units(before);
    (format!("{before}{inside}{after}"), from, from + units(inside))
}

/// The text after a change. What it selects is in brackets.
fn changed(text: &str, change: &Value) -> String {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    let number = |v: &Value| v.as_u64().unwrap() as usize;
    for e in change["edits"].as_array().unwrap().iter().rev() {
        let new: Vec<u16> = e["text"].as_str().unwrap().encode_utf16().collect();
        units.splice(number(&e["from"])..number(&e["to"]), new);
    }
    let marks = change["select"].as_array().unwrap();
    for m in marks.iter().rev() {
        units.insert(number(&m[1]), u16::try_from('⟧' as u32).unwrap());
        units.insert(number(&m[0]), u16::try_from('⟦' as u32).unwrap());
    }
    String::from_utf16(&units).unwrap()
}

impl World {
    fn ask(&self, method: &str, path: &str, marked: &str, more: Value) -> sampan_host::Result<Value> {
        let (text, from, to) = selection(marked);
        let mut params = json!({ "path": self.path(path), "text": text, "from": from, "to": to });
        for (key, value) in more.as_object().unwrap() {
            params[key] = value.clone();
        }
        self.call(method, params)
    }

    /// Applies a change to a file of its own, so that it gets compiled later.
    /// Gives the part of the new text that is interesting: all lines that were
    /// not there before.
    fn keep(&self, path: &str, marked: &str, change: &Value) -> String {
        let (text, ..) = selection(marked);
        let shown = changed(&text, change);
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, shown.replace(['⟦', '⟧'], "")).unwrap();
        shown
    }

    fn action(&self, path: &str, marked: &str, kind: &str) -> Option<Value> {
        let all = self.ask("java.actions", path, marked, json!({})).unwrap();
        let mut all = all.as_array().unwrap().iter();
        all.find(|a| a["kind"] == kind).map(|a| a["change"].clone())
    }

    /// Does the first action of a kind and returns the new text.
    fn act(&self, path: &str, marked: &str, kind: &str) -> String {
        let change = self.action(path, marked, kind);
        let change = change.unwrap_or_else(|| {
            let all = self.ask("java.actions", path, marked, json!({})).unwrap();
            let kinds: Vec<_> = all
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["kind"].clone())
                .collect();
            panic!("{kind} is offered in {marked}, but there is {kinds:?}")
        });
        self.keep(path, marked, &change)
    }

    fn extract(&self, path: &str, marked: &str, what: &str, all: Option<bool>) -> String {
        let found = self.ask("java.extract", path, marked, json!({ "what": what, "all": all }));
        let found = found.unwrap_or_else(|e| panic!("{what} in {marked}: {e}"));
        assert!(found["change"].is_object(), "{marked}: {found}");
        self.keep(path, marked, &found["change"])
    }

    fn refuses(&self, method: &str, marked: &str, more: Value) -> ErrorCode {
        self.ask(method, "app/src/main/java/shop/app/No.java", marked, more)
            .expect_err("it cannot be done")
            .code
    }

    fn compiles(&self) {
        if self.has_jdk() {
            let report = self.build();
            assert_eq!(report["ok"], true, "{:#}", report["problems"]);
        }
    }
}

fn java(name: &str) -> String {
    format!("app/src/main/java/shop/app/{name}.java")
}

/// The body of a method in a class of its own.
fn method(class: &str, body: &str) -> String {
    format!(
        "package shop.app;\n\nimport java.util.*;\n\npublic class {class} {{\n    private int size;\n\n    int run(List<String> names, int limit) throws Exception {{\n{body}\n    }}\n}}\n"
    )
}

#[test]
fn imports_are_put_in_order() {
    let w = World::open();
    let code = "package shop.app;\n\nimport java.util.*;\nimport java.io.File;\nimport static java.util.stream.Collectors.toList;\nimport shop.core.Price;\nimport java.util.Map;\nimport static java.lang.Math.*;\nimport shop.core.Greeter;\n\n/** See {@link Greeter}. */\npublic class Order1 {\n    List<Integer> n(List<Price> all) { return all.stream().map(Price::cents).map(c -> max(c, 1)).collect(toList()); }\n}\n«";
    let change = w.ask("java.imports", &java("Order1"), code, json!({})).unwrap();
    let text = w.keep(&java("Order1"), code, &change);
    let (head, _) = text.split_once("\n\n/**").unwrap();
    assert_eq!(
        head,
        "package shop.app;\n\nimport shop.core.Greeter;\nimport shop.core.Price;\n\nimport java.util.*;\n\nimport static java.lang.Math.*;\nimport static java.util.stream.Collectors.toList;"
    );
    let again = w
        .ask("java.imports", &java("Order1"), &format!("{text}«"), json!({}))
        .unwrap();
    assert_eq!(again["edits"], json!([]), "nothing is left to do");
    w.compiles();
}

#[test]
fn code_is_formatted_the_way_the_project_wants_it() {
    let w = World::with(&[(
        ".editorconfig",
        "root = true\n[*.java]\nindent_style = space\nindent_size = 2\n",
    )]);
    let code = "package shop.app;\nclass F {\n    int a( int b ){\n        return b+1;\n    }\n\n    int c( int d ){\n        return d;\n    }\n}\n";
    let all = w
        .ask("java.format", &java("F"), &format!("{code}«"), json!({}))
        .unwrap();
    assert_eq!(
        w.keep(&java("F"), &format!("{code}«"), &all),
        "package shop.app;\n\nclass F {\n  int a(int b) {\n    return b + 1;\n  }\n\n  int c(int d) {\n    return d;\n  }\n}\n"
    );
    let part = code
        .replace("    int c(", "«    int c(")
        .replace("return d;", "return d;»");
    let some = w.ask("java.format", &java("F"), &part, json!({})).unwrap();
    let text = changed(code, &some);
    assert!(
        text.contains("int a( int b ){") && text.contains("  int c(int d) {\n    return d;"),
        "{text}"
    );
    let broken = w.ask("java.format", &java("F"), "class F { int a( «}", json!({}));
    assert_eq!(broken.unwrap_err().code, ErrorCode::Syntax);
    w.compiles();
}

#[test]
fn classes_and_static_methods_are_imported() {
    let w = World::open();
    let code = "package shop.app;\n\nimport shop.core.Price;\n\nclass Imp {\n    «List<Price> prices;\n}\n";
    let text = w.act(&java("Imp"), code, "import");
    assert!(
        text.contains("import shop.core.Price;\n\nimport java.util.List;")
            || text.contains("import java.util.List;\nimport shop.core.Price;"),
        "{text}"
    );

    let code = "package shop.app;\n\nimport java.util.stream.Stream;\n\nclass Imp2 {\n    Object o = Stream.of(1).collect(«toList());\n}\n";
    let text = w.act(&java("Imp2"), code, "importStatic");
    assert!(
        text.contains(
            "import java.util.stream.Stream;\n\nimport static java.util.stream.Collectors.toList;\n"
        ),
        "{text}"
    );

    let code = "package shop.app;\n\nclass Imp3 {\n    Object o = «Collections.emptyList();\n}\n";
    let text = w.act(&java("Imp3"), code, "import");
    assert!(
        text.starts_with("package shop.app;\n\nimport java.util.Collections;\n\nclass"),
        "{text}"
    );

    let known = "package shop.app;\n\nclass Imp4 {\n    «String s;\n}\n";
    assert!(w.action(&java("Imp4"), known, "import").is_none());
    w.compiles();
}

#[test]
fn what_is_missing_gets_created() {
    let w = World::open();
    let p = java("Make1");
    let text = w.act(
        &p,
        &method(
            "Make1",
            "        String first = «pick(names, limit + 1);\n        return first.length();",
        ),
        "createMethod",
    );
    assert!(
        text.contains(
            "    private String pick(List<String> names, int i) {\n        return ⟦null⟧;\n    }\n}"
        ),
        "{text}"
    );

    let text = w.act(
        &java("Make2"),
        &method("Make2", "        «total = names.size();\n        return total;"),
        "createVariable",
    );
    assert!(text.contains("        int total = names.size();"), "{text}");
    let text = w.act(
        &java("Make3"),
        &method("Make3", "        return «total + limit;"),
        "createVariable",
    );
    assert!(
        text.contains("        int total = ⟦0⟧;\n        return total + limit;"),
        "{text}"
    );
    let text = w.act(
        &java("Make4"),
        &method("Make4", "        «total = names.size();\n        return total;"),
        "createField",
    );
    assert!(
        text.contains("    private int size;\n    private int total⟦⟧;\n\n"),
        "{text}"
    );
    let text = w.act(
        &java("Make5"),
        &method("Make5", "        return «total + limit;"),
        "createParameter",
    );
    assert!(
        text.contains("int run(List<String> names, int limit, int total) throws"),
        "{text}"
    );
    let text = w.act(
        &java("Make6"),
        &method("Make6", "        return «MAX_SIZE + limit;"),
        "createConstant",
    );
    assert!(
        text.contains("{\n    private static final int MAX_SIZE = ⟦0⟧;\n    private int size;"),
        "{text}"
    );
    let text = w.act(
        &java("Make7"),
        &method("Make7", "        if («isBig(limit)) return 1;\n        return 0;"),
        "createMethod",
    );
    assert!(
        text.contains("private boolean isBig(int limit) {\n        return ⟦false⟧;"),
        "{text}"
    );

    // In another class, and a class that does not exist yet.
    let code = "package shop.app;\n\nimport shop.core.Price;\n\nclass Make8 {\n    long n(Price p) { return p.«inDollars(2L, \"x\"); }\n}\n";
    let change = w.action(&java("Make8"), code, "createMethod").unwrap();
    assert_eq!(change["path"], w.path("core/src/main/java/shop/core/Price.java"));
    let text = w.keep(
        "core/src/main/java/shop/core/Price.java",
        &format!("{PRICE}«"),
        &change,
    );
    assert!(
        text.contains("    public long inDollars(long l, String x) {\n        return ⟦0⟧;\n    }\n}"),
        "{text}"
    );
    w.keep(&java("Make8"), code, &json!({ "edits": [], "select": [] }));

    let code = "package shop.app;\n\nimport java.util.*;\n\nclass Make9 {\n    Object o(List<String> names) { return new «Basket(names, 3); }\n}\n";
    let change = w.action(&java("Make9"), code, "createClass").unwrap();
    assert_eq!(
        (change["creates"].as_bool(), change["path"].as_str()),
        (Some(true), Some(w.path(&java("Basket")).as_str()))
    );
    let text = w.keep(&java("Basket"), "«", &change);
    assert_eq!(
        text,
        "package shop.app;\n\nimport java.util.List;\n\npublic class Basket {\n⟦⟧    public Basket(List<String> names, int i) {\n    }\n}\n"
    );
    w.keep(&java("Make9"), code, &json!({ "edits": [], "select": [] }));
    w.compiles();
}

#[test]
fn nothing_is_offered_if_a_name_may_come_from_somewhere_else() {
    let w = World::open();
    let code =
        "package shop.app;\n\nclass Un extends org.unknown.Base {\n    int n() { return «total; }\n}\n";
    for kind in ["createField", "createVariable", "createParameter"] {
        assert!(w.action(&java("Un"), code, kind).is_none(), "{kind}");
    }
}

#[test]
fn nothing_is_guessed_in_code_that_cannot_be_read() {
    let w = World::open();
    let code = "package shop.app;\n\nclass Broken {\n    void run(java.util.List<String> orders) {\n        orders.canc\n        Coup«on coupon = new Coupon();\n    }\n}\n";
    let all = w.ask("java.actions", &java("Broken"), code, json!({})).unwrap();
    let kinds: Vec<_> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["kind"].as_str().unwrap().to_owned())
        .collect();
    for kind in ["createField", "createVariable", "createParameter"] {
        assert!(!kinds.iter().any(|k| k == kind), "{kinds:?}");
    }
}

#[test]
fn missing_methods_are_implemented() {
    let w = World::open();
    let code = "package shop.app;\n\nimport shop.core.Greeter;\n\npublic class «Impl1 implements Greeter, Comparable<Impl1> {\n}\n";
    let text = w.act(&java("Impl1"), code, "implement");
    assert!(
        text.ends_with("{\n    @Override\n    public String greet(String name) {\n        return ⟦null⟧;\n    }\n\n    @Override\n    public int compareTo(Impl1 o) {\n        return 0;\n    }\n}\n"),
        "{text}"
    );
    let code = "package shop.app;\n\nclass Impl2 {\n    java.util.Comparator<String> c = new java.util.Comparator<String>(«) {\n    };\n}\n";
    let text = w.act(&java("Impl2"), code, "implement");
    assert!(text.contains("        @Override\n        public int compare(String o1, String o2) {\n            return ⟦0⟧;\n        }\n    };"), "{text}");

    // Throws, generic methods, wildcards and imports.
    let code = "package shop.app;\n\nimport java.util.concurrent.Callable;\nimport java.util.AbstractList;\n\nenum «Impl3 implements Callable<int[]>, Runnable {\n    A, B\n}\n\nclass Own extends AbstractList<String> {\n    public int size() { return 0; }\n    public String get(int i) { return null; }\n}\n";
    let text = w.act(&java("Impl3"), code, "implement");
    assert!(text.contains("    A, B;\n\n    @Override\n    public int[] call() throws Exception {\n        return ⟦null⟧;\n    }\n\n    @Override\n    public void run() {\n\n    }\n}"), "{text}");
    let done = text.replace(['⟦', '⟧'], "").replace("class Own", "class «Own");
    assert!(
        w.action(&java("Impl3"), &done, "implement").is_none(),
        "nothing is missing"
    );
    w.compiles();
}

#[test]
fn a_saved_file_counts_at_once() {
    // The watcher reports changes only after things calm down. What is saved
    // from the editor counts before that: a method added to an interface can
    // be implemented in the next moment.
    let w = World::open();
    let text = SERVICE.replace(");\n", ");\n    int count();\n");
    let path = w.path("core/src/main/java/shop/core/Greeter.java");
    w.call(
        "fs.write",
        json!({ "path": path, "text": text, "encoding": "UTF-8", "expected": null }),
    )
    .unwrap();
    let main = java("Main");
    let code = std::fs::read_to_string(w.root.join(&main)).unwrap();
    let found = w
        .ask(
            "java.members",
            &main,
            &code.replace("class Main", "class «Main"),
            json!({}),
        )
        .unwrap();
    assert!(
        found["can"].as_array().unwrap().contains(&json!("implement")),
        "{found}"
    );
}

#[test]
fn members_are_generated() {
    let w = World::open();
    let code = "package shop.app;\n\nimport java.util.List;\n\npublic class Gen1<T> {\n    static int count;\n    private final long id;\n    private String name;\n    private boolean isOpen;\n    private int[] sizes;\n    private double price;\n    private List<? extends T> items;«\n\n    void last() {\n    }\n}\n";
    let path = java("Gen1");
    let found = w.ask("java.members", &path, code, json!({})).unwrap();
    assert_eq!(
        found["can"],
        json!([
            "constructor",
            "getters",
            "setters",
            "accessors",
            "equals",
            "toString",
            "override"
        ])
    );
    assert_eq!(
        found["fields"][1],
        json!({ "name": "id", "type": "long", "isStatic": false, "isFinal": true, "hasValue": false, "hasGetter": false, "hasSetter": false })
    );

    let mut code = code.to_owned();
    let mut make = |what: &str, chosen: &[&str]| {
        let change = w
            .ask(
                "java.generate",
                &path,
                &code,
                json!({ "what": what, "chosen": chosen }),
            )
            .unwrap();
        let text = w.keep(&path, &code, &change);
        // Go on where it was written.
        let plain = text.replace('⟦', "«").replace('⟧', "");
        code.clone_from(&plain);
        text
    };
    let text = make("constructor", &["id", "name"]);
    assert!(text.contains("items;\n\n    ⟦⟧public Gen1(long id, String name) {\n        this.id = id;\n        this.name = name;\n    }\n\n    void last"), "{text}");
    let text = make("accessors", &["id", "isOpen", "items", "count"]);
    assert!(
        text.contains("public long getId() {\n        return id;\n    }\n\n    public boolean isOpen() {"),
        "{text}"
    );
    assert!(
        text.contains("public void setOpen(boolean isOpen) {\n        this.isOpen = isOpen;"),
        "{text}"
    );
    assert!(
        text.contains("public List<? extends T> getItems()") && !text.contains("setId"),
        "{text}"
    );
    assert!(
        text.contains("public static void setCount(int count) {\n        Gen1.count = count;"),
        "{text}"
    );
    let text = make("equals", &["id", "name", "sizes", "price"]);
    assert!(text.contains("Gen1<?> that = (Gen1<?>) o;"), "{text}");
    assert!(
        text.contains("id == that.id") && text.contains("Objects.equals(name, that.name)"),
        "{text}"
    );
    assert!(
        text.contains("import java.util.Arrays;\nimport java.util.List;\nimport java.util.Objects;\n"),
        "{text}"
    );
    let text = make("toString", &["id", "name", "sizes"]);
    assert!(text.contains("return \"Gen1{\" +\n                \"id=\" + id +\n                \", name='\" + name + '\\'' +\n                \", sizes=\" + Arrays.toString(sizes) +\n                '}';"), "{text}");

    // A superclass without a simple constructor, and overriding.
    let code = "package shop.app;\n\nclass Gen2 extends shop.core.Price {\n    String note;«\n}\n";
    let path = java("Gen2");
    let change = w
        .ask(
            "java.generate",
            &path,
            code,
            json!({ "what": "constructor", "chosen": ["note"] }),
        )
        .unwrap();
    let text = w.keep(&path, code, &change);
    assert!(
        text.contains(
            "public Gen2(int cents, String note) {\n        super(cents);\n        this.note = note;\n    }"
        ),
        "{text}"
    );
    let found = w.ask("java.members", &path, code, json!({})).unwrap();
    let cents = found["methods"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["signature"] == "cents()")
        .unwrap();
    assert_eq!(
        (&cents["owner"], &cents["isAbstract"], &cents["type"]),
        (&json!("Price"), &json!(false), &json!("int"))
    );
    let again = text
        .replace(['⟦', '⟧'], "")
        .replace("note;\n    }", "note;\n    }«");
    let change = w
        .ask(
            "java.generate",
            &path,
            &again,
            json!({ "what": "override", "chosen": [cents["id"]] }),
        )
        .unwrap();
    let text = w.keep(&path, &again, &change);
    assert!(
        text.contains("    @Override\n    public int cents() {\n        return ⟦super.cents()⟧;\n    }\n}"),
        "{text}"
    );
    w.compiles();
}

#[test]
fn exceptions_are_declared_or_caught() {
    let w = World::open();
    let class = |name: &str, code: &str| {
        format!("package shop.app;\n\nimport java.io.*;\n\nclass {name} {{\n{code}\n}}\n")
    };
    let text = w.act(
        &java("Ex1"),
        &class(
            "Ex1",
            "    void a() {\n        new FileReader(\"x\").«read();\n    }",
        ),
        "addThrows",
    );
    assert!(text.contains("void a() throws IOException {"), "{text}");
    let text = w.act(
        &java("Ex2"),
        &class(
            "Ex2",
            "    int a() {\n        Reader r = new File«Reader(\"x\");\n        return r.hashCode();\n    }",
        ),
        "surroundCatch",
    );
    assert!(
        text.contains("        Reader r;\n        try {\n            r = new FileReader(\"x\");\n        } catch (FileNotFoundException e) {\n            ⟦throw new RuntimeException(e);⟧\n        }\n        return"),
        "{text}"
    );
    let text = w.act(&java("Ex3"), &class("Ex3", "    void a(Reader r) {\n        try {\n            r.«read();\n            Class.forName(\"x\");\n        } catch (ClassNotFoundException e) {\n            e.printStackTrace();\n        }\n    }"), "addCatch");
    assert!(
        text.contains("            e.printStackTrace();\n        } catch (IOException ex) {\n"),
        "{text}"
    );

    // `run` cannot throw it, and neither can a lambda.
    let code = class(
        "Ex4",
        "    Runnable r = new Runnable() {\n        public void run() {\n            Thread.«sleep(1);\n        }\n    };",
    );
    assert!(w.action(&java("Ex4"), &code, "addThrows").is_none());
    let text = w.act(&java("Ex4"), &code, "surroundCatch");
    assert!(text.contains("            try {\n                Thread.sleep(1);\n            } catch (InterruptedException e) {"), "{text}");
    let fine = class(
        "Ex5",
        "    void a(Reader r) throws Exception {\n        r.«read();\n    }",
    );
    assert!(w.action(&java("Ex5"), &fine, "addThrows").is_none());
    w.compiles();
}

#[test]
fn constructor_parameters_become_fields() {
    let w = World::open();
    let code = "package shop.app;\n\nimport java.util.List;\n\nclass Con {\n    Con(«List<String> names, int size) {}\n}\n";
    let text = w.act(&java("Con"), code, "fieldsFromParameters");
    assert!(
        text.contains("class Con {\n    private final List<String> names;\n    private final int size;\n\n    Con(List<String> names, int size) {\n        this.names = names;\n        this.size = size;\n    }\n}"),
        "{text}"
    );
    w.compiles();
}

#[test]
fn a_documentation_comment_names_everything() {
    let w = World::open();
    let code = "package shop.app;\n\nclass Doc {\n    int «run(String name, int n) throws Exception { return 1; }\n}\n";
    let text = w.act(&java("Doc"), code, "javadoc");
    assert!(
        text.contains("{\n    /**\n     * ⟦⟧\n     *\n     * @param name\n     * @param n\n     * @return\n     * @throws Exception\n     */\n    int run("),
        "{text}"
    );
    w.compiles();
}

#[test]
fn expressions_become_variables() {
    let w = World::open();
    let m = |class: &str, body: &str| method(class, body);
    let text = w.extract(
        &java("Var1"),
        &m("Var1", "        return «names.get(0).length()» + limit;"),
        "variable",
        None,
    );
    assert!(
        text.contains("        int ⟦length⟧ = names.get(0).length();\n        return ⟦length⟧ + limit;"),
        "{text}"
    );

    let twice = m(
        "Var2",
        "        if (names.size() > 3) System.out.println(«names.size()»);\n        return names.size();",
    );
    let asked = w
        .ask(
            "java.extract",
            &java("Var2"),
            &twice,
            json!({ "what": "variable", "all": null }),
        )
        .unwrap();
    assert_eq!(asked["change"], Value::Null);
    let places: Vec<_> = asked["occurrences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["text"].as_str().unwrap())
        .collect();
    assert_eq!(places, ["names.size()"; 3]);
    let text = w.extract(&java("Var2"), &twice, "variable", Some(true));
    assert!(text.contains("        int ⟦size⟧ = names.size();\n        if (⟦size⟧ > 3) System.out.println(⟦size⟧);\n        return ⟦size⟧;"), "{text}");
    let text = w.extract(
        &java("Var3"),
        &twice.replace("Var2", "Var3"),
        "variable",
        Some(false),
    );
    assert!(text.contains("        if (names.size() > 3) {\n            int ⟦size⟧ = names.size();\n            System.out.println(⟦size⟧);\n        }\n"), "{text}");

    let text = w.extract(
        &java("Var4"),
        &m(
            "Var4",
            "        names.removeIf(n -> «n.trim()».isEmpty());\n        return 1;",
        ),
        "variable",
        None,
    );
    assert!(text.contains("names.removeIf(n -> {\n            String ⟦trim⟧ = n.trim();\n            return ⟦trim⟧.isEmpty();\n        });"), "{text}");
    let text = w.extract(
        &java("Var5"),
        &m("Var5", "        «names.get(0);»\n        return 1;"),
        "variable",
        None,
    );
    assert!(text.contains("        String ⟦"), "{text}");
    let text = w.extract(&java("Var6"), &m("Var6", "        return Optional.of(«(a, b) -> a.length() - b.length()»).map((Comparator<String> c) -> 1).get();").replace("Optional.of(", "pick(").replace(".map((Comparator<String> c) -> 1).get()", "").replace("    private int size;", "    private int size;\n    int pick(Comparator<String> c) { return 1; }"), "variable", None);
    assert!(text.contains("Comparator<String> ⟦"), "{text}");

    // A variable that changes is not the same everywhere.
    let moving = m(
        "Var7",
        "        int i = 0;\n        int a = «i + limit»;\n        i++;\n        return a + (i + limit);",
    );
    let text = w.extract(&java("Var7"), &moving, "variable", None);
    assert_eq!(text.matches('⟦').count(), 2, "{text}");

    // With a cursor it is asked which one is meant.
    let cursor = m("Var8", "        return names.get(0).le«ngth() + limit;");
    let asked = w
        .ask(
            "java.extract",
            &java("Var8"),
            &cursor,
            json!({ "what": "variable", "all": null }),
        )
        .unwrap();
    let shown: Vec<_> = asked["expressions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["names.get(0).length()", "names.get(0).length() + limit"]);

    // A small array takes an int only from a constant.
    let text = w.extract(
        &java("Var9"),
        &m(
            "Var9",
            "        byte[] all = new byte[]{«1», 2};\n        char c = 1;\n        return all.length + c;",
        ),
        "variable",
        Some(true),
    );
    assert!(
        text.contains(
            "        final int ⟦i⟧ = 1;\n        byte[] all = new byte[]{⟦i⟧, 2};\n        char c = ⟦i⟧;"
        ),
        "{text}"
    );

    let refuses = |body: &str| {
        w.refuses(
            "java.extract",
            &m("No", body),
            json!({ "what": "variable", "all": null }),
        )
    };
    assert_eq!(
        refuses("        while («names.size()» > 0) names.remove(0);\n        return 1;"),
        ErrorCode::NoPlace
    );
    assert_eq!(refuses("        «return» 1;"), ErrorCode::NoExpression);
    assert_eq!(refuses("        return «unknown()»;"), ErrorCode::UnclearType);
    // The diamond gets its types from the call around it.
    assert_eq!(
        refuses(
            "        List<String> l = Objects.requireNonNull(«new ArrayList<>()»);\n        return l.size();"
        ),
        ErrorCode::UnclearType
    );
    w.compiles();
}

#[test]
fn expressions_become_constants_and_fields() {
    let w = World::open();
    let code = method(
        "Con1",
        "        System.out.println(«\"max size\"»);\n        return \"max size\".length();",
    );
    let text = w.extract(&java("Con1"), &code, "constant", Some(true));
    assert!(
        text.contains("    private static final String ⟦MAX_SIZE⟧ = \"max size\";\n    private int size;"),
        "{text}"
    );
    assert_eq!(text.matches("⟦MAX_SIZE⟧").count(), 3, "{text}");
    let refuses = |body: &str, what: &str| {
        w.refuses(
            "java.extract",
            &method("No", body),
            json!({ "what": what, "all": null }),
        )
    };
    assert_eq!(
        refuses("        return «limit + 1»;", "constant"),
        ErrorCode::NotConstant
    );

    // The same words are another value where another type is expected.
    let code = method(
        "Con2",
        "        return 1;\n    }\n\n    Optional<String> a() {\n        return «Optional.empty()»;\n    }\n\n    Optional<Integer> b() {\n        return Optional.empty();",
    );
    let asked = w
        .ask(
            "java.extract",
            &java("Con2"),
            &code,
            json!({ "what": "constant", "all": null }),
        )
        .unwrap();
    assert!(asked["change"].is_object(), "{asked}");
    let text = w.keep(&java("Con2"), &code, &asked["change"]);
    assert!(
        text.contains("    private static final Optional<String> ⟦EMPTY⟧ = Optional.empty();"),
        "{text}"
    );
    assert!(
        text.contains("    Optional<Integer> b() {\n        return Optional.empty();"),
        "{text}"
    );
    // `collect` gives what is expected of it.
    let text = w.extract(
        &java("Var10"),
        &method("Var10", "        List<String> kept = «names.stream().filter(n -> !n.isEmpty()).collect(java.util.stream.Collectors.toList())»;\n        return kept.size();"),
        "variable",
        None,
    );
    assert!(text.contains("        List<String> ⟦"), "{text}");
    let text = w.extract(
        &java("Fie1"),
        &method("Fie1", "        return new «ArrayList<String>()».size();").replace("new «", "«new "),
        "field",
        None,
    );
    assert!(text.contains("    private int size;\n    private final ArrayList<String> ⟦strings⟧ = new ArrayList<String>();\n"), "{text}");
    let text = w.extract(
        &java("Fie2"),
        &method("Fie2", "        return «names.get(limit)».length();"),
        "field",
        None,
    );
    assert!(
        text.contains("    private String ⟦s⟧;\n")
            && text.contains("        ⟦s⟧ = names.get(limit);\n        return ⟦s⟧.length();"),
        "{text}"
    );
    w.compiles();
}

#[test]
fn statements_become_methods() {
    let w = World::open();
    let one = |class: &str, body: &str| w.extract(&java(class), &method(class, body), "method", None);
    let text = one(
        "Met1",
        "        int sum = 0;\n«        for (String n : names) {\n            sum += n.length();\n        }\n»        return sum + limit;",
    );
    assert!(
        text.contains(
            "        int sum = 0;\n        sum = ⟦getSum⟧(names, sum);\n        return sum + limit;"
        ),
        "{text}"
    );
    assert!(text.contains("    private int ⟦getSum⟧(List<String> names, int sum) {\n        for (String n : names) {\n            sum += n.length();\n        }\n        return sum;\n    }\n}"), "{text}");
    let text = one(
        "Met2",
        "«        String first = names.get(0);\n        String both = first + first;»\n        return both.length();",
    );
    assert!(
        text.contains("        String both = ⟦getBoth⟧(names);\n"),
        "{text}"
    );
    assert!(
        text.contains("        String first = names.get(0);\n        return first + first;\n"),
        "{text}"
    );
    // What a lambda gives back may need an import.
    let text = one(
        "Met10",
        "        java.util.concurrent.Callable<java.math.BigDecimal> c = () -> {\n«            throw new IllegalStateException(\"no\");»\n        };\n        return limit;",
    );
    assert!(text.contains("import java.math.BigDecimal;"), "{text}");
    assert!(
        text.contains("            return ⟦extracted⟧();\n        };"),
        "{text}"
    );
    assert!(text.contains("    private BigDecimal ⟦extracted⟧() {"), "{text}");
    let text = one(
        "Met3",
        "        if (limit > 3) {\n«            Thread.sleep(limit);\n            size++;»\n        }\n        return size;",
    );
    assert!(
        text.contains("            ⟦extracted⟧(limit);\n        }"),
        "{text}"
    );
    assert!(text.contains("private void ⟦extracted⟧(int limit) throws InterruptedException {\n        Thread.sleep(limit);\n        size++;\n    }"), "{text}");
    let text = one(
        "Met4",
        "«        if (limit > 3) {\n            return 1;\n        } else {\n            return names.size();\n        }»",
    );
    assert!(
        text.contains("        return ⟦extracted⟧(names, limit);"),
        "{text}"
    );
    let text = one("Met5", "        return 1 + «names.get(limit).length()»;");
    assert!(text.contains("return 1 + ⟦getLength⟧(names, limit);") && text.contains("private int ⟦getLength⟧(List<String> names, int limit) {\n        return names.get(limit).length();"), "{text}");
    let text = one(
        "Met6",
        "        int x;\n«        x = limit * 2;»\n        return x;",
    );
    assert!(
        text.contains("        x = ⟦getX⟧(limit);")
            && text.contains("        int x;\n        x = limit * 2;\n        return x;\n"),
        "{text}"
    );

    // Type parameters and static methods.
    let code = "package shop.app;\n\nimport java.util.*;\n\nclass Met7 {\n    static <T extends Comparable<T>, U> T top(List<T> all, U other) {\n«        T best = all.get(0);\n        for (T t : all) if (t.compareTo(best) > 0) best = t;»\n        return best;\n    }\n}\n";
    let text = w.extract(&java("Met7"), code, "method", None);
    assert!(
        text.contains("private static <T extends Comparable<T>> T ⟦getBest⟧(List<T> all) {"),
        "{text}"
    );

    let refuses = |body: &str| {
        w.refuses(
            "java.extract",
            &method("No", body),
            json!({ "what": "method", "all": null }),
        )
    };
    assert_eq!(
        refuses("«        int a = 1;\n        int b = 2;»\n        return a + b;"),
        ErrorCode::SeveralResults
    );
    assert_eq!(
        refuses("«        if (limit > 3) return 1;»\n        return 2;"),
        ErrorCode::JumpsOut
    );
    assert_eq!(
        refuses("        for (;;) {\n«            if (limit > 3) break;»\n        }\n        return 2;"),
        ErrorCode::JumpsOut
    );
    w.compiles();
}

#[test]
fn variables_are_put_back_into_the_code() {
    let w = World::open();
    let inline = |class: &str, body: &str| {
        let code = method(class, body);
        let change = w.ask("java.inline", &java(class), &code, json!({})).unwrap();
        w.keep(&java(class), &code, &change)
    };
    let text = inline(
        "In1",
        "        int «sum = limit + 1;\n        System.out.println(sum);\n        return sum * 2;",
    );
    assert!(
        text.contains("{\n        System.out.println(limit + 1);\n        return (limit + 1) * 2;"),
        "{text}"
    );
    let text = inline(
        "In2",
        "        String first = names.get(0);\n        return fir«st.length();",
    );
    assert!(text.contains("        return names.get(0).length();"), "{text}");
    let refuses = |body: &str| w.refuses("java.inline", &method("No", body), json!({}));
    assert_eq!(
        refuses("        int «sum = 1;\n        sum++;\n        return sum;"),
        ErrorCode::Reassigned
    );
    assert_eq!(
        refuses("        int i = 1;\n        int «a = i;\n        i++;\n        return a;"),
        ErrorCode::Reassigned
    );
    assert_eq!(refuses("        return «limit;"), ErrorCode::NoName);
    w.compiles();
}

#[test]
fn statements_are_put_into_others() {
    let w = World::open();
    let around = |class: &str, with: &str, body: &str| {
        let code = method(class, body);
        let change = w
            .ask("java.surround", &java(class), &code, json!({ "with": with }))
            .unwrap();
        w.keep(&java(class), &code, &change)
    };
    let text = around(
        "Sur1",
        "if",
        "        «size = limit;\n        size++;»\n        return size;",
    );
    assert!(
        text.contains(
            "        if (⟦true⟧) {\n            size = limit;\n            size++;\n        }\n        return"
        ),
        "{text}"
    );
    let text = around(
        "Sur2",
        "tryCatch",
        "        «String s = names.get(0);\n        Thread.sleep(1);»\n        return s.length();",
    );
    assert!(text.contains("        String s;\n        try {\n            s = names.get(0);\n            Thread.sleep(1);\n        } catch (InterruptedException e) {\n            ⟦throw"), "{text}");
    let text = around(
        "Sur3",
        "ifElse",
        "        int«[] s = {1}, t = {2};\n        return s.length + t.length;",
    );
    assert!(text.contains("        int[] s = null;\n        int[] t = null;\n        if (⟦true⟧) {\n            s = new int[]{1};\n            t = new int[]{2};\n        } else {"), "{text}");
    around("Sur4", "tryFinally", "        «size = 1;\n        return size;");
    around("Sur5", "synchronized", "        «size = 1;\n        return size;");
    // A lambda needs a variable that gets one value only.
    let later =
        "        «String s = names.get(0);»\n        names.removeIf(n -> n.equals(s));\n        return 1;";
    let refused = w.refuses("java.surround", &method("No", later), json!({ "with": "if" }));
    assert_eq!(refused, ErrorCode::Captured);
    let inside = "        «String s = names.get(0);\n        names.removeIf(n -> n.equals(s));»\n        return s.length();";
    let refused = w.refuses("java.surround", &method("No", inside), json!({ "with": "while" }));
    assert_eq!(refused, ErrorCode::Captured);
    let text = around("Sur6", "tryCatch", later);
    assert!(text.contains("        String s;\n        try {"), "{text}");
    w.compiles();
}
