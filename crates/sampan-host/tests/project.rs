//! Opens small Maven projects through the same interface the app uses.

mod common;

use common::*;
use sampan_host::{ErrorCode, Event, METHODS};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn loads_modules_and_finds_code_across_them() {
    let w = World::open();
    let status = w.call("project.status", json!({})).unwrap();
    assert_eq!(
        (status["modules"].as_u64(), status["javaRelease"].as_u64()),
        (Some(3), Some(8))
    );
    let modules = w.call("maven.modules", json!({})).unwrap();
    assert_eq!(modules[2]["dependencies"][0]["name"], "shop:core");

    let found = w.at("java.definition", MAIN_JAVA, "new Price(42).ce|nts()");
    assert_eq!(found[0]["path"], w.path(PRICE_JAVA));
    assert_eq!(found[0]["span"]["line"], 6);

    let hover = w.at("java.hover", MAIN_JAVA, "new Price(42).ce|nts()");
    assert_eq!(hover["signature"], "int cents()");
    assert_eq!(hover["doc"], "The amount in cents.");

    let usages = w.at("java.references", PRICE_JAVA, "public int ce|nts()");
    let lines: Vec<_> = usages["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["span"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [8, 6], "the call in Main and the declaration");

    let places = w.at(
        "java.implementations",
        "core/src/main/java/shop/core/Greeter.java",
        "String gr|eet(",
    );
    assert_eq!(places[0]["path"], w.path(MAIN_JAVA));
    assert!(
        places[1]["path"].as_str().unwrap().ends_with("GreeterMapper.xml"),
        "{places}"
    );
    let xml = "app/src/main/resources/mapper/GreeterMapper.xml";
    assert_eq!(
        w.at("java.definition", xml, "id=\"gr|eet\"")[0]["title"],
        "greet(String name)"
    );
    assert_eq!(
        w.at("java.definition", xml, "shop.core.Pr|ice\"")[0]["path"],
        w.path(PRICE_JAVA)
    );
}

#[test]
fn completes_members_and_adds_imports() {
    let w = World::open();
    let labels = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let complete = |text: &str| {
        let offset = text.find('|').unwrap();
        let cursor = json!({ "path": w.path("app/src/main/java/shop/app/Other.java"), "text": text.replace('|', ""), "offset": offset });
        w.call("java.complete", cursor).unwrap()
    };
    let members = complete(
        "package shop.app;\nimport shop.core.Price;\nclass Other { void f(Price p) {\n  p.|\n  int x = 1;\n} }",
    );
    assert_eq!(labels(&members)[0], "cents", "{members}");
    let names = labels(&members);
    assert!(
        names.contains(&"equals".to_owned()) && !names.contains(&"finalize".to_owned()),
        "{names:?}"
    );
    let own = complete("package shop.app;\nclass Other { void f() { this.| } }");
    assert!(
        labels(&own).contains(&"clone".to_owned()),
        "protected members of one's own are fine"
    );
    let statics =
        complete("package shop.app;\nimport shop.core.Price;\nclass Other { void f() { int x = Price.L| } }");
    assert_eq!(labels(&statics)[0], "LIMIT");

    let types = complete("package shop.app;\n\nclass Other { void f() { Object o = new Pri| } }");
    let price = types["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "Price")
        .expect("Price is offered");
    assert_eq!(
        price["import"],
        json!({ "line": 1, "text": "\nimport shop.core.Price;\n" })
    );
    assert_eq!(price["insert"], "Price(${})");

    let locals = complete(
        "package shop.app;\nclass Other { int twice(int number) { String numeral = \"\"; return num| } }",
    );
    assert_eq!(labels(&locals)[..2], ["number", "numeral"]);
    assert!(
        labels(&complete("class Other { String s = \"a.|\"; }")).is_empty(),
        "nothing inside strings"
    );
}

#[test]
fn builds_only_what_is_necessary() {
    let w = World::open();
    if !w.has_jdk() {
        return;
    }
    let first = w.build();
    assert_eq!(
        (first["ok"].as_bool(), first["compiled"].as_u64()),
        (Some(true), Some(4)),
        "{first}"
    );
    assert_eq!(w.build()["compiled"], 0);

    w.edit(MAIN_JAVA, "你好", "您好");
    assert_eq!(w.build()["compiled"], 1, "only the changed file");
    w.edit(PRICE_JAVA, "return cents;", "return cents + 0;");
    assert_eq!(w.build()["compiled"], 1, "nobody can tell from outside");
    w.edit(PRICE_JAVA, "public int cents()", "public long cents()");
    assert_eq!(
        w.build()["compiled"],
        2,
        "Main calls it and has to be compiled again"
    );
    w.edit(PRICE_JAVA, "LIMIT = 10", "LIMIT = 11");
    assert_eq!(
        w.build()["compiled"],
        4,
        "constants are copied, so everything is compiled"
    );

    // A build that fails leaves the work for the next one.
    w.edit(PRICE_JAVA, "public long cents()", "public long amount()");
    let broken = w.build();
    assert_eq!(broken["ok"], false);
    let problem = &broken["problems"][0];
    assert_eq!(problem["path"], w.path(MAIN_JAVA));
    assert_eq!(problem["span"]["line"], 8);
    let line = MAIN.lines().nth(8).unwrap();
    assert_eq!(
        problem["span"]["column"].as_u64().unwrap() as usize,
        line.find(".cents").unwrap(),
        "{problem}"
    );
    w.edit(PRICE_JAVA, "public long amount()", "public long cents()");
    assert_eq!(w.build()["ok"], true);

    std::fs::remove_file(w.root.join("app/src/main/java/shop/app/Other.java")).unwrap();
    assert_eq!(w.build()["ok"], true);
    assert!(
        !w.root.join("app/target").exists(),
        "Maven's folder is left alone"
    );
}

#[test]
fn a_module_notices_what_was_built_without_it() {
    let w = World::open();
    if !w.has_jdk() {
        return;
    }
    let build = |path: &str| w.call("build.run", json!({ "path": w.path(path) })).unwrap();
    assert_eq!(w.build()["ok"], true);

    // Saving a file builds its module only.
    w.edit(PRICE_JAVA, "public int cents()", "public int amount()");
    assert_eq!(build(PRICE_JAVA)["ok"], true);
    let app = build(MAIN_JAVA);
    assert_eq!(app["ok"], false, "{app}");

    // What is broken is looked at every time, so that its problems go away.
    w.edit(PRICE_JAVA, "LIMIT = 10", "LIMIT = 12");
    let core = build(PRICE_JAVA);
    assert_eq!(core["problems"][0]["path"], w.path(MAIN_JAVA), "{core}");
    w.edit(PRICE_JAVA, "public int amount()", "public int cents()");
    let core = build(PRICE_JAVA);
    assert_eq!((&core["ok"], &core["problems"]), (&json!(true), &json!([])));

    // Nobody can tell where a constant was copied to.
    w.edit(PRICE_JAVA, "LIMIT = 12", "LIMIT = 13");
    assert_eq!(build(PRICE_JAVA)["compiled"], 2, "core");
    assert_eq!(build(MAIN_JAVA)["compiled"], 2, "app");
    assert_eq!(build(MAIN_JAVA)["compiled"], 0);
}

#[test]
fn tests_are_compiled_apart() {
    const CORE_TEST: &str = "core/src/test/java/shop/core/Prices.java";
    const APP_TEST: &str = "app/src/test/java/shop/app/MainCheck.java";
    const OTHER_JAVA: &str = "app/src/main/java/shop/app/Other.java";
    let core_tests = "<dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1.2</version><type>test-jar</type><scope>test</scope></dependency>";
    let app = APP.replace("</dependencies>", &format!("{core_tests}</dependencies>"));
    let mut w = World::with(&[
        ("app/pom.xml", &app),
        (
            CORE_TEST,
            "package shop.core;\npublic class Prices { public static Price one() { return new Price(1); } }\n",
        ),
        (
            APP_TEST,
            "package shop.app;\nimport shop.core.Prices;\nclass MainCheck { int check() { return new Other().twice(Prices.one().cents()); } }\n",
        ),
        ("app/src/test/resources/check.properties", "stage=test\n"),
    ]);
    if !w.has_jdk() {
        return;
    }
    let build = |w: &World, path: &str| w.call("build.run", json!({ "path": w.path(path) })).unwrap();
    let main = build(&w, MAIN_JAVA);
    assert_eq!(main["compiled"], 4, "nobody has asked for tests yet");
    let all = w.build();
    assert_eq!((&all["ok"], &all["compiled"]), (&json!(true), &json!(2)), "{all}");
    assert_eq!(w.build()["compiled"], 0);

    // From now on, main code is compiled together with its tests.
    w.edit(OTHER_JAVA, "int twice", "long twice");
    let broken = build(&w, OTHER_JAVA);
    assert_eq!(broken["problems"][0]["path"], w.path(APP_TEST), "{broken}");
    w.edit(APP_TEST, "int check", "long check");
    let fixed = build(&w, APP_TEST);
    assert_eq!((&fixed["ok"], &fixed["problems"]), (&json!(true), &json!([])));

    // Broken tests do not keep the program from running.
    w.edit(CORE_TEST, "new Price(1)", "new Price()");
    let broken = w.build();
    assert_eq!(broken["problems"].as_array().unwrap().len(), 1, "{broken}");
    let run = w
        .call("run.java", json!({ "mainClass": "shop.app.Main" }))
        .unwrap();
    let id = run["id"].as_u64().unwrap() as u32;
    let is_over = |e: &Event| matches!(e, Event::RunChanged { run: r } if r.id == id && format!("{:?}", r.state) == "Exited");
    let Event::RunChanged { run } = w.wait(is_over) else {
        unreachable!()
    };
    assert_eq!(run.exit_code, Some(0));
}

#[test]
fn runs_and_stops_programs() {
    let mut w = World::open();
    if !w.has_jdk() {
        return;
    }
    let targets = w.call("run.targets", json!({})).unwrap();
    assert_eq!(
        (&targets[0]["mainClass"], &targets[0]["module"]),
        (&json!("shop.app.Main"), &json!("app"))
    );

    let run = w
        .call("run.java", json!({ "mainClass": "shop.app.Main" }))
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let ended = |e: &Event| matches!(e, Event::RunChanged { run: r } if r.id == run && r.exit_code.is_some());
    let Event::RunChanged { run: info } = w.wait(ended) else {
        unreachable!()
    };
    assert_eq!(info.exit_code, Some(0));
    assert_eq!(
        w.call("run.output", json!({ "run": run })).unwrap()["text"]
            .as_str()
            .unwrap()
            .trim(),
        "你好 Sampan 42 of 10"
    );
    let copied = std::fs::read_dir(w.tmp.path().join("cache/build"))
        .unwrap()
        .flatten()
        .map(|e| e.path());
    let app = copied
        .flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten())
        .find(|e| e.file_name().to_string_lossy().starts_with("app-"));
    let properties = std::fs::read_to_string(app.unwrap().path().join("classes/app.properties")).unwrap();
    assert_eq!(properties, "stage=dev\nversion=1.2\n");

    // Starting the class made a configuration for it, which is changed as
    // the window for configurations does it.
    let mut configs = w.call("run.configurations", json!({})).unwrap();
    let made = configs["list"][0].clone();
    assert_eq!(
        (&made["name"], &made["kind"], &made["temporary"]),
        (&json!("Main"), &json!("application"), &json!(true))
    );
    assert_eq!(configs["selected"], made["id"]);
    configs["list"][0]["args"] = json!("wait");
    configs["list"][0]["temporary"] = json!(false);
    let saved = w
        .call(
            "run.configure",
            json!({ "list": configs["list"], "selected": made["id"] }),
        )
        .unwrap();
    assert_eq!(saved["list"][0]["args"], "wait");
    let started = w.call("run.start", json!({ "id": made["id"] })).unwrap();
    assert_eq!(
        (&started["title"], &started["config"]),
        (&json!("Main"), &made["id"])
    );
    let run = started["id"].as_u64().unwrap() as u32;
    w.wait(|e| matches!(e, Event::RunOutput { run: r, .. } if *r == run));
    let start = Instant::now();
    w.call("run.stop", json!({ "run": run })).unwrap();
    w.wait(
        |e| matches!(e, Event::RunChanged { run: r } if r.id == run && format!("{:?}", r.state) == "Exited"),
    );
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn notices_changes_made_by_other_programs() {
    let mut w = World::open();
    let path = w.root.join("core/src/main/java/shop/core/Agent.java");
    std::fs::write(&path, "package shop.core; public class Agent {}").unwrap();
    let expected = path.to_string_lossy().into_owned();
    w.wait(|e| matches!(e, Event::FilesChanged { paths, .. } if paths.contains(&expected)));
    let hits = w
        .call("search.everywhere", json!({ "query": "Agent", "scope": "types" }))
        .unwrap();
    assert_eq!(hits[0]["container"], "shop.core");

    let pom = w.root.join("pom.xml");
    std::fs::write(&pom, PARENT.replace("1.8", "11")).unwrap();
    w.wait(|e| matches!(e, Event::ProjectStatus { status } if status.java_release == Some(11)));
}

#[test]
fn bad_requests_are_refused() {
    let w = World::open();
    let code = |method: &str, params: Value| w.call(method, params).unwrap_err().code;
    assert_eq!(
        code("fs.read", json!({ "path": "/etc/hosts" })),
        ErrorCode::Forbidden
    );
    assert_eq!(
        code(
            "fs.write",
            json!({ "path": "/tmp/x", "text": "", "encoding": "UTF-8", "expected": null })
        ),
        ErrorCode::Forbidden
    );
    assert_eq!(code("fs.delete", json!({ "path": w.root })), ErrorCode::Invalid);
    assert_eq!(
        code("terminal.open", json!({ "path": "/", "columns": 80, "rows": 24 })),
        ErrorCode::Forbidden
    );
    assert_eq!(
        code("library.read", json!({ "archive": "/etc/hosts", "type": "x" })),
        ErrorCode::NotFound
    );
    assert_eq!(code("no.such.method", json!({})), ErrorCode::Invalid);
    // Every method in the list is known: the complaint is about something else.
    for method in METHODS
        .iter()
        .filter(|m| !matches!(**m, "maven.install" | "project.close"))
    {
        if let Err(e) = w.call(method, json!({})) {
            assert!(!e.message.contains("there is no method"), "{method}");
        }
    }
}

#[test]
fn terminals_echo_what_is_typed() {
    let mut w = World::open();
    let id = w
        .call(
            "terminal.open",
            json!({ "path": w.root, "columns": 80, "rows": 24 }),
        )
        .unwrap();
    w.call(
        "terminal.write",
        json!({ "terminal": id, "text": "echo sam''pan-$((40+2))\r" }),
    )
    .unwrap();
    let mut seen = String::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !seen.contains("sampan-42") && !cfg!(windows) {
        assert!(Instant::now() < deadline, "{seen}");
        if let Ok(Event::TerminalOutput { text, .. }) = w.events.recv_timeout(Duration::from_secs(1)) {
            seen.push_str(&text);
        }
    }
    w.call("terminal.close", json!({ "terminal": id })).unwrap();
    w.wait(|e| matches!(e, Event::TerminalClosed { .. }));
}

#[test]
fn the_user_interface_knows_the_same_methods() {
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src/host/api.ts");
    let text = std::fs::read_to_string(api).unwrap();
    let typed: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("  \"")?.split_once("\": ["))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(typed, METHODS);
}

#[test]
fn from_a_class_to_its_tests_and_back() {
    const JUNIT4: &str = "<dependencies><dependency><groupId>junit</groupId><artifactId>junit</artifactId><version>4.12</version><scope>test</scope></dependency></dependencies></project>";
    let core = CORE.replace("</project>", JUNIT4);
    let test = |name: &str, package: &str| format!("package {package};\npublic class {name} {{}}\n");
    let (price, rounding, total, total_test) = (
        test("PriceTest", "shop.core"),
        test("PriceRoundingTest", "shop.core"),
        test("TotalTest", "shop.core"),
        test("Total", "shop.core.sum"),
    );
    let w = World::with(&[
        ("core/pom.xml", &core),
        ("core/src/test/java/shop/core/PriceTest.java", &price),
        ("core/src/test/java/shop/core/PriceRoundingTest.java", &rounding),
        ("core/src/test/java/shop/core/TotalTest.java", &total),
        ("core/src/main/java/shop/core/sum/Total.java", &total_test),
    ]);
    let of = |path: &str| {
        w.call("tests.counterpart", json!({ "path": w.path(path) }))
            .unwrap()
    };
    let titles = |found: &Value| -> Vec<String> {
        let found = found["found"].as_array().unwrap().iter();
        found.map(|f| f["title"].as_str().unwrap().to_owned()).collect()
    };

    let price = of(PRICE_JAVA);
    assert_eq!(titles(&price), ["PriceTest", "PriceRoundingTest"]);
    assert_eq!(price["isTest"], false);
    let proposal = &price["proposal"];
    assert_eq!(
        (
            &proposal["className"],
            &proposal["framework"],
            &proposal["methods"]
        ),
        (&json!("PriceTest"), &json!("JUnit 4"), &json!(["cents"]))
    );
    assert_eq!(
        titles(&of("core/src/test/java/shop/core/PriceRoundingTest.java")),
        ["Price"]
    );
    assert_eq!(
        titles(&of("core/src/test/java/shop/core/TotalTest.java")),
        ["Total"],
        "elsewhere"
    );
    assert_eq!(
        titles(&of("core/src/main/java/shop/core/sum/Total.java")),
        ["TotalTest"]
    );
    assert!(titles(&of("core/src/main/java/shop/core/Greeter.java")).is_empty());

    let greeter = w.path("core/src/main/java/shop/core/Greeter.java");
    let new = json!({ "path": greeter, "className": "GreeterTest", "methods": ["greet"], "setUp": false });
    let made = w.call("tests.create", new.clone()).unwrap();
    assert_eq!(
        made["path"],
        w.path("core/src/test/java/shop/core/GreeterTest.java")
    );
    let text = std::fs::read_to_string(made["path"].as_str().unwrap()).unwrap();
    let line = made["span"]["line"].as_u64().unwrap() as usize;
    assert!(
        text.lines().nth(line - 1).unwrap().contains("void greet()"),
        "{text}"
    );
    assert!(w.call("tests.create", new).is_err(), "nothing is overwritten");
    let nameless = json!({ "path": greeter, "className": "../Evil", "methods": [], "setUp": false });
    assert!(w.call("tests.create", nameless).is_err());

    let main = of(MAIN_JAVA);
    assert_eq!(main["proposal"]["framework"], "");
    let no_junit =
        json!({ "path": w.path(MAIN_JAVA), "className": "MainTest", "methods": [], "setUp": false });
    let refused = w.call("tests.create", no_junit).unwrap_err();
    assert_eq!(format!("{:?}", refused.code), "NoTestFramework");
}

#[test]
fn folders_say_what_they_are_for() {
    let w = World::with(&[
        (
            "core/src/test/java/shop/core/PriceTest.java",
            "package shop.core;\nclass PriceTest {}\n",
        ),
        ("core/src/test/resources/data.json", "{}"),
    ]);
    let facts = |folder: &str| -> Vec<String> {
        let entries = w.call("fs.list", json!({ "path": w.path(folder) })).unwrap();
        let show = |e: &Value| format!("{} {} {}", e["name"].as_str().unwrap(), e["role"], e["hasTests"]);
        entries.as_array().unwrap().iter().map(show).collect()
    };
    assert_eq!(
        facts(""),
        [
            r#"app "module" false"#,
            r#"core "module" true"#,
            "pom.xml null false"
        ]
    );
    assert_eq!(
        facts("core/src"),
        [r#"main/java "sources" false"#, "test null true"],
        "folders are joined up to the sources"
    );
    assert_eq!(
        facts("core/src/test"),
        [r#"java "tests" true"#, r#"resources "testResources" false"#]
    );
    assert_eq!(facts("core/src/test/java"), ["shop/core null true"]);
    assert_eq!(
        facts("core/src/test/java/shop/core"),
        ["PriceTest.java null true"]
    );
    assert_eq!(
        facts("core/src/main/java/shop/core"),
        ["Greeter.java null false", "Price.java null false"]
    );
}
