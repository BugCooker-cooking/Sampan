//! Builds a project and checks every resolved method call against the bytecode
//! javac produced for it.
//! `cargo run --release -p sampan-host --example verify <project> [--tests]`
use rayon::prelude::*;
use sampan_host::compile::{Goal, Part};
use sampan_host::nav::Document;
use sampan_host::{Dirs, Event, Host};
use sampan_java::decl::TypeRef;
use sampan_java::syntax::{children, text_of};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

/// `(Ljava/lang/Long;[I)V` to `["Long", "int[]"]`.
fn params(descriptor: &str) -> Vec<String> {
    let mut out = Vec::new();
    let inner = descriptor.trim_start_matches('(').split(')').next().unwrap_or("");
    let (mut dims, mut chars) = (0, inner.chars().peekable());
    while let Some(c) = chars.next() {
        let name = match c {
            '[' => {
                dims += 1;
                continue;
            }
            'L' => {
                let full: String = chars.by_ref().take_while(|c| *c != ';').collect();
                full.rsplit(['/', '$']).next().unwrap_or("").to_owned()
            }
            'I' => "int".into(),
            'J' => "long".into(),
            'Z' => "boolean".into(),
            'D' => "double".into(),
            'F' => "float".into(),
            'C' => "char".into(),
            'B' => "byte".into(),
            _ => "short".into(),
        };
        out.push(name + &"[]".repeat(std::mem::take(&mut dims)));
    }
    out
}

