//! Loads a project and measures how much of its code is understood.
//! `cargo run --release -p sampan-host --example inspect <project> [--unresolved | --graph]`
use rayon::prelude::*;
use sampan_host::nav::Document;
use sampan_host::{Dirs, Event, Host};
use sampan_java::syntax::{children, text_of};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tmp = std::env::temp_dir().join("sampan-inspect");
    let host = Host::new(
        Dirs {
            data: tmp.join("data"),
            cache: tmp.join("cache"),
        },
        |_: Event| {},
    );
    let start = Instant::now();
    let project = host.open_project(&args[0]).expect("the project opens");
    while project.status().loading {
        std::thread::sleep(Duration::from_millis(5));
    }
    let s = project.status();
    println!(
        "{}: {} files, {} Java, {} types, {} library types, {} modules, {} missing, JDK {} — ready in {:.0?} (files {} ms, Maven {} ms, libraries {} ms)",
        s.name,
        s.files,
        s.java_files,
        s.types,
        s.library_types,
        s.modules,
        s.missing.len(),
        s.jdk.map(|j| j.version).unwrap_or_default(),
        start.elapsed(),
        s.timings[0],
        s.timings[1],
        s.timings[2]
    );

    if args.iter().any(|a| a == "--graph") {
        let start = Instant::now();
        let graph = project.class_graph();
        let first = start.elapsed();
        let start = Instant::now();
        let again = project.class_graph();
        let warmed = start.elapsed();
        assert!(std::sync::Arc::ptr_eq(&again, &graph));
        println!(
            "  class graph: {} nodes, {} edges, {} skipped files in {first:.1?}, cached in {warmed:.1?}",
            graph.nodes.len(),
            graph.edges.len(),
            graph.skipped_files
        );
        return;
    }

    let snapshot = project.snapshot();
    let files: Vec<_> = snapshot.index.java_files().map(|(p, _)| p.clone()).collect();
    let start = Instant::now();
    let results: Vec<_> = files
        .par_iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let document = Document::new(&snapshot, path, text, false);
            let analysis = document.analysis();
            let (mut calls, mut solved) = (0, 0);
            let mut open = Vec::new();
            let mut stack = vec![document.tree.root_node()];
            while let Some(node) = stack.pop() {
                if node.kind() == "method_invocation" {
                    calls += 1;
                    if analysis.call(node).is_some() {
                        solved += 1;
                    } else if let Some(name) = node.child_by_field_name("name") {
                        let of = node
                            .child_by_field_name("object")
                            .map(|o| analysis.infer(o).display())
                            .unwrap_or("(own)".into());
                        open.push((
                            format!("{of} . {}", text_of(name, &document.text)),
                            format!("{}:{}", path.display(), node.start_position().row + 1),
                        ));
                    }
                }
                stack.extend(children(node));
            }
            (calls, solved, open)
        })
        .collect();
    let calls: usize = results.iter().map(|r| r.0).sum();
    let solved: usize = results.iter().map(|r| r.1).sum();
    println!(
        "  method calls resolved: {solved} of {calls} = {:.2}% in {:.0?}",
        100.0 * solved as f64 / calls.max(1) as f64,
        start.elapsed()
    );
    if args.iter().any(|a| a == "--unresolved") {
        let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (what, place) in results.into_iter().flat_map(|r| r.2) {
            grouped.entry(what).or_default().push(place);
        }
        let mut grouped: Vec<_> = grouped.into_iter().collect();
        grouped.sort_by_key(|(_, places)| std::cmp::Reverse(places.len()));
        for (what, places) in grouped.iter().take(45) {
            println!(
                "  {:>5}  {what}   {}",
                places.len(),
                places[0].replace(&args[0], "")
            );
        }
    }
}
