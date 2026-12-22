//! Debugs programs of a small project through the interface the app uses.

mod common;

use common::*;
use sampan_host::{ErrorCode, Event, Host};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

const CART_JAVA: &str = "app/src/main/java/shop/app/Cart.java";
const CART: &str = r#"package shop.app;

import static java.lang.Math.max;

import java.util.ArrayList;
import java.util.List;
import shop.core.Price;

public class Cart {
    private final List<Price> prices = new ArrayList<>();
    private int limit = 100;

    int total(int discount) {
        int sum = 0;
        for (Price price : prices) {
            sum += price.cents();
        }
        return max(sum - discount, 0);
    }

    public static void main(String[] args) throws Exception {
        Cart cart = new Cart();
        cart.prices.add(new Price(30));
        cart.prices.add(new Price(12));
        cart.prices.forEach(p -> System.out.println("price " + p.cents()));
        System.out.println("total " + cart.total(2));
        while (args.length > 0 && cart.limit > 0) {
            Thread.sleep(20);
            cart.tick();
        }
    }

    void tick() {
        int before = limit;
        limit = before;
    }
}
"#;

fn line_of(text: &str, part: &str) -> u64 {
    let at = text.find(part).unwrap_or_else(|| panic!("{part} is in the text"));
    text[..at].matches('\n').count() as u64
}

struct Debugged {
    w: World,
    run: u64,
    /// The stop, thread and frame that questions are about.
    at: Value,
}

impl World {
    fn toggle(&self, path: &str, line: u64) -> Value {
        let at = json!({ "path": self.path(path), "libraryType": null, "line": line });
        self.call("debug.toggle", at).unwrap()
    }

    fn breakpoints(&self) -> Vec<Value> {
        let settings = self.call("debug.settings", json!({})).unwrap();
        settings["breakpoints"].as_array().unwrap().clone()
    }

    fn change_breakpoint(&self, mut breakpoint: Value, field: &str, value: Value) {
        breakpoint[field] = value;
        self.call("debug.change", json!({ "breakpoint": breakpoint }))
            .unwrap();
    }

    fn debug(self, main: &str) -> Debugged {
        let run = self.call("run.java", json!({ "mainClass": main, "debug": true }));
        Debugged {
            run: run.unwrap()["id"].as_u64().unwrap(),
            w: self,
            at: Value::Null,
        }
    }
}

impl Debugged {
    /// Waits until the program has stopped somewhere else than before.
    fn stop(&mut self) -> Value {
        let run = self.run as u32;
        let last = self.at["stop"].as_u64().unwrap_or(0) as u32;
        let event = self.w.wait(|e| match e {
            Event::Debug { state } if state.run == run => {
                let stopped = state.status.stop.as_ref().is_some_and(|s| s.id != last);
                stopped || state.status.ended
            }
            _ => false,
        });
        let Event::Debug { state } = event else {
            unreachable!()
        };
        let stop = serde_json::to_value(&state.status.stop).unwrap();
        self.at = json!({ "stop": stop["id"], "thread": stop["thread"], "frame": 0 });
        stop
    }

    fn call(&self, method: &str, params: Value) -> sampan_host::Result<Value> {
        let mut all = self.at.as_object().cloned().unwrap_or_default();
        all.extend(params.as_object().unwrap().clone());
        all.insert("run".into(), self.run.into());
        self.w.call(method, Value::Object(all))
    }

    fn frames(&self) -> Vec<Value> {
        let frames = self.call("debug.frames", json!({ "from": 0, "count": 50 }));
        frames.unwrap()["frames"].as_array().unwrap().clone()
    }

    /// Method and line of the innermost call.
    fn place(&self) -> (String, u64) {
        let frame = &self.frames()[0];
        (
            frame["method"].as_str().unwrap().to_owned(),
            frame["line"].as_u64().unwrap(),
        )
    }

    /// The text of a value, or why there is none.
    fn eval(&self, text: &str) -> String {
        let value = self.call("debug.evaluate", json!({ "text": text })).unwrap();
        match value["trouble"].as_object() {
            Some(t) => format!("{}: {}", t["code"].as_str().unwrap(), t["what"].as_str().unwrap()),
            None => value["text"].as_str().unwrap().to_owned(),
        }
    }

    fn step(&mut self, kind: &str) -> (String, u64) {
        self.call("debug.step", json!({ "step": kind })).unwrap();
        self.stop();
        self.place()
    }

    fn resume(&self) {
        self.call("debug.resume", json!({})).unwrap();
    }

