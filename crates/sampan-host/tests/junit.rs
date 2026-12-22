//! Runs real tests with real versions of JUnit, which have to be in the local
//! Maven repository. Without them these tests do nothing, unless
//! `SAMPAN_REQUIRE_JUNIT` is set, as it is on the build server.

mod common;

use common::*;
use sampan_host::testing::results::{TestNode, TestState, TestSummary};
use sampan_host::{ErrorCode, Event};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const JUPITER: &str = "<dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.8.2</version><scope>test</scope></dependency>";
const JUNIT4: &str = "<dependency><groupId>junit</groupId><artifactId>junit</artifactId><version>4.12</version><scope>test</scope></dependency>";
const JUNIT3: &str = "<dependency><groupId>junit</groupId><artifactId>junit</artifactId><version>3.8.1</version><scope>test</scope></dependency>";
const SETTINGS: &str = "<build><plugins><plugin><artifactId>maven-surefire-plugin</artifactId><configuration><argLine>@{argLine} -Dfrom.line=yes</argLine><systemPropertyVariables><stage>test</stage></systemPropertyVariables></configuration></plugin></plugins></build>";

const PRICE_TEST: &str = r#"package shop.core;

import static org.junit.jupiter.api.Assertions.*;
import static org.junit.jupiter.api.Assumptions.assumeTrue;

import org.junit.jupiter.api.*;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

class PriceTest {
    @BeforeAll static void once() { System.out.println("once"); }

    @Test void adds() {
        System.out.println("adding 你好");
        assertEquals("test", System.getProperty("stage"));
        assertEquals("yes", System.getProperty("from.line"));
        assertTrue(new java.io.File("pom.xml").exists());
    }

    @Test void wrong() {
        System.err.println("to the other stream");
        assertEquals(42, new Price(41).cents(), "the amount");
    }

    @Test void broken() {
        Object nothing = null;
        nothing.toString();
    }

    @Disabled("not today") @Test void later() {}

    @Test void unsuitable() { assumeTrue(false, "not on this computer"); }

    @ParameterizedTest @ValueSource(ints = {1, 2, 3}) void odd(int n) { assertEquals(1, n % 2); }

    @Nested class Discounts {
        @Test void apply() throws Exception {
            Thread other = new Thread(() -> System.out.println("from a thread"));
            other.start();
            other.join();
        }
    }
}
"#;

fn pom(artifact: &str, dependencies: &str, more: &str) -> String {
    format!(
        "<project><parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1.2</version></parent><artifactId>{artifact}</artifactId><dependencies>{dependencies}</dependencies>{more}</project>"
    )
}

/// `None` if this computer cannot run such tests.
fn world(files: &[(&str, &str)]) -> Option<World> {
    let w = World::with(files);
    let missing = w.call("project.status", json!({})).unwrap()["missing"].clone();
    let is_there = missing.as_array().unwrap().is_empty();
    assert!(
        is_there || std::env::var_os("SAMPAN_REQUIRE_JUNIT").is_none(),
        "not downloaded: {missing}"
    );
    (is_there && w.has_jdk()).then_some(w)
}

struct Outcome {
    run: u32,
    nodes: BTreeMap<u32, TestNode>,
    summary: TestSummary,
    exit_code: Option<i32>,
}

impl Outcome {
    /// The path of names to each node, with its state.
    fn states(&self) -> Vec<String> {
        let name = |node: &TestNode| {
            let mut names = vec![node.name.clone()];
            let mut above = node.parent;
            while let Some(parent) = self.nodes.get(&above) {
                names.push(parent.name.clone());
                above = parent.parent;
            }
            names.reverse();
            names.join(" > ")
        };
        let mut all: Vec<_> = self
            .nodes
            .values()
            .map(|n| format!("{}: {:?}", name(n), n.state))
            .collect();
        all.sort();
        all
    }

    fn node(&self, name: &str) -> &TestNode {
        let mut found = self.nodes.values().filter(|n| n.name == name);
        found
            .next()
            .unwrap_or_else(|| panic!("{name} is not in {:?}", self.states()))
    }
}

