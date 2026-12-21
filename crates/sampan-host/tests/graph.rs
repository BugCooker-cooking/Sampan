mod common;
use common::{MAIN_JAVA, World};
use serde_json::json;

#[test]
fn graph_points_to_the_real_caller_and_updates_after_saving() {
    let w = World::with(&[
        (
            "app/src/main/java/shop/app/Customer.java",
            "package shop.app; class Customer extends Other { String note = \"Price\"; }",
        ),
        (
            "app/src/main/java/shop/app/Fake.java",
            "package shop.app; import shop.core.Price; class Fake { /* Price */ }",
        ),
    ]);
    let graph = w.call("project.graph", json!({})).unwrap();
    let nodes = graph["nodes"].as_array().unwrap();
    let at = |name: &str| nodes.iter().position(|n| n["name"] == name).unwrap();
    let edges = graph["edges"].as_array().unwrap();
    let has = |a: &str, b: &str, k: &str| {
        edges
            .iter()
            .find(|edge| edge["from"] == at(a) && edge["to"] == at(b) && edge["kind"] == k)
    };
    assert!(has("Customer", "Other", "extends").is_some(), "{graph}");
    assert!(has("Main", "Greeter", "implements").is_some(), "{graph}");
    assert_eq!(has("Main", "Price", "calls").unwrap()["sites"][0]["line"], 8);
    assert!(has("Fake", "Price", "uses").is_none());
    assert!(has("Customer", "Price", "uses").is_none());
    assert_eq!(graph, w.call("project.graph", json!({})).unwrap());
    w.call(
        "fs.write",
        json!({"path":w.path(MAIN_JAVA),"text":"package shop.app; class Main {}","encoding":"UTF-8"}),
    )
    .unwrap();
    let next = w.call("project.graph", json!({})).unwrap();
    assert!(
        next["edges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["from"] != at("Main"))
    );
}
