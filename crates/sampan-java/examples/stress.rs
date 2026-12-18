//! Reads everything it can find and reports what it could not.
//! `cargo run --release -p sampan-java --example stress <jdk home> <repository> <source dir>...`
use rayon::prelude::*;
use sampan_java::{classfile, library, syntax};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn files(dir: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let name = e.file_name();
        let skipped = ["target", "node_modules", ".git", ".worktrees"]
            .iter()
            .any(|s| name == *s);
        if path.is_dir() && !skipped {
            files(&path, extension, out);
        } else if path.extension().is_some_and(|x| x == extension) {
            out.push(path);
        }
    }
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();

    for dir in &args[2..] {
        let mut sources = Vec::new();
        files(dir, "java", &mut sources);
        let start = Instant::now();
        let read: Vec<(usize, usize, usize, usize)> = sources
            .par_iter()
            .map(|p| {
                let text = std::fs::read_to_string(p).expect("valid UTF-8");
                let tree = syntax::parse(&text);
                let unit = syntax::read_tree(&text, &tree);
                let issues = syntax::issues(&text, &tree, 5);
                if let Some(i) = issues.first() {
                    println!("  syntax? {}:{}", p.display(), i.span.line + 1);
                }
                (
                    text.lines().count(),
                    unit.types.len(),
                    unit.types.iter().map(|t| t.members.len()).sum(),
                    issues.len(),
                )
            })
            .collect();
        let sum = read
            .iter()
            .fold((0, 0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2, a.3 + b.3));
        println!(
            "{:<20} {} files, {} lines, {} types, {} members, {} syntax issues in {:.0?}",
            dir.file_name().unwrap().to_string_lossy(),
            sources.len(),
            sum.0,
            sum.1,
            sum.2,
            sum.3,
            start.elapsed()
        );
    }

    let start = Instant::now();
    let jdk = library::Archive::jdk(&args[0]).unwrap();
    println!(
        "JDK: {} types listed in {:.0?}",
        jdk.type_names().count(),
        start.elapsed()
    );
    let start = Instant::now();
    let names: Vec<_> = jdk.type_names().collect();
    let failed = names.par_iter().filter(|n| jdk.load(n).is_none()).count();
    println!(
        "JDK: all of them read in {:.0?}, {failed} failed",
        start.elapsed()
    );
    print!(
        "{}",
        library::stub(&jdk.load("java.util.function.Function").unwrap())
    );

    let mut jars = Vec::new();
    files(&args[1], "jar", &mut jars);
    let start = Instant::now();
    let open: Vec<_> = jars
        .par_iter()
        .filter_map(|p| library::Archive::jar(p).ok())
        .collect();
    let total: usize = open.iter().map(|a| a.type_names().count()).sum();
    println!(
        "jars: {} with {total} types listed in {:.0?}",
        open.len(),
        start.elapsed()
    );
    let start = Instant::now();
    let failed: usize = open
        .par_iter()
        .map(|a| a.type_names().filter(|n| a.load(n).is_none()).count())
        .sum();
    println!("jars: all read in {:.0?}, {failed} failed", start.elapsed());
    let _ = classfile::canonical("");
}
