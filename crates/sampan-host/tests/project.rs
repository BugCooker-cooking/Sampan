//! Opens small Maven projects through the same interface the app uses.

mod common;

use common::*;
use sampan_host::{ErrorCode, Event, METHODS};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn palettes_are_per_mode_and_reject_invalid_changes_atomically() {
    let w = World::open();
    let set =
        |mode: &str, palette: Value| w.call("settings.palette", json!({ "mode": mode, "palette": palette }));
    let custom = json!({ "accent":"#39768f", "terminalText":"#194a22" });
    let dark = json!({ "current": {"type":"#bfeef0"}, "custom":custom });
    let first = set("dark", dark.clone()).unwrap();
    assert_eq!(first["palettes"]["dark"], dark);
    let saved = set("light", json!({ "current":custom })).unwrap();
    assert_eq!(saved["palettes"]["dark"], dark);
    assert_eq!(saved["palettes"]["light"]["current"], custom);
    for invalid in [
        json!({ "current":{"accent":"#ZZ0000"} }),
        json!({ "current":{"--editor":"#f5f5f5"} }),
        json!({ "custom":{"keyword":"var(--accent)"} }),
    ] {
        assert_eq!(set("dark", invalid).unwrap_err().code, ErrorCode::Invalid);
    }
    assert_eq!(set("system", dark).unwrap_err().code, ErrorCode::Invalid);
    let read = w.call("settings.get", json!({ "system":"en" })).unwrap();
    assert_eq!(read["palettes"], saved["palettes"]);
}

#[test]
fn a_failed_palette_write_does_not_leak_into_the_next_settings_save() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("preferences");
    // A file blocks directory creation on both platforms, even for an administrator.
    std::fs::write(&data, "unrelated").unwrap();
    let dirs = sampan_host::Dirs {
        data: data.clone(),
        cache: tmp.path().join("cache"),
    };
    let host = sampan_host::Host::new(dirs, |_: Event| {});
    let before = host.call("settings.get", &json!({})).unwrap();
    let change = json!({"mode":"light", "palette":{"current":{"accent":"#155480"}}});
    let failed = host.call("settings.palette", &change).unwrap_err();
    assert_eq!(failed.code, ErrorCode::Io);
    assert_eq!(std::fs::read_to_string(&data).unwrap(), "unrelated");
    assert_eq!(host.call("settings.get", &json!({})).unwrap(), before);

    std::fs::rename(&data, tmp.path().join("other")).unwrap();
    let appearance = json!({"theme":"dark","language":"en"});
    let saved = host.call("settings.appearance", &appearance).unwrap();
    assert_eq!(saved["palettes"], before["palettes"]);
    let on_disk: Value = serde_json::from_slice(&std::fs::read(data.join("settings.json")).unwrap()).unwrap();
    assert_eq!(on_disk["palettes"], before["palettes"]);
    assert_eq!(on_disk["theme"], "dark");
    let retried = host.call("settings.palette", &change).unwrap();
    assert_eq!(retried["palettes"]["light"]["current"]["accent"], "#155480");
}

#[test]
fn reopens_valid_files_once_without_following_external_paths() {
    let w = World::open();
    let file = w.path("pom.xml");
    let files = w
        .call(
            "project.resume",
            json!({"paths": [file, w.path("gone.java"), file, "/etc/hosts", w.path("../settings.json")]}),
        )
        .unwrap();
    assert_eq!(files.as_array().unwrap().len(), 1);
    assert_eq!(files[0]["path"], file);
}

