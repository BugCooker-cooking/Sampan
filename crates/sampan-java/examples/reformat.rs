//! Formats all Java files of folders and archives in memory, and checks that
//! only white space changes and that doing it twice changes nothing more.
//! `cargo run --release -p sampan-java --example reformat <folder or zip>... [--diff]`
use rayon::prelude::*;
use sampan_java::format::{Style, format};
use sampan_java::syntax;
use std::io::Read;
use std::path::Path;
use tree_sitter::Node;

fn collect(path: &Path, out: &mut Vec<(String, String)>) {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        entries.iter().for_each(|e| collect(e, out));
    } else if path.extension().is_some_and(|x| x == "java") {
        if let Ok(text) = std::fs::read_to_string(path) {
            out.push((path.display().to_string(), text));
        }
    } else if path.extension().is_some_and(|x| x == "zip" || x == "jar") {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).unwrap();
            let mut text = String::new();
            let name = entry.name().unwrap().into_owned();
            if name.ends_with(".java") && entry.read_to_string(&mut text).is_ok() {
                out.push((format!("{}!{}", path.display(), name), text));
            }
        }
    }
}

fn apply(text: &str, style: &Style) -> Option<(String, usize)> {
    let edits = format(text, style)?;
    let mut out = String::new();
    let mut at = 0;
    for (range, new) in &edits {
        out.push_str(&text[at..range.start]);
        out.push_str(new);
        at = range.end;
    }
    Some((out + &text[at..], edits.len()))
}

/// The code without the white space around its tokens.
fn tokens(text: &str) -> Vec<String> {
    fn add(node: Node, text: &str, out: &mut Vec<String>) {
        let whole = matches!(node.kind(), "string_literal" | "block_comment" | "line_comment");
        if node.child_count() == 0 || whole {
            let token = syntax::text_of(node, text);
            let lines: Vec<_> = token.split('\n').map(str::trim_start).collect();
            out.push(if node.kind() == "block_comment" {
                lines.join("\n")
            } else {
                token.to_owned()
            });
        } else {
            let mut cursor = node.walk();
            node.children(&mut cursor).for_each(|c| add(c, text, out));
        }
    }
    let tree = syntax::parse(text);
    let mut out = Vec::new();
    add(tree.root_node(), text, &mut out);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut files = Vec::new();
    args.iter()
        .filter(|a| !a.starts_with("--"))
        .for_each(|a| collect(Path::new(a), &mut files));
    let diff = args.iter().any(|a| a == "--diff");
    let results = files
        .par_iter()
        .map(|(name, text)| {
            let text = text.replace("\r\n", "\n");
            let style = Style::of(&text);
            let Some((once, _)) = apply(&text, &style) else {
                return (0, 1, 0, 0);
            };
            let same = std::thread::Builder::new().stack_size(64 << 20);
            let (a, b) = (text.clone(), once.clone());
            if !same
                .spawn(move || tokens(&a) == tokens(&b))
                .unwrap()
                .join()
                .unwrap()
            {
                println!("{name}: the code is different");
                return (1, 0, 1, 0);
            }
            match apply(&once, &style) {
                Some((_, 0)) => {}
                Some((twice, _)) => {
                    let at = once
                        .lines()
                        .zip(twice.lines())
                        .position(|(a, b)| a != b)
                        .unwrap_or(0);
                    println!(
                        "{name}:{}: not stable\n  {:?}\n  {:?}",
                        at + 1,
                        once.lines().nth(at),
                        twice.lines().nth(at)
                    );
                    return (1, 0, 1, 0);
                }
                None => {
                    println!("{name}: cannot be read afterwards");
                    return (1, 0, 1, 0);
                }
            }
            if diff && once != text {
                let folder = std::env::temp_dir().join("sampan-reformat");
                let base = name.replace(['/', '!'], "_");
                for (kind, text) in [("a", &text), ("b", &once)] {
                    let _ = std::fs::create_dir_all(folder.join(kind));
                    std::fs::write(folder.join(kind).join(&base), text).unwrap();
                }
            }
            (1, 0, 0, usize::from(once == text))
        })
        .reduce(
            || (0, 0, 0, 0),
            |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2, a.3 + b.3),
        );
    println!(
        "{} files, {} of them cannot be read, {} wrong, {} in shape already",
        files.len(),
        results.1,
        results.2,
        results.3
    );
}