fn follow(w: &mut World, info: Value) -> Outcome {
    let run = info["id"].as_u64().unwrap() as u32;
    let mut outcome = Outcome {
        run,
        nodes: BTreeMap::new(),
        summary: TestSummary::default(),
        exit_code: None,
    };
    loop {
        match w.wait(|e| matches!(e, Event::Tests { .. } | Event::RunChanged { .. })) {
            Event::Tests {
                run: r,
                nodes,
                summary,
            } if r == run => {
                outcome.nodes.extend(nodes.into_iter().map(|n| (n.id, n)));
                outcome.summary = summary;
            }
            Event::RunChanged { run: info } if info.id == run && format!("{:?}", info.state) == "Exited" => {
                outcome.exit_code = info.exit_code;
                break;
            }
            _ => {}
        }
    }
    // What was said along the way is the same as what is known in the end.
    let tree = w.call("tests.tree", json!({ "run": run })).unwrap();
    let told: Vec<Value> = outcome.nodes.values().map(|n| json!(n)).collect();
    assert_eq!(tree["nodes"], json!(told));
    assert_eq!(tree["summary"], json!(outcome.summary));
    outcome
}

fn test(class: &str, method: &str) -> Value {
    json!({ "className": class, "method": method, "params": "" })
}

fn run(w: &mut World, path: &str, tests: Value) -> Outcome {
    let info = w
        .call("tests.run", json!({ "path": w.path(path), "tests": tests }))
        .unwrap();
    follow(w, info)
}

fn output(w: &World, run: u32, node: u32) -> String {
    let text = w.call("run.output", json!({ "run": run, "node": node })).unwrap();
    text["text"].as_str().unwrap().replace("\r\n", "\n")
}

#[test]
fn junit_5_from_discovery_to_the_last_detail() {
    const FILE: &str = "core/src/test/java/shop/core/PriceTest.java";
    let core = pom("core", JUPITER, SETTINGS);
    let Some(mut w) = world(&[("core/pom.xml", &core), (FILE, PRICE_TEST)]) else {
        return;
    };

    let marks = w
        .call("tests.marks", json!({ "path": w.path(FILE), "text": PRICE_TEST }))
        .unwrap();
    let names: Vec<&str> = marks
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "PriceTest",
            "adds",
            "wrong",
            "broken",
            "later",
            "unsuitable",
            "odd",
            "Discounts",
            "apply"
        ]
    );

    let all = run(&mut w, "core", json!([]));
    assert_eq!(
        all.states(),
        [
            "PriceTest > Discounts > apply: Passed",
            "PriceTest > Discounts: Passed",
            "PriceTest > adds: Passed",
            "PriceTest > broken: Broken",
            "PriceTest > later: Skipped",
            "PriceTest > odd(int) > [1] n=1: Passed",
            "PriceTest > odd(int) > [2] n=2: Failed",
            "PriceTest > odd(int) > [3] n=3: Passed",
            "PriceTest > odd(int): Failed",
            "PriceTest > unsuitable: Skipped",
            "PriceTest > wrong: Failed",
            "PriceTest: Failed",
        ]
    );
    let s = &all.summary;
    assert_eq!((s.total, s.passed, s.failed, s.skipped), (9, 4, 3, 2));
    assert_eq!(all.exit_code, Some(1));

    // What a test prints belongs to it, also if one of its threads did it.
    let of = |name: &str| output(&w, all.run, all.node(name).id);
    assert_eq!(of("adds"), "adding 你好\n");
    assert_eq!(of("Discounts"), "from a thread\n");
    assert!(of("PriceTest").starts_with("once\n"));
    let wrong = of("wrong");
    assert!(wrong.starts_with("to the other stream\n\u{1b}[31m"), "{wrong}");
    assert!(
        wrong.ends_with("PriceTest.java:22)\n"),
        "the rest is JUnit: {wrong}"
    );
    assert_eq!(of("later"), "\u{1b}[33mnot today\u{1b}[0m\n");

    let wrong = all.node("wrong");
    assert_eq!(wrong.message, "the amount ==> expected: <42> but was: <41>");
    let place = wrong.place.as_ref().unwrap();
    assert_eq!((place.path.as_str(), place.line), (w.path(FILE).as_str(), 21));
    let sides = w
        .call("tests.comparison", json!({ "run": all.run, "node": wrong.id }))
        .unwrap();
    assert_eq!(sides, json!({ "expected": "42", "actual": "41" }));
    assert!(all.node("broken").message.starts_with("NullPointerException"));
    let source = w
        .call(
            "tests.source",
            json!({ "run": all.run, "node": all.node("apply").id }),
        )
        .unwrap();
    assert_eq!(source["span"]["line"], 36);

    // Only what has failed, down to single invocations.
    let again = w
        .call(
            "tests.again",
            json!({ "run": all.run, "what": { "kind": "failed" } }),
        )
        .unwrap();
    assert_eq!(again["title"], "core");
    let again = follow(&mut w, again);
    assert_eq!((again.summary.total, again.summary.failed), (3, 3));
    assert!(
        again
            .states()
            .contains(&"PriceTest > odd(int) > [2] n=2: Failed".to_owned())
    );

    // A single invocation, and then what that run was about.
    let two = all.node("[2] n=2").id;
    let single = w
        .call(
            "tests.again",
            json!({ "run": all.run, "what": { "kind": "node", "id": two } }),
        )
        .unwrap();
    assert_eq!(single["title"], "PriceTest.odd");
    let single = follow(&mut w, single);
    assert_eq!(
        single.states(),
        [
            "PriceTest > odd(int) > [2] n=2: Failed",
            "PriceTest > odd(int): Failed",
            "PriceTest: Failed"
        ]
    );
    let whole = w
        .call(
            "tests.again",
            json!({ "run": single.run, "what": { "kind": "everything" } }),
        )
        .unwrap();
    assert_eq!(follow(&mut w, whole).summary.total, 3);
    let nested = json!({ "kind": "node", "id": all.node("Discounts").id });
    let nested = w
        .call("tests.again", json!({ "run": all.run, "what": nested }))
        .unwrap();
    assert_eq!(nested["title"], "Discounts");
    assert_eq!(follow(&mut w, nested).summary.total, 1);

    // After it was corrected.
    w.edit(FILE, "new Price(41)", "new Price(42)");
    let single = run(&mut w, FILE, json!([test("shop.core.PriceTest", "wrong")]));
    assert_eq!(
        single.states(),
        ["PriceTest > wrong: Passed", "PriceTest: Passed"]
    );
    assert_eq!(single.exit_code, Some(0));
    let nested = run(&mut w, FILE, json!([test("shop.core.PriceTest$Discounts", "")]));
    assert_eq!(nested.summary.total, 1);
}

