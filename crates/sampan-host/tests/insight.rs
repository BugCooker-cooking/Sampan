//! What the editor shows around the cursor, and the hierarchies of types and
//! calls, asked for the way the app does.

mod common;

use common::*;
use serde_json::{Value, json};

const SHAPES: &str = "package shop.app;

import java.util.List;
import java.util.stream.Collectors;

/** Something with a size. */
interface Shape {
    /** How much room it takes. */
    double area(int scale, boolean rounded);
    default double twice() { return area(2, true); }
}

abstract class Round implements Shape {
    protected int radius;
    public abstract double area(int scale, boolean rounded);
}

class Circle extends Round {
    Circle(int radius) {
        this.radius = radius;
        radius++;
    }
    @Override
    public double area(int scale, boolean rounded) {
        if (radius == 0) return 0;
        return 3 * radius * radius * scale;
    }
}

class Plan {
    private final double sum = new Circle(1).area(3, false);
    double all(List<Shape> shapes) {
        Shape first = shapes.get(0);
        var names = shapes.stream()
            .map(s -> s.toString())
            .filter(s -> s.length() > 1)
            .collect(Collectors.toList());
        for (var name : names) name.trim();
        String.join(\",\", \"a\", \"b\");
        \"x\".replace('a', 'b');
        scaled(first, 2, null);
        return first.area(1, true) + new Circle(5).area(2, false) + first.twice();
    }
    static double scaled(Shape shape, int factor, String comment) { return shape.area(factor, false); }
    static double scaled(Shape shape) { return 1; }
}
";
const SHAPES_JAVA: &str = "app/src/main/java/shop/app/Shape.java";

fn world() -> World {
    World::with(&[(SHAPES_JAVA, SHAPES)])
}

/// The parts of the text that were found, with `=` behind those that write.
fn marked(found: &Value) -> Vec<String> {
    let units: Vec<u16> = SHAPES.encode_utf16().collect();
    let number = |v: &Value| v.as_u64().unwrap() as usize;
    let line = |at: usize| units[..at].iter().filter(|u| **u == u16::from(b'\n')).count() + 1;
    found
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            let (from, to) = (number(&o["from"]), number(&o["to"]));
            let text = String::from_utf16(&units[from..to]).unwrap();
            let sign = if o["isWrite"] == true { "=" } else { "" };
            format!("{}:{text}{sign}", line(from))
        })
        .collect()
}

#[test]
fn a_name_is_marked_everywhere_in_the_file() {
    let w = world();
    let of = |snippet: &str| marked(&w.at("java.occurrences", SHAPES_JAVA, snippet));
    assert_eq!(
        of("protected int rad|ius"),
        ["14:radius=", "20:radius=", "25:radius", "26:radius", "26:radius"],
        "the parameter with the same name is another variable"
    );
    assert_eq!(
        of("Circle(int rad|ius)"),
        ["19:radius=", "20:radius", "21:radius="]
    );
    assert_eq!(
        of("first.ar|ea(1"),
        ["9:area", "10:area", "42:area", "44:area"],
        "what overrides it is not the same method"
    );
    assert_eq!(of("ret|urn 0;"), ["25:return", "26:return"]);
    assert_eq!(of("import java.ut|il.List"), [] as [&str; 0]);
}

#[test]
fn a_call_says_what_it_takes() {
    let w = world();
    let found = w.at("java.signatures", SHAPES_JAVA, "scaled(first, |2");
    assert_eq!(found["current"], 1);
    let shown: Vec<_> = found["all"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["params"].clone(),
                s["isChosen"].clone(),
                s["isPossible"].clone(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                json!(["Shape shape", "int factor", "String comment"]),
                json!(true),
                json!(true)
            ),
            (json!(["Shape shape"]), json!(false), json!(false)),
        ]
    );
    assert!(w.at("java.signatures", SHAPES_JAVA, "Shape first |=").is_null());
    assert!(
        w.at("java.signatures", SHAPES_JAVA, "double all(List<Sh|ape>")
            .is_null()
    );

    // While it is being written: nothing between the parentheses yet.
    let ask = |marked: &str| {
        let offset = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        w.call(
            "java.signatures",
            json!({ "path": w.path(SHAPES_JAVA), "text": text, "offset": offset }),
        )
        .unwrap()
    };
    let begun = ask(&SHAPES.replace("scaled(first, 2, null)", "scaled(|)"));
    assert_eq!(begun["current"], 0);
    assert_eq!(begun["all"].as_array().unwrap().len(), 2);
    let second = ask(&SHAPES.replace("scaled(first, 2, null)", "scaled(first, |)"));
    assert_eq!(
        (&second["current"], &second["all"][0]["current"]),
        (&json!(1), &json!(1))
    );
    let wrong = ask(&SHAPES.replace("scaled(first, 2, null)", "scaled(\"no\", |)"));
    assert_eq!(wrong["all"][0]["isPossible"], false, "a text is not a shape");
}

