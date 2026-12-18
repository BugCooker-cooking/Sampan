//! Renames many things at random and has the compiler check the result. Only
//! for a copy of a project, because the changes stay.
//! `cargo run --release -p sampan-host --example renames <copy> [count] [seed] [--collide]`
use sampan_host::compile::Goal;
use sampan_host::nav::{Cursor, Document};
use sampan_host::refactor::rename::ExtraKind;
use sampan_host::{Dirs, Event, Host};
use sampan_java::syntax::{children, text_of};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let collide = args.iter().any(|a| a == "--collide");
    let number = |i: usize, or: u64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (count, mut random) = (number(1, 100), Random(number(2, 1) * 0x9E37_79B9_7F4A_7C15));
    let tmp = std::env::temp_dir().join("sampan-renames");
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

    let mut results: BTreeMap<String, usize> = BTreeMap::new();
    let mut note = |what: String| *results.entry(what).or_default() += 1;
    let (mut slowest, mut done) = (Duration::ZERO, 0);
    let mut latest = Vec::new();
    for i in 0..count {
        let snapshot = project.snapshot();
        let mut files: Vec<_> = snapshot.index.java_files().map(|(p, _)| p.clone()).collect();
        files.sort();
        let path = files[random.below(files.len())].clone();
        let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let document = Document::new(&snapshot, &path, text.clone(), false);
        let mut names = Vec::new();
        let mut stack = vec![document.tree.root_node()];
        while let Some(node) = stack.pop() {
            if matches!(node.kind(), "identifier" | "type_identifier") {
                names.push((node.start_byte(), text_of(node, &text).to_owned()));
            }
            stack.extend(children(node));
        }
        if names.is_empty() {
            continue;
        }
        let (at, old) = names[random.below(names.len())].clone();
        let new = match collide {
            true => names[random.below(names.len())].1.clone(),
            false => format!("{old}Renamed{i}"),
        };
        let cursor = Cursor {
            path: path.to_string_lossy().into_owned(),
            library_type: None,
            offset: text[..at].encode_utf16().count(),
            text,
        };
        let start = Instant::now();
        let begun = match project.start_rename(&cursor) {
            Ok(begun) => begun,
            Err(e) => {
                note(format!("{:?}", e.code));
                continue;
            }
        };
        let extras = [ExtraKind::Accessors, ExtraKind::Tests, ExtraKind::Variables];
        let extras = &extras[..random.below(4)];
        let plan = project.plan_rename(begun.id, &new, extras).unwrap();
        if !plan.valid || new == old || !plan.conflicts.is_empty() {
            note(format!("conflict: {:?}", plan.conflicts.first().map(|c| c.kind)));
            continue;
        }
        let place = format!(
            "{}: {} ({:?}) -> {new} with {extras:?}",
            path.display(),
            begun.title,
            begun.kind
        );
        if let Err(e) = project.rename(begun.id, &new, extras) {
            println!("{place}: {e}");
            continue;
        }
        slowest = slowest.max(start.elapsed());
        done += 1;
        note(format!("renamed {:?}", begun.kind));
        latest.push(place);
        if latest.len() == 20 || i + 1 == count {
            if !project.build(Goal::Project).unwrap().ok {
                println!("one of these has broken it:");
                latest.iter().for_each(|l| println!("  {l}"));
                break;
            }
            latest.clear();
        }
    }
    let report = project.build(Goal::Project).unwrap();
    println!("{done} renamed, compiles: {}, slowest {slowest:.0?}", report.ok);
    for p in report.problems.iter().take(12) {
        println!(
            "  {}:{} {}",
            p.path,
            p.span.line + 1,
            p.message.lines().next().unwrap_or("")
        );
    }
    for (what, n) in results {
        println!("{n:5} {what}");
    }
}