#[test]
fn a_test_can_be_debugged_and_stopped() {
    const FILE: &str = "core/src/test/java/shop/core/PriceTest.java";
    let core = pom("core", JUPITER, "");
    let text = "package shop.core;\nimport org.junit.jupiter.api.*;\nclass PriceTest {\n  @Test void adds() {\n    int cents = new Price(7).cents();\n    Assertions.assertEquals(7, cents);\n  }\n  @Test void waits() throws Exception { System.out.println(\"waiting\"); Thread.sleep(60000); }\n}\n";
    let Some(mut w) = world(&[("core/pom.xml", &core), (FILE, text)]) else {
        return;
    };
    for (path, line) in [(FILE, 5), (PRICE_JAVA, 6)] {
        w.call("debug.toggle", json!({ "path": w.path(path), "line": line }))
            .unwrap();
    }
    let request =
        json!({ "path": w.path(FILE), "tests": [test("shop.core.PriceTest", "adds")], "debug": true });
    let info = w.call("tests.run", request).unwrap();
    let mut places = Vec::new();
    let mut last = 0;
    while places.len() < 2 {
        let is_stop = |e: &Event| matches!(e, Event::Debug { state } if state.status.stop.as_ref().is_some_and(|s| s.id != last));
        let Event::Debug { state } = w.wait(is_stop) else {
            unreachable!()
        };
        let stop = state.status.stop.unwrap();
        last = stop.id;
        let at = json!({ "run": info["id"], "stop": stop.id, "thread": stop.thread, "from": 0, "count": 5 });
        let frames = w.call("debug.frames", at).unwrap();
        let top = &frames["frames"][0];
        places.push(format!("{}:{}", top["method"], top["line"]));
        w.call("debug.resume", json!({ "run": info["id"] })).unwrap();
    }
    assert_eq!(places, ["\"cents\":6", "\"adds\":5"]);
    let outcome = follow(&mut w, info);
    assert_eq!(
        outcome.states(),
        ["PriceTest > adds: Passed", "PriceTest: Passed"]
    );

    let request = json!({ "path": w.path(FILE), "tests": [test("shop.core.PriceTest", "waits")] });
    let info = w.call("tests.run", request).unwrap();
    // println can write its text and the line ending in separate output events.
    // Stopping at "waiting" can kill the JVM before it emits the newline.
    let id = info["id"].as_u64().unwrap() as u32;
    w.wait(|e| matches!(e, Event::RunOutput { run, text, .. } if *run == id && text.contains('\n')));
    w.call("run.stop", json!({ "run": info["id"] })).unwrap();
    let outcome = follow(&mut w, info);
    assert_eq!(
        outcome.states(),
        ["PriceTest > waits: Stopped", "PriceTest: Stopped"]
    );
    let text = output(&w, outcome.run, 0);
    assert_eq!(text, "waiting\n", "nobody has to be told that it was stopped");
}

