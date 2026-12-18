//! Extracts, inlines, surrounds and generates code at random and has the
//! compiler check the results. Also looks for quick fixes in code that has no
//! mistakes. Only for a copy of a project.
//! `cargo run --release -p sampan-host --example edits <copy> [rounds] [seed]`
use sampan_host::compile::Goal;
use sampan_host::nav::Document;
use sampan_host::project::Project;
use sampan_host::refactor::code::{CodeChange, Selection};
use sampan_host::refactor::extract::{Extracted, Surrounding};
use sampan_host::refactor::generate::Generated;
use sampan_host::{Dirs, Event, Host, HostError};
use sampan_java::syntax::children;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tree_sitter::Node;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> Option<T> {
        (!of.is_empty()).then(|| of[self.below(of.len())])
    }
}

const EXPRESSIONS: [&str; 12] = [
    "method_invocation",
    "binary_expression",
    "string_literal",
    "object_creation_expression",
    "field_access",
    "lambda_expression",
    "method_reference",
    "decimal_integer_literal",
    "ternary_expression",
    "cast_expression",
    "array_access",
    "class_literal",
];

fn apply(text: &str, change: &CodeChange) -> String {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    for e in change.edits.iter().rev() {
        units.splice(e.from..e.to, e.text.encode_utf16());
    }
    String::from_utf16(&units).unwrap()
}

