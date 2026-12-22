//! Review a change through the public RPC without compiling or running the project.

mod common;
use common::*;
use serde_json::{Value, json};

const PATH: &str = "app/src/main/java/shop/app/Billing.java";
const BILLING: &str = r#"package shop.app;
interface Billing { int charge(int cost); }
class Cash implements Billing {
    public int charge(int cost) { return cost; }
    public int charge(String cost) { return 0; }
}
class Card implements Billing {
    public int charge(int cost) { return cost + 1; }
}
class Cart {
    Billing billing;
    int pay() { return discount(1) + billing.charge(3); }
    int discount(int n) { return n > 1 ? pay() : 1; }
}
"#;
const API: &str = r#"package shop.app;
@RestController @RequestMapping("/api")
class Api {
    Cart cart;
    @PostMapping("/cart") int check() { return cart.pay() + cart.pay(); }
    @PostMapping("/card") int card() { return new Card().charge(1); }
    @GetMapping("/string") int other() { return new Cash().charge("5"); }
    @GetMapping("/comment") int comment() { /* cart.pay(); */ return 0; }
    @GetMapping("/lambda") Runnable deferred() { return () -> cart.pay(); }
}
"#;
const TEST: &str = r#"package shop.app;
import org.junit.Test;
public class CartTest {
    Cart cart;
    @Test public void works() { cart.pay(); new Cash().charge(1); }
    @Test public void other() { new Card().charge(1); }
    public void testUnmarked() { new Cash().charge(4); }
}
"#;
fn world() -> World {
    World::with(&[
        (PATH, &BILLING.replace('\n', "\r\n")),
        ("app/src/main/java/shop/app/Api.java", API),
        ("app/src/test/java/shop/app/CartTest.java", TEST),
        (
            "app/src/test/java/org/junit/Test.java",
            "package org.junit; public @interface Test {}",
        ),
    ])
}

fn at(w: &World, snippet: &str) -> Value {
    w.at("java.callable", PATH, snippet)["location"].clone()
}

#[test]
fn through_an_interface_to_a_route_and_the_shortest_test_path() {
    let w = world();
    let spot = at(&w, "char|ge(int cost) { return cost;");
    let result = w.call("java.impact", spot).unwrap();
    assert_eq!(result["partial"], false, "{result}");
    assert_eq!(result["outdated"], false, "{result}");
    let paths = result["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 2, "{result}");
    assert_eq!(paths[0]["target"]["test"]["method"], "works");
    assert_eq!(paths[0]["target"]["test"]["className"], "shop.app.CartTest");
    assert_eq!(paths[0]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(
        paths[1]["target"],
        json!({"kind":"endpoint","method":"POST","url":"/api/cart"})
    );
    let chain: Vec<_> = paths[1]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["container"].as_str().unwrap(),
                step["title"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        chain,
        [
            ("shop.app.Api", "check()"),
            ("shop.app.Cart", "pay()"),
            ("shop.app.Cash", "charge(int cost)")
        ]
    );
}

#[test]
fn cycles_terminate_and_a_different_overload_has_its_own_routes() {
    let w = world();
    let result = w.call("java.impact", at(&w, "char|ge(String cost)")).unwrap();
    assert_eq!(result["paths"].as_array().unwrap().len(), 1, "{result}");
    assert_eq!(result["paths"][0]["target"]["url"], "/api/string");
    let result = w.call("java.impact", at(&w, "dis|count(int n)")).unwrap();
    assert_eq!(result["paths"].as_array().unwrap().len(), 2, "{result}");
    assert_eq!(result["partial"], false);
}

#[test]
fn outdated_names_and_files_outside_the_project_are_never_followed() {
    let w = world();
    let mut spot = at(&w, "int p|ay()");
    spot["title"] = json!("wrongName()");
    let result = w.call("java.impact", spot.clone()).unwrap();
    assert_eq!(result["paths"], json!([]));
    assert_eq!(result["outdated"], true);
    spot["path"] = json!(w.tmp.path().join("outside.java"));
    assert!(w.call("java.impact", spot).is_err());
}

#[test]
fn unresolvable_sources_are_skipped_and_disclosed() {
    let w = World::with(&[
        (PATH, BILLING),
        ("app/src/main/java/shop/app/Broken.java", "class Broken {"),
    ]);
    let result = w.call("java.impact", at(&w, "int p|ay()")).unwrap();
    assert_eq!(result["partial"], true, "{result}");
    assert_eq!(result["paths"], json!([]));
}

#[test]
fn limits_depth_and_reports_partial_results() {
    let methods: String = (1..=10)
        .map(|n| format!("void level{n}() {{ level{}(); }}\n", n - 1))
        .collect();
    let chain = format!(
        r#"@RestController class Chain {{
        void level0() {{}}
        {methods}
        @GetMapping("/near") void near() {{ level2(); }}
        @GetMapping("/far") void far() {{ level10(); }}
    }}"#
    );
    let w = World::with(&[(PATH, &chain)]);
    let result = w.call("java.impact", at(&w, "void lev|el0()")).unwrap();
    assert_eq!(result["partial"], true, "{result}");
    assert_eq!(result["paths"].as_array().unwrap().len(), 1);
    assert_eq!(result["paths"][0]["target"]["url"], "/near");
}

#[test]
fn review_joins_multiple_changed_methods_once_and_rejects_stale_text() {
    let w = world();
    w.call("activity.start", json!({"kind":"watch"})).unwrap();
    let changed = BILLING
        .replace("return cost;", "return cost + 2;")
        .replace("n > 1", "n > 2")
        .replace('\n', "\r\n");
    std::fs::write(w.path(PATH), &changed).unwrap();
    let state = w.call("activity.stop", json!({"session":1})).unwrap();
    // Refresh the index in the same order as an editor save or watcher.
    let mut w = w;
    let filename = w.path(PATH);
    w.wait(|e| matches!(e,sampan_host::Event::FilesChanged {paths,..} if paths.contains(&filename)));
    let args = json!({"session":1,"revision":state["revision"]});
    let result = w.call("activity.impact", args.clone()).unwrap();
    assert_eq!(result["outdated"], false);
    let paths = result["paths"].as_array().unwrap();
    assert_eq!(
        paths.iter().filter(|p| p["target"]["kind"] == "test").count(),
        1,
        "{result}"
    );
    assert_eq!(
        paths.iter().filter(|p| p["target"]["url"] == "/api/cart").count(),
        1
    );
    assert!(!paths.iter().any(|p| p["target"]["url"] == "/api/card"));
    std::fs::write(w.path(PATH), changed.replace("cost + 2", "cost + 3")).unwrap();
    assert_eq!(w.call("activity.impact", args).unwrap()["outdated"], true);
}