#[test]
fn junit_4_and_what_it_inherits_from_junit_3() {
    const FILE: &str = "core/src/test/java/shop/core/OldTest.java";
    let old = r#"package shop.core;
import static org.junit.Assert.*;
import org.junit.*;
import org.junit.runner.RunWith;
import org.junit.runners.Parameterized;
public class OldTest {
    @Test public void works() { System.out.println("working"); }
    @Test public void wrong() { assertEquals("a1c", "abc"); }
    @Test public void number() { assertEquals(1, 2); }
    @Ignore("some day") @Test public void later() {}
    @Test public void unsuitable() { Assume.assumeTrue(false); }
    @Test(expected = IllegalStateException.class) public void missing() {}
    @RunWith(Parameterized.class) public static class Values {
        @Parameterized.Parameters public static Object[] data() { return new Object[] {1, 2}; }
        @Parameterized.Parameter public int value;
        @Test public void odd() { assertEquals(1, value % 2); }
    }
}
"#;
    let ancient = "package shop.core;\npublic class AncientTest extends junit.framework.TestCase {\n  public void testIt() { assertEquals(1, 1); }\n  public void testOther() { fail(\"no\"); }\n}\n";
    let setup = "package shop.core;\nimport org.junit.*;\npublic class SetupTest {\n  @BeforeClass public static void fails() { throw new IllegalStateException(\"no database\"); }\n  @Test public void never() {}\n}\n";
    let core = pom("core", JUNIT4, "");
    let Some(mut w) = world(&[
        ("core/pom.xml", &core),
        (FILE, old),
        ("core/src/test/java/shop/core/AncientTest.java", ancient),
        ("core/src/test/java/shop/core/SetupTest.java", setup),
    ]) else {
        return;
    };
    let all = run(&mut w, "core/src/test/java/shop", json!([]));
    assert_eq!(
        all.states(),
        [
            "AncientTest > testIt: Passed",
            "AncientTest > testOther: Failed",
            "AncientTest: Failed",
            "OldTest > later: Skipped",
            "OldTest > missing: Failed",
            "OldTest > number: Failed",
            "OldTest > unsuitable: Skipped",
            "OldTest > works: Passed",
            "OldTest > wrong: Failed",
            "OldTest: Failed",
            "SetupTest > never: Skipped",
            "SetupTest: Broken",
        ]
    );
    assert_eq!(output(&w, all.run, all.node("works").id), "working\n");
    let sides = |name: &str| {
        let node = all.node(name).id;
        w.call("tests.comparison", json!({ "run": all.run, "node": node }))
            .unwrap()
    };
    assert_eq!(sides("wrong"), json!({ "expected": "a1c", "actual": "abc" }));
    assert_eq!(sides("number"), json!({ "expected": "1", "actual": "2" }));

    let again = w
        .call(
            "tests.again",
            json!({ "run": all.run, "what": { "kind": "failed" } }),
        )
        .unwrap();
    let again = follow(&mut w, again);
    assert_eq!(
        (again.summary.total, again.summary.failed),
        (6, 5),
        "{:?}",
        again.states()
    );

    let values = run(&mut w, FILE, json!([test("shop.core.OldTest$Values", "odd")]));
    assert_eq!(
        values.states(),
        [
            "OldTest$Values > [0] > odd[0]: Passed",
            "OldTest$Values > [0]: Passed",
            "OldTest$Values > [1] > odd[1]: Failed",
            "OldTest$Values > [1]: Failed",
            "OldTest$Values: Failed",
        ]
    );
    let again = w
        .call(
            "tests.again",
            json!({ "run": values.run, "what": { "kind": "failed" } }),
        )
        .unwrap();
    assert_eq!(follow(&mut w, again).summary.total, 1);
    let second = json!({ "kind": "node", "id": values.node("[1]").id });
    let second = w
        .call("tests.again", json!({ "run": values.run, "what": second }))
        .unwrap();
    let second = follow(&mut w, second);
    assert_eq!((second.summary.total, second.summary.failed), (1, 1));
}

#[test]
fn junit_3_alone() {
    const FILE: &str = "core/src/test/java/shop/core/AncientTest.java";
    let ancient = "package shop.core;\npublic class AncientTest extends junit.framework.TestCase {\n  public void testIt() { assertEquals(1, 1); }\n  public void testOther() { assertEquals(\"a\", \"b\"); }\n}\n";
    let core = pom("core", JUNIT3, "");
    let Some(mut w) = world(&[("core/pom.xml", &core), (FILE, ancient)]) else {
        return;
    };
    let all = run(&mut w, "core", json!([]));
    assert_eq!(
        all.states(),
        [
            "AncientTest > testIt: Passed",
            "AncientTest > testOther: Failed",
            "AncientTest: Failed",
        ]
    );
    let single = run(&mut w, FILE, json!([test("shop.core.AncientTest", "testIt")]));
    assert_eq!((single.summary.total, single.exit_code), (1, Some(0)));
}

