//! A Gradle build, opened like a Maven project: its projects become modules,
//! their code is built and run by Sampan, and its tasks are run by Gradle.

mod common;

use common::{MAIN, OTHER, PRICE, SERVICE, World};
use sampan_host::Event;
use serde_json::json;

const SETTINGS: &str = "rootProject.name = \"shop\"\ninclude(\"core\", \"app\")\n";
const ROOT: &str = "subprojects {\n    apply plugin: 'java'\n    group = 'shop'\n    version = '1.2'\n}\n";
const APP: &str = "dependencies {\n    implementation project(':core')\n}\n";

fn open() -> World {
    World::project(&[
        ("settings.gradle.kts", SETTINGS),
        ("build.gradle", ROOT),
        ("app/build.gradle", APP),
        ("core/src/main/java/shop/core/Price.java", PRICE),
        ("core/src/main/java/shop/core/Greeter.java", SERVICE),
        ("app/src/main/java/shop/app/Main.java", MAIN),
        ("app/src/main/java/shop/app/Other.java", OTHER),
    ])
}

#[test]
fn the_projects_of_a_build_are_modules() {
    let w = open();
    let modules = w.call("maven.modules", json!({})).unwrap();
    let names: Vec<&str> = modules
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["shop", "core", "app"]);
    assert_eq!(modules[1]["gradle"], ":core");
    assert_eq!(modules[1]["coordinates"], "shop:core:1.2");
    assert_eq!(modules[2]["aggregator"], modules[0]["id"]);
    assert!(modules[2]["tasks"].as_array().unwrap().contains(&json!("test")));
    let status = w.call("project.status", json!({})).unwrap();
    assert_eq!(
        (status["modules"].as_u64(), status["gradleModules"].as_u64()),
        (Some(3), Some(3))
    );
}

#[test]
fn builds_and_runs_the_code_without_gradle() {
    let mut w = open();
    if !w.has_jdk() {
        return;
    }
    let built = w.build();
    assert_eq!(
        (built["ok"].as_bool(), built["compiled"].as_u64()),
        (Some(true), Some(4)),
        "{built}"
    );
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
    w.wait(ended);
    let output = w.call("run.output", json!({ "run": run })).unwrap();
    assert_eq!(output["text"].as_str().unwrap().trim(), "你好 Sampan 42 of 10");
    assert!(
        !w.root.join("app/build").exists(),
        "Gradle's folder is left alone"
    );
}

#[test]
fn runs_tasks_with_the_wrapper_of_the_build() {
    let mut w = open();
    // A stand-in for Gradle that says what it was asked for.
    // Expand the actual arguments, without cmd.exe's quoting of '=' in %*.
    std::fs::write(w.root.join("gradlew.bat"), "@echo asked for %~1 %~2 %~3 %~4\r\n").unwrap();
    let wrapper = w.root.join("gradlew");
    std::fs::write(&wrapper, "#!/bin/sh\necho \"asked for $*\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let app = w.call("maven.modules", json!({})).unwrap()[2]["id"].clone();
    let run = w
        .call("run.gradle", json!({ "tasks": "test --info", "module": app }))
        .unwrap();
    assert_eq!(run["title"], "gradle :app:test --info");
    let run = run["id"].as_u64().unwrap() as u32;
    let ended = |e: &Event| matches!(e, Event::RunChanged { run: r } if r.id == run && r.exit_code.is_some());
    w.wait(ended);
    let output = w.call("run.output", json!({ "run": run })).unwrap();
    assert_eq!(
        output["text"].as_str().unwrap().trim(),
        "asked for --console=plain :app:test --info"
    );

    let again = w.call("run.repeatBuild", json!({ "run": run })).unwrap();
    let id = again["id"].as_u64().unwrap() as u32;
    w.wait(|e| matches!(e, Event::RunChanged { run: r } if r.id == id && r.exit_code.is_some()));
    assert_eq!(
        output["text"],
        w.call("run.output", json!({"run": id})).unwrap()["text"]
    );
    assert!(
        w.call("run.gradle", json!({"tasks": "build", "module": 10000}))
            .is_err()
    );

    // Without a module, tasks are for the whole build.
    let run = w
        .call("run.gradle", json!({ "tasks": "build", "module": null }))
        .unwrap();
    assert_eq!(run["title"], "gradle build");
}

#[test]
fn reads_a_build_script_again_when_it_changes() {
    let mut w = open();
    std::fs::write(
        w.root.join("app/build.gradle"),
        format!("{APP}dependencies {{\n    implementation 'org.absent:thing:1.0'\n}}\n"),
    )
    .unwrap();
    w.wait(|e| {
        matches!(e, Event::ProjectStatus { status } if !status.loading && status.missing == ["org.absent:thing:1.0"])
    });
}
