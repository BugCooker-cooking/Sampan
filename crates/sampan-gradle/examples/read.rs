//! Prints what Sampan reads from a Gradle build: `cargo run --example read -- <folder>`.

use sampan_gradle::build::Build;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let home = std::env::var_os("GRADLE_USER_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".gradle")))
        .unwrap_or_default();
    let start = Instant::now();
    let build = Build::read(&root, &home);
    println!("read in {:?}", start.elapsed());
    for (i, node) in build.projects.iter().enumerate() {
        let facts = &node.facts;
        println!(
            "{} ({}) {}:{} plugins={:?} java={:?}/{:?}/{:?}/{:?} unreadable={}",
            node.path,
            node.name,
            build.group(i),
            build.version(i),
            facts.plugins,
            facts.source,
            facts.target,
            facts.release,
            facts.toolchain,
            facts.unreadable
        );
        for d in &facts.declarations {
            println!("    {} {:?}", d.configuration, d.notation);
        }
    }
    for (file, problem) in &build.problems {
        println!("problem: {}: {problem}", file.display());
    }
    println!("plugin versions: {:?}", build.plugin_versions);
}