#[test]
fn several_modules_abstract_classes_and_programs_that_end_early() {
    let base = "package shop.core;\nimport org.junit.jupiter.api.*;\npublic abstract class Contract {\n  protected abstract int value();\n  @Test void holds() { Assertions.assertTrue(value() > 0); }\n}\n";
    let one = "package shop.core;\nclass OneTest extends Contract { protected int value() { return 1; } }\n";
    let none =
        "package shop.core;\nclass NoneTest extends Contract { protected int value() { return 0; } }\n";
    let exit = "package shop.app;\nimport org.junit.jupiter.api.*;\n@TestMethodOrder(MethodOrderer.MethodName.class)\nclass ExitTest {\n  @Test void a() {}\n  @Test void b() { System.exit(0); }\n  @Test void c() {}\n}\n";
    let core = pom("core", JUPITER, "");
    let app = pom(
        "app",
        &format!(
            "<dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1.2</version></dependency>{JUPITER}"
        ),
        "",
    );
    let Some(mut w) = world(&[
        ("core/pom.xml", &core),
        ("app/pom.xml", &app),
        ("core/src/test/java/shop/core/Contract.java", base),
        ("core/src/test/java/shop/core/OneTest.java", one),
        ("core/src/test/java/shop/core/NoneTest.java", none),
        ("app/src/test/java/shop/app/ExitTest.java", exit),
    ]) else {
        return;
    };
    let both = run(
        &mut w,
        "core/src/test/java/shop/core/Contract.java",
        json!([test("shop.core.Contract", "holds")]),
    );
    assert_eq!(
        both.states(),
        [
            "NoneTest > holds: Failed",
            "NoneTest: Failed",
            "OneTest > holds: Passed",
            "OneTest: Passed"
        ]
    );
    let place = both.nodes.values().find_map(|n| n.place.clone()).unwrap();
    assert!(place.path.ends_with("Contract.java"), "{place:?}");

    let all = run(&mut w, "", json!([]));
    assert_eq!(
        all.states(),
        [
            "app > ExitTest > a: Passed",
            "app > ExitTest > b: Stopped",
            "app > ExitTest > c: Waiting",
            "app > ExitTest: Stopped",
            "app: Stopped",
            "core > NoneTest > holds: Failed",
            "core > NoneTest: Failed",
            "core > OneTest > holds: Passed",
            "core > OneTest: Passed",
            "core: Failed",
        ]
    );
    assert_eq!(all.exit_code, Some(1));
    assert!(output(&w, all.run, 0).contains('0'), "the exit code is mentioned");
    let module = json!({ "kind": "node", "id": all.node("core").id });
    let module = w
        .call("tests.again", json!({ "run": all.run, "what": module }))
        .unwrap();
    assert_eq!(module["title"], "core");
    assert_eq!(follow(&mut w, module).summary.total, 2);

    let code = |path: &str| {
        let request = json!({ "path": w.path(path), "tests": [] });
        w.call("tests.run", request).unwrap_err().code
    };
    assert_eq!(code("app/src/main/resources"), ErrorCode::NoTests);
    assert_eq!(code("core/src/test/java/nowhere"), ErrorCode::NoTests);
    assert!(
        all.nodes.values().all(|n| n.state != TestState::Running),
        "nothing goes on after the end"
    );
}

#[test]
fn tests_need_a_framework_and_have_to_compile() {
    const FILE: &str = "core/src/test/java/shop/core/PriceTest.java";
    let core = pom("core", JUPITER, "");
    let text = "package shop.core;\nimport org.junit.jupiter.api.Test;\nclass PriceTest { @Test void adds() { new Price(); } }\n";
    let other = "package shop.app;\nclass OtherTest {}\n";
    let Some(mut w) = world(&[
        ("core/pom.xml", &core),
        (FILE, text),
        ("app/src/test/java/shop/app/OtherTest.java", other),
    ]) else {
        return;
    };
    let broken = run(&mut w, FILE, json!([test("shop.core.PriceTest", "")]));
    assert_eq!((broken.summary.total, broken.exit_code), (0, None));
    assert!(!output(&w, broken.run, 0).is_empty(), "says why");
    let request = json!({ "path": w.path("app"), "tests": [] });
    assert_eq!(
        w.call("tests.run", request).unwrap_err().code,
        ErrorCode::NoTestFramework
    );
}