#[test]
fn declarations_can_be_read_from_afar() {
    let w = world();
    let found = w.at("java.definition", SHAPES_JAVA, "first.ar|ea(1");
    assert_eq!(found[0]["title"], "area(int scale, boolean rounded)");
    let read = |snippet: &str, implementations: bool| {
        let text = std::fs::read_to_string(w.root.join(SHAPES_JAVA)).unwrap();
        let mark = snippet.find('|').unwrap();
        let offset = text.find(&snippet.replace('|', "")).unwrap() + mark;
        w.call(
            "java.excerpts",
            json!({ "path": w.path(SHAPES_JAVA), "text": text, "offset": offset, "implementations": implementations }),
        )
        .unwrap()
    };
    let one = read("first.ar|ea(1", false);
    assert_eq!(
        one[0]["text"],
        "/** How much room it takes. */\ndouble area(int scale, boolean rounded);"
    );
    assert_eq!(one[0]["firstLine"], 7);
    let both = read("first.ar|ea(1", true);
    let all: Vec<_> = both
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["location"]["container"].clone())
        .collect();
    assert_eq!(all, ["shop.app.Round", "shop.app.Circle"]);
    let local = read("return fir|st.area(1", false);
    assert_eq!(local[0]["text"], "Shape first = shapes.get(0);");
}

#[test]
fn a_method_leads_to_the_one_it_overrides() {
    let w = world();
    let titles = |snippet: &str| -> Vec<String> {
        let found = w.at("java.overridden", SHAPES_JAVA, snippet);
        let all = found.as_array().unwrap().iter();
        all.map(|l| {
            format!(
                "{} {}",
                l["container"].as_str().unwrap(),
                l["title"].as_str().unwrap()
            )
        })
        .collect()
    };
    assert_eq!(
        titles("return 3 * rad|ius"),
        ["shop.app.Round area(int scale, boolean rounded)"]
    );
    assert_eq!(
        titles("public abstract double ar|ea"),
        ["shop.app.Shape area(int scale, boolean rounded)"]
    );
    assert_eq!(titles("protected int rad|ius"), ["shop.app Shape"]);
    assert_eq!(titles("double all(List<Shape> sha|pes"), [] as [&str; 0]);
}

#[test]
fn hints_name_arguments_and_types() {
    let w = world();
    let found = w.at("java.hints", SHAPES_JAVA, "|package");
    let lines: Vec<&str> = SHAPES.lines().collect();
    let shown: Vec<(String, String)> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            let offset = h["offset"].as_u64().unwrap() as usize;
            let line = SHAPES[..offset].matches('\n').count();
            let start: usize = lines[..line].iter().map(|l| l.len() + 1).sum();
            let rest = &lines[line][offset - start..];
            (
                h["text"].as_str().unwrap().to_owned(),
                rest.chars().take(6).collect(),
            )
        })
        .collect();
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    for expected in [
        pair("scale:", "2, tru"),
        pair("rounded:", "true);"),
        pair("factor:", "2, nul"),
        pair("comment:", "null);"),
        pair("radius:", "5).are"),
    ] {
        assert!(shown.contains(&expected), "{expected:?} in {shown:?}");
    }
    if w.has_jdk() {
        assert!(shown.contains(&pair(": List<String>", " = sha")), "{shown:?}");
        assert!(shown.contains(&pair(": String", " : nam")), "{shown:?}");
        assert!(shown.contains(&pair("Stream<Shape>", "")), "{shown:?}");
        assert!(shown.contains(&pair("Stream<String>", "")), "{shown:?}");
    }
    let names: Vec<_> = shown.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(
        names.iter().filter(|n| **n == "Stream<String>").count(),
        1,
        "the same type is not said twice: {shown:?}"
    );
}