/// A random edit, what it is, and where.
fn edit(
    project: &Project,
    random: &mut Random,
    nodes: &[Node],
    at: &dyn Fn(usize, usize) -> Selection,
) -> Option<(String, Result<Option<CodeChange>, HostError>)> {
    let expressions: Vec<_> = nodes
        .iter()
        .filter(|n| EXPRESSIONS.contains(&n.kind()))
        .copied()
        .collect();
    let is_statement = |n: &&Node| {
        n.parent()
            .is_some_and(|p| matches!(p.kind(), "block" | "constructor_body"))
            && !n.kind().ends_with("_comment")
    };
    let statements: Vec<_> = nodes.iter().filter(is_statement).copied().collect();
    let run = |random: &mut Random| {
        let first = random.one(&statements)?;
        let mut last = first;
        for _ in 0..random.below(4) {
            last = last.next_named_sibling().unwrap_or(last);
        }
        Some(at(first.start_byte(), last.end_byte()))
    };
    let all = Some(random.below(2) == 0);
    Some(match random.below(9) {
        n @ 0..=3 => {
            let what = [
                Extracted::Variable,
                Extracted::Constant,
                Extracted::Field,
                Extracted::Method,
            ][n];
            let node = random.one(&expressions)?;
            let found = project.extract(&at(node.start_byte(), node.end_byte()), what, all);
            (format!("{what:?}"), found.map(|f| f.change))
        }
        4 | 5 => {
            let found = project.extract(&run(random)?, Extracted::Method, all);
            ("Method of statements".into(), found.map(|f| f.change))
        }
        6 => {
            let names: Vec<_> = nodes
                .iter()
                .filter(|n| n.kind() == "variable_declarator")
                .filter(|n| {
                    n.parent()
                        .is_some_and(|p| p.kind() == "local_variable_declaration")
                })
                .copied()
                .collect();
            let start = random.one(&names)?.start_byte();
            ("Inline".into(), project.inline(&at(start, start)).map(Some))
        }
        7 => {
            let with = random.one(&[
                Surrounding::If,
                Surrounding::IfElse,
                Surrounding::While,
                Surrounding::TryCatch,
                Surrounding::TryFinally,
                Surrounding::Synchronized,
            ])?;
            let place = run(random)?;
            // A method that may not return any more is not our mistake.
            let part: String = String::from_utf16_lossy(
                &place.text.encode_utf16().collect::<Vec<_>>()[place.from..place.to],
            );
            let leaves = ["return", "throw"].iter().any(|w| part.contains(w));
            if with == Surrounding::While || leaves && matches!(with, Surrounding::If | Surrounding::IfElse) {
                return None;
            }
            (format!("{with:?}"), project.surround(&place, with).map(Some))
        }
        _ => {
            let node = random.one(nodes)?;
            let place = at(node.start_byte(), node.start_byte());
            let members = match project.class_members(&place) {
                Ok(members) => members?,
                Err(e) => return Some(("Members".into(), Err(e))),
            };
            let what = random.one(&members.can)?;
            let chosen: Vec<_> = match what {
                // Others may rely on the one without parameters.
                Generated::Constructor => return None,
                Generated::Override | Generated::Implement => {
                    let mut methods = members.methods;
                    let first = random.below(methods.len());
                    methods.drain(first..).take(4).map(|m| m.id).collect()
                }
                _ => members.fields.into_iter().map(|f| f.name).collect(),
            };
            (
                format!("{what:?}"),
                project.generate(&place, what, &chosen).map(Some),
            )
        }
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: u64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (rounds, mut random) = (number(1, 10), Random(number(2, 1) * 0x9E37_79B9_7F4A_7C15));
    let tmp = std::env::temp_dir().join("sampan-edits");
    let _ = std::fs::remove_dir_all(&tmp);
    let dirs = Dirs {
        data: tmp.join("data"),
        cache: tmp.join("cache"),
    };
    let host = Host::new(dirs, |_: Event| {});
    let project = host.open_project(&args[0]).unwrap();
    while project.status().loading {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(project.build(Goal::Project).unwrap().ok, "it compiles at first");

    let snapshot = project.snapshot();
    let mut files: Vec<_> = snapshot.index.java_files().map(|(p, _)| p.clone()).collect();
    files.sort();
    let mut results: BTreeMap<String, usize> = BTreeMap::new();
    let (mut slowest, mut wrong, mut false_fixes) = (Duration::ZERO, 0, 0);
    for round in 0..rounds {
        // Each file gets one change, so that it is clear what was wrong.
        let mut batch: BTreeMap<PathBuf, (String, String)> = BTreeMap::new();
        for path in &files {
            let text = std::fs::read_to_string(path).unwrap();
            if text.contains('\r') {
                continue;
            }
            let document = Document::new(&snapshot, path, text.clone(), false);
            let mut nodes = Vec::new();
            let mut stack = vec![document.tree.root_node()];
            while let Some(node) = stack.pop() {
                nodes.push(node);
                stack.extend(children(node));
            }
            let units = |end: usize| text[..end].encode_utf16().count();
            let at = |from: usize, to: usize| Selection {
                path: path.to_string_lossy().into_owned(),
                text: text.clone(),
                from: units(from),
                to: units(to),
            };
            for _ in 0..3 {
                let Some(node) = random.one(&nodes) else { continue };
                for a in project.actions(&at(node.start_byte(), node.start_byte())) {
                    *results.entry(format!("offered {:?}", a.kind)).or_default() += 1;
                    if a.is_fix {
                        false_fixes += 1;
                        let line = node.start_position().row + 1;
                        println!("{}:{line} needs no {:?} {}", path.display(), a.kind, a.what);
                    }
                }
            }
            let start = Instant::now();
            let Some((what, result)) = edit(&project, &mut random, &nodes, &at) else {
                continue;
            };
            slowest = slowest.max(start.elapsed());
            match result {
                Ok(Some(change)) => {
                    *results.entry(format!("done {what}")).or_default() += 1;
                    let new = apply(&text, &change);
                    std::fs::write(path, &new).unwrap();
                    batch.insert(path.to_path_buf(), (what, text));
                }
                Ok(None) => *results.entry(format!("asked {what}")).or_default() += 1,
                Err(e) => *results.entry(format!("{:?} {what}", e.code)).or_default() += 1,
            }
        }
        // The compiler stops in front of some mistakes while there are others.
        loop {
            let report = project.build(Goal::Project).unwrap();
            if report.ok {
                break;
            }
            let mut restored = false;
            let errors: Vec<_> = report
                .problems
                .iter()
                .filter(|p| matches!(p.severity, sampan_host::compile::Severity::Error))
                .collect();
            // Without Lombok, which stops at any mistake, many names are missing.
            let is_echo = |p: &&&sampan_host::compile::Problem| {
                [
                    "cannot find symbol",
                    "invalid method reference",
                    "cannot be applied to",
                    "no suitable constructor",
                ]
                .iter()
                .any(|m| p.message.contains(m))
            };
            let mut first: Vec<_> = errors.iter().filter(|p| !is_echo(p)).collect();
            if !first.iter().any(|p| batch.contains_key(&PathBuf::from(&p.path))) {
                first = errors.iter().collect();
            }
            for p in first {
                let path = PathBuf::from(&p.path);
                let Some((what, old)) = batch.remove(&path) else {
                    continue;
                };
                wrong += 1;
                restored = true;
                let line = p.span.line as usize;
                let message: String = p.message.lines().take(3).collect::<Vec<_>>().join(" / ");
                println!("\n== {what} in {}:{} {message}", p.path, line + 1);
                let new = std::fs::read_to_string(&path).unwrap();
                let (a, b): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
                for l in b
                    .iter()
                    .filter(|l| !l.trim().is_empty() && !a.contains(l))
                    .take(9)
                {
                    println!("   {l}");
                }
                std::fs::write(&path, &old).unwrap();
            }
            if !restored {
                println!("round {round} broke something else:");
                for p in report.problems.iter().filter(|p| !is_echo(&p)).take(5) {
                    println!(
                        "   {}:{} {}",
                        p.path,
                        p.span.line + 1,
                        p.message.lines().next().unwrap_or("")
                    );
                }
                println!("   with {:?}", batch.keys());
                return;
            }
        }
        for (path, (_, old)) in &batch {
            std::fs::write(path, old).unwrap();
        }
    }
    for (what, n) in results {
        println!("{n:5} {what}");
    }
    println!("{wrong} do not compile, {false_fixes} fixes for nothing, slowest {slowest:.0?}");
}
