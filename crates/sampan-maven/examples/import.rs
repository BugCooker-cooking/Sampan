//! `cargo run -p sampan-maven --example import <project> [repository] [--classpath compile|runtime|test]`
use sampan_maven::*;
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let project = PathBuf::from(&args[0]);
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let repository = match args.get(1).filter(|a| !a.starts_with("--")) {
        Some(dir) => Repository {
            root: dir.into(),
            gradle: None,
        },
        None => Repository::for_user(&home),
    };
    let kind = args
        .iter()
        .position(|a| a == "--classpath")
        .and_then(|i| args.get(i + 1))
        .map(|k| match k.as_str() {
            "compile" => ClasspathKind::Compile,
            "runtime" => ClasspathKind::Runtime,
            _ => ClasspathKind::Test,
        });

    let start = Instant::now();
    let mut store = ModelStore::new(repository, Environment::new("17.0.19", None, home));
    let reactor = Reactor::load(&find_root_poms(&project), &mut store);
    let elapsed = start.elapsed();
    if let Some(kind) = kind {
        for m in &reactor.modules {
            for d in reactor.classpath(m.id, kind) {
                println!("{}\t{}", m.coordinates.artifact_id, d.coordinates);
            }
        }
        return;
    }
    println!("{} modules in {:.0?}", reactor.modules.len(), elapsed);
    for m in &reactor.modules {
        println!(
            "  {:<28} {:<4} java {:?} parameters {} deps {} (missing {}) processors {}",
            m.coordinates.artifact_id,
            m.packaging,
            m.java.version(),
            m.compiler.parameters,
            m.resolution.dependencies.len(),
            m.resolution.missing().count(),
            m.compiler.processor_path.len(),
        );
    }
    println!("  missing artifacts: {}", reactor.missing().len());
    for p in reactor.problems.iter().take(4) {
        println!("  problem: {}", p.message);
    }
}