#[test]
fn rerun_preserves_maven_module_and_quoted_properties() {
    let mut w = World::with(&[
        ("mvnw", "#!/bin/sh\nprintf '<%s>\\n' \"$@\"\n"),
        ("mvnw.cmd", "@echo %*\r\n"),
    ]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(w.path("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let modules = w.call("maven.modules", json!({})).unwrap();
    let app = modules
        .as_array()
        .unwrap()
        .iter()
        .find(|m| {
            m["pom"]
                .as_str()
                .unwrap()
                .replace('\\', "/")
                .ends_with("/app/pom.xml")
        })
        .unwrap();
    let original = w
        .call(
            "run.maven",
            json!({"module": app["id"], "goals": "test \"-Dmessage=hello world\""}),
        )
        .unwrap();
    let finish = |w: &mut World, r: &Value| {
        let id = r["id"].as_u64().unwrap() as u32;
        w.wait(|e| matches!(e, Event::RunChanged{run} if run.id == id && run.exit_code.is_some()));
        w.call("run.output", json!({"run":id})).unwrap()["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = finish(&mut w, &original);
    assert!(
        first.contains("-pl") && first.contains("app") && first.contains("-Dmessage=hello world"),
        "{first}"
    );
    let again = w.call("run.repeatBuild", json!({"run":original["id"]})).unwrap();
    assert_eq!(first, finish(&mut w, &again));
}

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
fn run_markers_follow_one_buffer_and_use_the_runnable_overload() {
    let w = World::open();
    let markers = |path: &str, text: &str| {
        w.call("run.markers", json!({"path": w.path(path), "text": text}))
            .unwrap()
    };
    assert_eq!(markers(MAIN_JAVA, "class Main {}")["targets"], json!([]));
    let code = r#"package shop.app;
@SpringBootApplication class Main {
    static int main = 0;
    static void main() {}
    public static void main(int[] values) {}
    public static void main(java.lang.String... args) {}
    static class Nested {
        public static void main(String args[]) {}
    }
}
class Private { private static void main(String[] args) {} }
class WrongType { public static void main(MyString[] args) {} }
class WrongReturn { public static int main(String[] args) { return 0; } }
class Instance { public void main(String[] args) {} }
// public static void main(String[] args) {}
"#;
    let found = markers(MAIN_JAVA, code);
    assert_eq!(found["tests"], json!([]));
    assert_eq!(
        found["targets"],
        json!([
            {"mainClass":"shop.app.Main","name":"Main","module":"app","springBoot":true,"path":w.path(MAIN_JAVA),"line":5,"ambiguous":false},
            {"mainClass":"shop.app.Main$Nested","name":"Nested","module":"app","springBoot":false,"path":w.path(MAIN_JAVA),"line":7,"ambiguous":false}
        ])
    );
    assert_eq!(markers("pom.xml", code)["targets"], json!([]));
    assert_eq!(
        w.call("run.targets", json!({})).unwrap(),
        markers(MAIN_JAVA, MAIN)["targets"]
    );
    assert_eq!(
        w.call("run.configurations", json!({})).unwrap()["list"],
        json!([])
    );
    assert_eq!(
        w.call(
            "run.markers",
            json!({"path": w.path("../Other.java"), "text": code})
        )
        .unwrap_err()
        .code,
        ErrorCode::Forbidden
    );
}

#[test]
fn a_main_class_in_two_modules_is_selected_by_source_file() {
    let second = "core/src/main/java/shop/app/Main.java";
    let other = "package shop.app; public class Main { public static void main(String[] args) { System.out.println(\"from core\"); } }";
    let mut w = World::with(&[(second, other)]);
    let main = "shop.app.Main";
    assert!(w.call("run.select", json!({"mainClass":main})).is_err());
    let select = |file| w.call("run.select", json!({"mainClass":main,"path":w.path(file)}));
    assert_eq!(select("../outside.java").unwrap_err().code, ErrorCode::Forbidden);
    assert_eq!(select(PRICE_JAVA).unwrap_err().code, ErrorCode::NotFound);
    let first = select(MAIN_JAVA).unwrap();
    let both = select(second).unwrap();
    assert_ne!(first["selected"], both["selected"]);
    assert_eq!(both["list"][0]["mainFile"], w.path(MAIN_JAVA));
    assert_eq!(both["list"][1]["mainFile"], w.path(second));
    assert_eq!(select(MAIN_JAVA).unwrap()["selected"], first["selected"]);
    if !w.has_jdk() {
        return;
    }
    for (id, expected) in [
        (&both["selected"], "from core"),
        (&first["selected"], "你好 Sampan 42 of 10"),
    ] {
        let run = w.call("run.start", json!({"id":id})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        w.wait(|e| matches!(e, Event::RunChanged { run: r } if r.id == run && r.state == sampan_host::run::RunState::Exited));
        let output = w.call("run.output", json!({"run":run})).unwrap();
        assert_eq!(output["text"].as_str().unwrap().trim(), expected);
    }
    assert!(!w.root.join("core/target").exists());
    assert!(!w.root.join("app/target").exists());
}

#[test]
fn a_plain_folder_runs_the_chosen_class_and_its_referenced_sources_only() {
    let path = "空 格 & src/demo/Example.java";
    let mut w = World::project(&[
        (
            path,
            r#"package demo;
            class Other { public static void main(String[] args) { System.out.println("other"); } }
            public class Example { public static void main(String[] args) { System.out.println(Helper.message()); } }"#,
        ),
        (
            "空 格 & src/demo/Helper.java",
            r#"package demo; class Helper { static String message() { return "你好"; } }"#,
        ),
        (
            "空 格 & src/demo/Unrelated.java",
            "package demo; class Unrelated { int n = ; }",
        ),
    ]);
    if !w.has_jdk() {
        return;
    }
    for (class, text) in [("demo.Example", "你好"), ("demo.Other", "other")] {
        let run = w.call("run.java", json!({"mainClass":class})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        w.wait(|e| matches!(e, Event::RunChanged { run: r } if r.id == run && r.state == sampan_host::run::RunState::Exited));
        let output = w.call("run.output", json!({"run":run})).unwrap();
        assert_eq!(output["text"].as_str().unwrap().trim(), text);
    }
    assert_eq!(
        std::fs::read_dir(w.root.join("空 格 & src/demo"))
            .unwrap()
            .count(),
        3
    );
    assert_eq!(std::fs::read_dir(&w.root).unwrap().count(), 1);
}

#[test]
fn runs_a_main_in_test_sources_with_the_test_classpath() {
    let path = "app/src/test/java/shop/app/Probe.java";
    let source = "package shop.app; public class Probe { public static void main(String[] args) { System.out.println(new Main().greet(\"probe\")); } }";
    let mut w = World::with(&[(path, source)]);
    if !w.has_jdk() {
        return;
    }
    let run = w
        .call("run.java", json!({"mainClass": "shop.app.Probe"}))
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    w.wait(|e| matches!(e, Event::RunChanged { run: r } if r.id == run && r.state == sampan_host::run::RunState::Exited));
    let output = w.call("run.output", json!({"run": run})).unwrap();
    assert_eq!(output["text"].as_str().unwrap().trim(), "你好 probe");
    assert!(!w.root.join("app/target").exists());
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
    let expected = w.path("core/src/main/java/shop/core/Agent.java");
    std::fs::write(&expected, "package shop.core; public class Agent {}").unwrap();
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

#[test]
fn ranks_exact_types_and_recent_uses_without_promoting_names_from_comments() {
    let w = World::with(&[]);
    let first = |source: &str| {
        let offset = source.split_once('|').unwrap().0.encode_utf16().count();
        let cursor = json!({"path":w.path("app/src/main/java/shop/app/Example.java"),"text":source.replace('|',""),"offset":offset});
        w.call("java.complete", cursor).unwrap()["items"][0]["label"].clone()
    };
    assert_eq!(
        first("class Example { String f(int readCount, String readText) { return read|; } }"),
        "readText"
    );
    assert_eq!(
        first(
            "class Example { String findText(){return null;} int findCount(){return 1;} void f(){ String n = this.find|; } }"
        ),
        "findText"
    );
    assert_eq!(
        first(
            "class Example { void setValue(String v){} void f(int valueA, String valueB) { setValue(value|); } }"
        ),
        "valueB"
    );
    assert_eq!(
        first(
            "class Example { void setValue(String v){} void setValue(int v){} void f(int valueA, String valueB) { setValue(value|); } }"
        ),
        "valueA"
    );
    assert_eq!(
        first("class Example { void f(int idA, int idB){ int n=idB; /* idA idA idA */ n = id|; } }"),
        "idB"
    );
    assert_eq!(
        first("class Example { void f(int id, int idB){ int n=idB; n = id|; } }"),
        "id"
    );
}

#[test]
fn live_templates_expand_only_at_the_right_place_and_preserve_utf16_offsets() {
    let w = World::open();
    let complete = |source: &str, abbr: &str| {
        let offset = source.split_once('|').unwrap().0.encode_utf16().count();
        let cursor = json!({"path":w.path("app/src/main/java/shop/app/Example.java"),"text":source.replace('|',""),"offset":offset});
        w.call("java.complete", cursor).unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["label"] == abbr && i["kind"] == "snippet")
            .cloned()
            .unwrap_or_default()
    };
    let statement = "class Example { void show(String name) { name.sout|; } }";
    let print = complete(statement, "sout");
    assert_eq!(print["insert"], "System.out.println(name);");
    assert_eq!(print["replaceBefore"], 5);
    assert_eq!(
        complete("class Example { void f(boolean x){ x.if|; } }", "if")["insert"],
        "if (x) {\n\t${}\n}"
    );
    assert!(complete("class Example { void f(int x){ x.nn|; } }", "nn").is_null());
    assert!(complete("class Example { void f(String x){ Object a=x.sout|; } }", "sout").is_null());
    assert!(!complete("class Example { psvm|\n}", "psvm").is_null());
    let value = json!({"key":"logi","body":"log.info(${message});","statement":true});
    w.call("settings.templates", json!({"templates":[value]}))
        .unwrap();
    assert_eq!(
        complete("class Example { void f(){ logi|\n} }", "logi")["insert"],
        value["body"]
    );
    assert!(complete("class Example { logi|\n}", "logi").is_null());
    assert!(complete("class Example { void f(){ //logi|\n} }", "logi").is_null());
    assert_eq!(
        w.call("settings.templates", json!({"templates":[value,value]}))
            .unwrap_err()
            .code,
        ErrorCode::Invalid
    );
    assert_eq!(
        complete("class Example { void f(String 科目){ 科目.sout|; } }", "sout")["replaceBefore"],
        3
    );
}
