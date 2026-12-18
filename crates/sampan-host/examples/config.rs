//! What the configuration files of a project are marked with, and how long
//! that and completing a key take. Changes nothing.
//! `cargo run --release -p sampan-host --example config <project>`
use sampan_host::nav::Cursor;
use sampan_host::{Dirs, Event, Host};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tmp = std::env::temp_dir().join("sampan-config");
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
    let snapshot = project.snapshot();
    let mut files: Vec<_> = snapshot
        .index
        .files()
        .filter(|p| sampan_host::config::format_of(&p.to_string_lossy()).is_some())
        .cloned()
        .collect();
    files.sort();
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let at = |offset: usize| Cursor {
            path: path.to_string_lossy().into_owned(),
            library_type: None,
            text: text.clone(),
            offset,
        };
        let start = Instant::now();
        let problems = project.config_problems(&at(0));
        println!("== {} ({:?})", path.display(), start.elapsed());
        for p in problems {
            let line = text.lines().nth(p.span.line as usize).unwrap_or("").trim();
            println!("  {:?} {} {:?} {}", p.kind, line, p.name, p.detail);
        }
        let start = Instant::now();
        let all = project.config_complete(&at(0));
        println!("  {} keys at the start ({:?})", all.items.len(), start.elapsed());
    }
}