/// The names of a tree, with those below in parentheses.
fn tree(nodes: &Value) -> String {
    let all = nodes.as_array().unwrap().iter().map(|n| {
        let below = tree(&n["children"]);
        let name = n["item"]["name"].as_str().unwrap().to_owned();
        if below.is_empty() {
            name
        } else {
            format!("{name}({below})")
        }
    });
    all.collect::<Vec<_>>().join(" ")
}

#[test]
fn types_know_their_family() {
    let w = world();
    let of = |snippet: &str| w.at("java.family", SHAPES_JAVA, snippet);
    let shape = of("interface Sha|pe");
    assert_eq!(
        (tree(&shape["above"]), tree(&shape["below"])),
        (String::new(), "Round(Circle)".into())
    );
    assert_eq!(shape["own"]["item"]["kind"], "interface");
    let circle = of("new Cir|cle(5)");
    assert_eq!(
        (tree(&circle["above"]), tree(&circle["below"])),
        ("Round(Shape)".into(), String::new())
    );
    let around = of("radius++|");
    assert_eq!(
        around["own"]["item"]["name"], "Circle",
        "the class around the cursor"
    );
    let same = w
        .call("java.familyOf", circle["own"]["location"].clone())
        .unwrap();
    assert_eq!(same["own"]["item"]["name"], "Circle");
    if w.has_jdk() {
        let list = of("java.util.Li|st");
        assert!(
            tree(&list["above"]).contains("Collection(Iterable)"),
            "{}",
            tree(&list["above"])
        );
    }
}

/// `who: the lines of the calls`
fn calls(found: &Value) -> Vec<String> {
    let all = found.as_array().unwrap().iter();
    all.map(|c| {
        let lines: Vec<String> = c["sites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["span"]["line"].as_u64().unwrap() + 1).to_string())
            .collect();
        let container = c["location"]["container"].as_str().unwrap();
        let owner = container.rsplit('.').next().unwrap();
        format!(
            "{owner}.{}: {}",
            c["item"]["name"].as_str().unwrap(),
            lines.join(" ")
        )
    })
    .collect()
}

#[test]
fn calls_are_followed_both_ways() {
    let w = world();
    let place = |snippet: &str| w.at("java.definition", SHAPES_JAVA, snippet)[0].clone();
    let callers = w
        .call("java.callers", place("double ar|ea(int scale, boolean rounded);"))
        .unwrap();
    assert_eq!(
        calls(&callers),
        [
            "Plan.sum: 31",
            "Plan.all(List<Shape> shapes): 42 42",
            "Plan.scaled(Shape shape, int factor, String comment): 44",
            "Shape.twice(): 10",
        ],
        "calls of what overrides it count as well"
    );
    let callees = w.call("java.callees", place("double al|l(List")).unwrap();
    let found = calls(&callees);
    for expected in [
        "Plan.scaled(Shape shape, int factor, String comment): 41",
        "Shape.area(int scale, boolean rounded): 42",
        "Circle.area(int scale, boolean rounded): 42",
        "Circle.Circle(int radius): 42",
        "Shape.twice(): 42",
    ] {
        assert!(found.iter().any(|f| f == expected), "{expected} in {found:?}");
    }
    let begins = |snippet: &str| w.at("java.callable", SHAPES_JAVA, snippet)["item"]["name"].clone();
    assert_eq!(begins("first.twi|ce()"), "twice()");
    assert_eq!(
        begins("Shape fir|st ="),
        "all(List<Shape> shapes)",
        "the method around the cursor"
    );
    let outside = w.call("java.callers", json!({ "path": "/etc/hosts", "libraryType": null, "span": { "line": 0, "column": 0, "endColumn": 0 } }));
    assert!(outside.is_err(), "files outside of the project are not read");
}