    fn output(&self) -> String {
        let output = self.w.call("run.output", json!({ "run": self.run })).unwrap();
        output["text"].as_str().unwrap().to_owned()
    }

    fn wait_for_exit(&mut self) -> Option<i32> {
        let run = self.run as u32;
        let is_over = |e: &Event| matches!(e, Event::RunChanged { run: r } if r.id == run && format!("{:?}", r.state) == "Exited");
        let Event::RunChanged { run } = self.w.wait(is_over) else {
            unreachable!()
        };
        run.exit_code
    }
}

#[test]
fn shows_a_stopped_program_in_its_source() {
    let w = World::with(&[(CART_JAVA, CART)]);
    if !w.has_jdk() {
        return;
    }
    let line = |part| line_of(CART, part);
    // There is nothing to stop at in the empty line, so the next one is taken.
    let set = w.toggle(CART_JAVA, line("return max"));
    assert_eq!(
        (&set["line"], &set["kind"], &set["code"]),
        (
            &json!(line("return max")),
            &json!("line"),
            &json!("return max(sum - discount, 0);")
        )
    );
    let refused = json!({ "path": w.path(CART_JAVA), "libraryType": null, "line": 5 });
    assert_eq!(
        w.call("debug.toggle", refused).unwrap_err().code,
        ErrorCode::NoCode
    );

    let mut d = w.debug("shop.app.Cart");
    let stop = d.stop();
    assert_eq!(
        stop["reason"],
        json!({ "kind": "breakpoint", "id": set["id"], "trouble": null })
    );
    let frames = d.frames();
    let names: Vec<_> = frames
        .iter()
        .map(|f| format!("{}.{}.{}", f["package"], f["className"], f["method"]).replace('"', ""))
        .collect();
    assert_eq!(names, ["shop.app.Cart.total", "shop.app.Cart.main"]);
    assert_eq!(frames[1]["line"], line("cart.total(2)"));
    assert!(frames.iter().all(|f| f["own"] == true));
    let place = d.call("debug.locate", json!({ "frame": 0 })).unwrap();
    assert_eq!(place["path"], d.w.path(CART_JAVA));
    assert_eq!(place["span"]["line"], line("return max"));

    let variables = d.call("debug.variables", json!({})).unwrap();
    let seen: Vec<_> = variables
        .as_array()
        .unwrap()
        .iter()
        .map(|v| format!("{}={}", v["name"], v["text"]).replace('"', ""))
        .collect();
    assert_eq!(seen[1..], ["discount=2", "sum=42"], "{variables}");

    // What only the source can tell: imports, types in other modules, generics.
    assert_eq!(d.eval("max(sum, Price.LIMIT)"), "42");
    assert_eq!(d.eval("new Price(7).cents() + limit"), "107");
    assert_eq!(d.eval("prices.stream().mapToInt(p -> p.cents()).sum()"), "42");
    assert_eq!(
        d.eval("prices.forEach(p -> System.out.println(\"seen \" + p.cents()))"),
        "null"
    );
    assert_eq!(
        d.eval("int n = 0; for (Price p : prices) { n += p.cents() * discount; } return n;"),
        "84"
    );
    assert_eq!(d.eval("summe"), "unknownName: summe");
    let complaint = d.eval("prices.stream().map(p -> p.euros())");
    assert!(
        complaint.starts_with("compiler: ") && complaint.contains("euros"),
        "{complaint}"
    );

    let refused = d.call(
        "debug.assign",
        json!({ "inside": null, "name": "sum", "text": "true" }),
    );
    assert_eq!(refused.unwrap()["code"], "mismatch");
    let done = d.call(
        "debug.assign",
        json!({ "inside": null, "name": "sum", "text": "discount * 4" }),
    );
    assert_eq!((done.unwrap(), d.eval("sum")), (Value::Null, "8".to_owned()));

    let hover = |part: &str, skip: usize| {
        let offset = CART.find(part).unwrap() + skip;
        let cursor =
            json!({ "path": d.w.path(CART_JAVA), "libraryType": null, "text": CART, "offset": offset });
        let found = d.call("debug.hover", cursor).unwrap();
        (found["expression"].clone(), found["value"]["text"].clone())
    };
    assert_eq!(hover("sum - discount", 1), (json!("sum"), json!("8")));
    assert_eq!(hover("limit = 100", 1), (json!("limit"), json!("100")));
    assert_eq!(
        hover("cart.total", 1).0,
        Value::Null,
        "a variable of another method"
    );
    assert_eq!(hover("max(sum", 1).0, Value::Null, "a method");

    let values = d.call("debug.inline", json!({})).unwrap();
    let seen: Vec<_> = values
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["line"].as_u64().unwrap(), v["name"].as_str().unwrap()))
        .collect();
    let expected = [
        ("int total", "discount"),
        ("int sum", "sum"),
        ("for (Price", "prices"),
        ("sum += ", "sum"),
        ("return max", "sum"),
        ("return max", "discount"),
    ];
    assert_eq!(seen, expected.map(|(part, name)| (line(part), name)), "{values}");

    assert_eq!(d.step("out"), ("main".to_owned(), line("cart.total(2)")));
    let old = std::mem::replace(&mut d.at["stop"], json!(1));
    let gone = d.call("debug.evaluate", json!({ "text": "cart" })).unwrap_err();
    assert_eq!(gone.code, ErrorCode::Gone, "a question about an earlier stop");
    for method in ["debug.frames", "debug.locate", "debug.inline"] {
        // Even an empty page has to reject the old stop before reading the VM.
        let late = d.call(method, json!({"frame": 500, "from": 500, "count": 1}));
        assert_eq!(late.unwrap_err().code, ErrorCode::Gone, "{method}");
    }
    d.at["stop"] = old;
    d.resume();
    assert_eq!(d.wait_for_exit(), Some(0));
    assert_eq!(
        d.output().replace("\r\n", "\n"),
        "price 30\nprice 12\nseen 30\nseen 12\ntotal 6\n"
    );
    assert_eq!(
        d.call("debug.threads", json!({})).unwrap_err().code,
        ErrorCode::Gone
    );
}