fn main() {
    let root = std::env::args().nth(1).expect("a project");
    let tests = std::env::args().any(|a| a == "--tests");
    let goal = if tests { Goal::Project } else { Goal::Main };
    let tmp = std::env::temp_dir().join("sampan-verify");
    let _ = std::fs::remove_dir_all(&tmp);
    let host = Host::new(
        Dirs {
            data: tmp.join("data"),
            cache: tmp.join("cache"),
        },
        |_: Event| {},
    );
    let project = host.open_project(&root).unwrap();
    while project.status().loading {
        std::thread::sleep(Duration::from_millis(5));
    }
    let report = project.build(goal.clone()).unwrap();
    println!(
        "full build: ok {}, {} sources in {} ms, {} problems",
        report.ok,
        report.compiled,
        report.millis,
        report.problems.len()
    );
    for p in report.problems.iter().take(5) {
        println!(
            "  {}:{} {}",
            p.path,
            p.span.line + 1,
            p.message.lines().next().unwrap_or("")
        );
    }
    let start = Instant::now();
    let again = project.build(goal).unwrap();
    println!(
        "nothing changed: {} sources in {:.0?}",
        again.compiled,
        start.elapsed()
    );
    if !report.ok {
        return;
    }

    // What the compiler decided, by source file name.
    let snapshot = project.snapshot();
    let jdk = snapshot.jdk.clone().unwrap();
    let mut refs: HashMap<PathBuf, HashSet<(String, Vec<String>)>> = HashMap::new();
    let mut classes = 0;
    let modules = snapshot.reactor.modules.iter().filter(|m| m.packaging != "pom");
    let parts = modules.flat_map(|m| [(m, Part::Main), (m, Part::Tests)]);
    for (m, part) in parts.filter(|(_, part)| tests || *part == Part::Main) {
        let dir = project.builder.lock().classes_dir(m, part);
        let roots = match part {
            Part::Main => &m.sources,
            Part::Tests => &m.test_sources,
        };
        let mut files = Vec::new();
        let mut stack = vec![dir.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    stack.push(e.path())
                } else if e.path().extension().is_some_and(|x| x == "class") {
                    files.push(e.path())
                }
            }
        }
        classes += files.len();
        // Windows has a 32K UTF-16 command line limit. Pass paths relative to
        // the output directory; javap prints absolute /C:/... paths on Windows.
        for chunk in files.chunks(if cfg!(windows) { 64 } else { 300 }) {
            let out = Command::new(jdk.home.join("bin/javap"))
                .current_dir(&dir)
                .args([
                    "-J-Duser.language=en",
                    "-J-Dfile.encoding=UTF-8",
                    "-c",
                    "-p",
                    "-v",
                ])
                .args(chunk.iter().map(|path| path.strip_prefix(&dir).unwrap()))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "javap: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let text = String::from_utf8_lossy(&out.stdout);
            for class in text.split("Classfile ").skip(1) {
                let file = class.lines().next().unwrap_or("");
                #[cfg(windows)]
                let file = file.strip_prefix('/').unwrap_or(file);
                let source = class
                    .rsplit("SourceFile: \"")
                    .next()
                    .and_then(|s| s.split('"').next())
                    .unwrap_or("");
                let package = PathBuf::from(file)
                    .parent()
                    .unwrap()
                    .strip_prefix(&dir)
                    .unwrap_or(&PathBuf::new())
                    .to_path_buf();
                let candidates = roots.iter().map(|r| r.join(&package).join(source));
                let Some(key) = candidates.into_iter().find(|p| p.is_file()) else {
                    continue;
                };
                let set = refs.entry(key).or_default();
                for line in class.lines().filter(|l| {
                    l.contains("Methodref") || l.contains("REF_invoke") || l.contains("REF_newInvoke")
                }) {
                    let Some((target, descriptor)) = line.rsplit_once(':') else {
                        continue;
                    };
                    let name = target
                        .rsplit(['.', ' '])
                        .next()
                        .unwrap_or("")
                        .trim_matches('"')
                        .to_owned();
                    set.insert((name, params(descriptor)));
                }
            }
        }
    }

    let files: Vec<_> = snapshot
        .index
        .java_files()
        .map(|(p, _)| p.clone())
        .filter(|p| refs.contains_key(&p.to_path_buf()))
        .collect();
    assert!(
        classes == 0 || !files.is_empty(),
        "no javap output matched the indexed sources"
    );
    let checked: Vec<(usize, usize, Vec<String>)> = files
        .par_iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let document = Document::new(&snapshot, path, text, false);
            let analysis = document.analysis();
            let truth = &refs[&path.to_path_buf()];
            let (mut total, mut right, mut wrong) = (0, 0, Vec::new());
            let mut stack = vec![document.tree.root_node()];
            while let Some(node) = stack.pop() {
                if node.kind() == "method_invocation"
                    && let Some((found, _)) = analysis.call(node)
                {
                    total += 1;
                    let m = found.member();
                    let mine: Vec<TypeRef> = m
                        .params
                        .iter()
                        .map(|p| analysis.graph.canonicalize(&p.ty, &found.owner, &m.type_params))
                        .collect();
                    let same = |theirs: &Vec<String>| {
                        theirs.len() == mine.len()
                            && mine.iter().zip(theirs).all(|(a, b)| {
                                let simple = a.name.rsplit('.').next().unwrap_or("").to_owned()
                                    + &"[]".repeat(a.dims as usize);
                                a.variable().is_some() || simple == *b
                            })
                    };
                    if truth.iter().any(|(n, p)| *n == m.name && same(p)) {
                        right += 1;
                    } else {
                        let place = format!(
                            "{}:{}",
                            path.strip_prefix(&project.root).unwrap().display(),
                            node.start_position().row + 1
                        );
                        let bytecode: Vec<_> = truth
                            .iter()
                            .filter(|(n, _)| *n == m.name)
                            .map(|(_, p)| p.join(","))
                            .collect();
                        wrong.push(format!(
                            "{place}  {} — javac: {bytecode:?}   {}",
                            m.signature(),
                            text_of(node, &document.text)
                                .lines()
                                .next()
                                .unwrap_or("")
                                .chars()
                                .take(70)
                                .collect::<String>()
                        ));
                    }
                }
                stack.extend(children(node));
            }
            (total, right, wrong)
        })
        .collect();
    let total: usize = checked.iter().map(|c| c.0).sum();
    let right: usize = checked.iter().map(|c| c.1).sum();
    println!(
        "{classes} classes; calls that agree with the bytecode: {right} of {total} = {:.2}%",
        100.0 * right as f64 / total.max(1) as f64
    );
    for w in checked.into_iter().flat_map(|c| c.2).take(25) {
        println!("  {w}");
    }
}