#[test]
fn conditions_logs_and_lambdas() {
    let w = World::with(&[(CART_JAVA, CART)]);
    if !w.has_jdk() {
        return;
    }
    let line = |part| line_of(CART, part);
    let in_lambda = w.toggle(CART_JAVA, line("cart.prices.forEach"));
    assert_eq!(in_lambda["lambdas"], true);
    w.change_breakpoint(in_lambda.clone(), "scope", json!("lambdas"));
    let mut changed = in_lambda;
    changed["scope"] = json!("lambdas");
    w.change_breakpoint(changed, "condition", json!("p.cents() < 20"));

    let in_loop = w.toggle(CART_JAVA, line("sum += "));
    assert_eq!(in_loop["lambdas"], false);
    let mut changed = in_loop.clone();
    changed["halt"] = json!("nothing");
    w.change_breakpoint(changed, "log", json!("\"adding \" + price.cents()"));
    w.call("debug.configure", json!({ "watches": ["cart"] })).unwrap();

    let mut d = w.debug("shop.app.Cart");
    d.stop();
    assert_eq!(d.place(), ("main".to_owned(), line("cart.prices.forEach")));
    let frame = &d.frames()[0];
    assert_eq!((&frame["lambda"], &frame["own"]), (&json!(true), &json!(true)));
    assert_eq!(d.eval("p.cents()"), "12");
    assert!(
        d.frames().iter().any(|f| f["own"] == false),
        "the lambda is called by a library"
    );

    // Without the first one, only the messages are left.
    d.call(
        "debug.runTo",
        json!({ "path": d.w.path(CART_JAVA), "libraryType": null, "line": line("while (") }),
    )
    .unwrap();
    assert_eq!(d.stop()["reason"]["kind"], "cursor");
    // The pipe can still be delivering program output. Check every logpoint
    // as a complete console line, including the location and ANSI reset.
    let output = d.output();
    let lines: Vec<_> = output.lines().filter(|s| s.contains("Cart:")).collect();
    let location = format!("\u{1b}[36mCart:{}\u{1b}[0m", line("sum += ") + 1);
    let messages = [format!("{location} adding 30"), format!("{location} adding 12")];
    assert_eq!(lines, messages, "{output}");
    d.call("run.stop", json!({})).unwrap();
    d.wait_for_exit();
}

#[test]
fn completes_expressions_where_they_will_be_evaluated() {
    let w = World::with(&[(CART_JAVA, CART)]);
    let complete = |part: &str, lambda: bool, text: &str| -> Vec<(String, String)> {
        let at = json!({
            "path": w.path(CART_JAVA), "libraryType": null, "line": line_of(CART, part),
            "lambda": lambda, "text": text, "offset": text.len(),
        });
        let found = w.call("debug.complete", at).unwrap();
        let word = text.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        assert_eq!(found["from"], text.len() - word.len());
        let items = found["items"].as_array().unwrap();
        let text_of = |v: &Value| v.as_str().unwrap().to_owned();
        items
            .iter()
            .map(|i| (text_of(&i["label"]), text_of(&i["insert"])))
            .collect()
    };
    let first = |part, lambda, text| complete(part, lambda, text).into_iter().next().unwrap();
    let same = |label: &str| (label.to_owned(), label.to_owned());
    assert_eq!(first("return max", false, "su"), same("sum"));
    assert_eq!(first("return max", false, "limit > 3 && disc"), same("discount"));
    assert_eq!(first("sum += ", false, "price.ce").1, "cents()");
    // The parameter of a lambda is only known inside of it.
    assert_eq!(first("cart.prices.forEach", true, "p.ce").1, "cents()");
    assert!(complete("cart.prices.forEach", false, "p.ce").is_empty());
    // Nothing can be imported here, and there are no statements.
    assert_eq!(
        first("return max", false, "null instanceof Greet").1,
        "shop.core.Greeter"
    );
    assert!(
        !complete("return max", false, "re")
            .iter()
            .any(|(l, _)| l == "return")
    );
}

#[test]
fn breakpoints_stay_with_their_code() {
    let mut w = World::with(&[(CART_JAVA, CART)]);
    let line = |part| line_of(CART, part);
    let path = w.path(CART_JAVA);
    let first = w.toggle(CART_JAVA, line("int sum"));
    w.toggle(CART_JAVA, line("limit = before"));
    let field = w.toggle(CART_JAVA, line("private int limit"));
    assert_eq!(field["kind"], "field");
    assert_eq!(w.toggle(CART_JAVA, line("void tick"))["kind"], "method");
    let lines = |w: &World| -> Vec<u64> {
        w.breakpoints()
            .iter()
            .map(|b| b["line"].as_u64().unwrap())
            .collect()
    };
    let before = lines(&w);

    // Saved by the editor, which knows best where they are.
    let version = w.call("fs.read", json!({ "path": path })).unwrap()["version"].clone();
    let text = CART.replace("int sum = 0;", "// Counts.\n        int sum = 0;");
    let moved: Vec<_> = w
        .breakpoints()
        .iter()
        .filter(|b| b["kind"] != "field")
        .map(|b| {
            let old = b["line"].as_u64().unwrap();
            json!([b["id"], old + u64::from(old >= line("int sum"))])
        })
        .collect();
    let save =
        json!({ "path": path, "text": text, "encoding": "UTF-8", "expected": version, "breakpoints": moved });
    w.call("fs.write", save).unwrap();
    let after = lines(&w);
    assert_eq!(
        after,
        [before[0] + 1, before[1] + 1, before[3] + 1],
        "the field was not mentioned"
    );

    // Changed by another program.
    w.edit(
        CART_JAVA,
        "public class Cart",
        "/** A cart. */\npublic class Cart",
    );
    w.wait(|e| matches!(e, Event::Breakpoints { .. }));
    while lines(&w) == after {
        w.wait(|e| matches!(e, Event::Breakpoints { .. }));
    }
    assert_eq!(lines(&w), [before[0] + 2, before[1] + 2, before[3] + 2]);

    // Changed while nobody was looking.
    let dirs = sampan_host::Dirs {
        data: w.tmp.path().join("data"),
        cache: w.tmp.path().join("cache"),
    };
    w.call("project.close", json!({})).unwrap();
    w.edit(CART_JAVA, "/** A cart. */\n", "");
    let (send, events) = std::sync::mpsc::channel();
    w.host = Host::new(dirs, move |e| drop(send.send(e)));
    w.events = events;
    let opened = w.host.call("project.open", &json!({ "path": w.root })).unwrap();
    w.id = opened["id"].as_u64().unwrap() as u32;
    w.wait(|e| matches!(e, Event::ProjectStatus { status } if !status.loading));
    assert_eq!(lines(&w), after);

    // A folder with a new name takes them along, and the same line twice
    // removes what it has set.
    let (from, to) = (
        w.path("app/src/main/java/shop/app"),
        w.path("app/src/main/java/shop/cart"),
    );
    w.call("fs.rename", json!({ "path": from, "to": to })).unwrap();
    let moved = "app/src/main/java/shop/cart/Cart.java";
    assert!(w.breakpoints().iter().all(|b| b["path"] == w.path(moved)));
    assert_eq!(w.toggle(moved, after[0]), Value::Null);
    assert!(!w.breakpoints().iter().any(|b| b["id"] == first["id"]));
    w.call("fs.delete", json!({ "path": w.path(moved) })).unwrap();
    assert!(w.breakpoints().is_empty());
}

#[test]
fn code_is_replaced_while_the_program_runs() {
    let w = World::with(&[(CART_JAVA, CART)]);
    if !w.has_jdk() {
        return;
    }
    let config =
        json!({ "name": "Cart", "kind": "application", "mainClass": "shop.app.Cart", "args": "wait" });
    w.call("run.configure", json!({ "list": [config], "selected": null }))
        .unwrap();
    w.toggle(CART_JAVA, line_of(CART, "limit = before"));
    let mut d = w.debug("shop.app.Cart");
    d.stop();
    let old_line = line_of(CART, "limit = before");
    assert_eq!(d.place(), ("tick".to_owned(), old_line));

    // The program is still the old one, but it is shown in the new file.
    let path = d.w.path(CART_JAVA);
    let write = |d: &Debugged, text: &str| {
        let save = json!({ "path": path, "text": text, "encoding": "UTF-8", "expected": null });
        d.w.call("fs.write", save).unwrap();
    };
    let new = CART
        .replace("public class Cart", "// One line more.\npublic class Cart")
        .replace("limit = before;", "limit = before - 7;");
    write(&d, &new);
    assert_eq!(d.place(), ("tick".to_owned(), old_line + 1));
    assert_eq!(d.step("out").0, "main");
    d.resume();
    d.stop();
    assert_eq!(d.place(), ("tick".to_owned(), old_line + 1));
    assert_eq!(d.eval("limit"), "100");

    let swap = d.call("debug.swap", json!({})).unwrap();
    assert_eq!(swap, json!({ "classes": 1, "refusal": null }));
    assert_eq!(d.frames()[0]["obsolete"], true, "the old method is still running");
    d.resume();
    d.stop();
    assert_eq!(d.place(), ("tick".to_owned(), old_line + 1));
    d.resume();
    d.stop();
    assert_eq!(d.eval("limit"), "93");

    write(&d, &new.replace("void tick()", "void tock() {}\n    void tick()"));
    let swap = d.call("debug.swap", json!({})).unwrap();
    assert_eq!(swap, json!({ "classes": 0, "refusal": "methods" }));
    let state = d.call("debug.state", json!({})).unwrap();
    assert_eq!(state["outdated"], 1);
    write(&d, &new.replace("limit = before", "limit = befor"));
    let failed = d.call("debug.swap", json!({})).unwrap_err();
    assert_eq!(failed.code, ErrorCode::BuildFailed);

    // It is stopped, but it can be ended nevertheless.
    d.call("run.stop", json!({})).unwrap();
    assert_ne!(d.wait_for_exit(), Some(0));
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn programs_that_run_already() {
    let w = World::with(&[(CART_JAVA, CART)]);
    if !w.has_jdk() {
        return;
    }
    assert_eq!(w.build()["ok"], true);
    let status = w.call("project.status", json!({})).unwrap();
    let home = PathBuf::from(status["jdk"]["home"].as_str().unwrap());
    let built = std::fs::read_dir(w.tmp.path().join("cache/build")).unwrap();
    let classes: Vec<_> = built
        .flatten()
        .flat_map(|p| std::fs::read_dir(p.path()).into_iter().flatten().flatten())
        .map(|module| module.path().join("classes"))
        .filter(|c| c.is_dir())
        .collect();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(home.join("bin/java"))
        .arg(format!(
            "-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:{port}"
        ))
        .arg("-cp")
        .arg(std::env::join_paths(classes).unwrap())
        .args(["shop.app.Cart", "wait"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _child = Killed(child);

    w.toggle(CART_JAVA, line_of(CART, "limit = before"));
    let run = loop {
        match w.call("debug.attach", json!({ "address": format!("127.0.0.1:{port}") })) {
            Ok(run) => break run,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    };
    assert_eq!((&run["debug"], &run["pid"]), (&json!(true), &Value::Null));
    let mut d = Debugged {
        run: run["id"].as_u64().unwrap(),
        w,
        at: Value::Null,
    };
    d.stop();
    assert_eq!(d.place().0, "tick");
    assert_eq!(d.eval("prices.stream().filter(p -> p.cents() > 20).count()"), "1");
    let remembered = d.w.call("debug.settings", json!({})).unwrap();
    assert_eq!(remembered["remote"], format!("127.0.0.1:{port}"));

    // The program loses its debugger and goes on.
    d.call("run.stop", json!({})).unwrap();
    d.wait_for_exit();
    let wrong = d.w.call("debug.attach", json!({ "address": "127.0.0.1:1" }));
    assert_eq!(wrong.unwrap_err().code, ErrorCode::Io);
}
