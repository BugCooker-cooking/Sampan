//! Measures how many of the names in the SQL of MyBatis are understood: tables
//! and columns, and what the program gives to the statements.
//! `cargo run --release -p sampan-host --example mappers <project> [--names]`
//!
//! With `--places` it asks what can come next at every place instead, in the
//! files as they are and with all sorts of things missing.
use rayon::prelude::*;
use sampan_database::Kind;
use sampan_database::mapper::Mapper;
use sampan_database::sql::{self, Sort};
use sampan_database::words::{functions, is_joint, is_reserved};
use sampan_host::nav::Cursor;
use sampan_host::project::Project;
use sampan_host::{Dirs, Event, Host};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Count {
    all: usize,
    known: usize,
    /// How often each of the others is there.
    unknown: BTreeMap<String, usize>,
}

impl Count {
    fn add(&mut self, name: &str, is_known: bool) {
        self.all += 1;
        self.known += usize::from(is_known);
        if !is_known {
            *self.unknown.entry(name.to_owned()).or_default() += 1;
        }
    }

    fn show(&self, what: &str, with_names: bool) {
        let share = self.known as f64 * 100.0 / self.all.max(1) as f64;
        println!("  {what}: {} of {} ({share:.1} %)", self.known, self.all);
        if with_names {
            for (name, count) in &self.unknown {
                println!("    {name} × {count}");
            }
        }
    }
}

/// What somebody has in the editor who is at this place.
fn texts_at(text: &str, offset: usize) -> [String; 4] {
    let (before, after) = text.split_at(offset);
    let rest = after.find('\n').map_or("", |end| &after[end..]);
    [
        text.to_owned(),
        // Everything in this line is still to be written.
        format!("{before}{rest}"),
        // The same at the end of the file.
        before.to_owned(),
        // Whatever is written there makes no sense.
        format!("{before}<if #{{'{rest}"),
    ]
}

/// Asks everything an editor asks, and checks that the answers are for this place.
fn ask(project: &Project, path: &str, text: String, offset: usize) -> Result<usize, String> {
    let length = text.encode_utf16().count() as u32;
    let at = Cursor {
        path: path.to_owned(),
        library_type: None,
        offset: text[..offset].encode_utf16().count(),
        text,
    };
    let here = at.offset as u32;
    let found = project.mapper_complete(&at);
    if found.items.is_empty() {
        return Ok(0);
    }
    if found.from > here || here > found.to || found.to > length {
        return Err(format!("{}..{} is not at {here}", found.from, found.to));
    }
    if let Some(item) = found
        .items
        .iter()
        .find(|i| i.cursor > i.insert.encode_utf16().count() as u32 || i.insert.is_empty())
    {
        return Err(format!("{item:?}"));
    }
    let _ = (
        project.mapper_meaning(&at),
        project.hover(&at),
        project.definition(&at),
    );
    Ok(found.items.len())
}

fn try_places(project: &Project, files: &[(String, String)]) {
    let start = Instant::now();
    let places: Vec<(&String, &String, usize)> = files
        .iter()
        .flat_map(|(path, text)| text.char_indices().map(move |(at, _)| (path, text, at)))
        .collect();
    let answers: Vec<(Duration, Result<usize, String>)> = places
        .par_iter()
        .flat_map_iter(|(path, text, offset)| {
            let texts = texts_at(text, *offset);
            texts.into_iter().enumerate().map(move |(i, changed)| {
                let start = Instant::now();
                let answer = catch_unwind(AssertUnwindSafe(|| ask(project, path, changed, *offset)));
                let line = text[..*offset].matches('\n').count() + 1;
                let place = format!("{path}:{line}, {offset}, variant {i}");
                let answer = answer.unwrap_or_else(|_| Err("it failed".to_owned()));
                (start.elapsed(), answer.map_err(|e| format!("{place}: {e}")))
            })
        })
        .collect();
    let wrong: Vec<&String> = answers.iter().filter_map(|(_, a)| a.as_ref().err()).collect();
    for one in wrong.iter().take(20) {
        println!("  {one}");
    }
    let offered = answers.iter().filter(|(_, a)| a.as_ref().is_ok_and(|n| *n > 0));
    println!(
        "  {} places in {} files: something to choose from at {}, {} wrong answers, in {:.1?}",
        answers.len(),
        files.len(),
        offered.count(),
        wrong.len(),
        start.elapsed()
    );
    let mut times: Vec<Duration> = answers.iter().map(|(time, _)| *time).collect();
    times.sort();
    if let (Some(most), Some(last)) = (times.get(times.len() * 99 / 100), times.last()) {
        println!("  99 % within {most:.1?}, at most {last:.1?}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let with_names = args.iter().any(|a| a == "--names");
    let with_places = args.iter().any(|a| a == "--places");
    let tmp = std::env::temp_dir().join("sampan-mappers");
    let dirs = Dirs {
        data: tmp.join("data"),
        cache: tmp.join("cache"),
    };
    let host = Host::new(dirs, |_: Event| {});
    let project = host.open_project(&args[0]).expect("the project opens");
    while project.status().loading {
        std::thread::sleep(Duration::from_millis(5));
    }
    let snapshot = project.snapshot();
    let mut files: Vec<_> = snapshot.index.files().cloned().collect();
    files.sort();
    let (mut tables, mut parameters, mut mappers) = (Count::default(), Count::default(), 0);
    let mut times: Vec<Duration> = Vec::new();
    let mut texts: Vec<(String, String)> = Vec::new();
    for path in files {
        let is_java = path.extension().is_some_and(|e| e == "java");
        if !is_java && path.extension().is_none_or(|e| e != "xml") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mapper = Mapper::read(&text);
        if is_java && !text.contains("org.apache.ibatis.annotations") || !is_java && mapper.is_none() {
            continue;
        }
        let path = path.to_string_lossy().into_owned();
        if with_places {
            texts.push((path, text));
            continue;
        }
        if mapper.is_some() {
            mappers += 1;
            let found = project.mapper_tables(&path, &text);
            if mappers == 1 || with_names {
                let name = path.rsplit('/').next().unwrap_or(&path);
                println!(
                    "{name}: {} tables for {} from {:?} {:?}, classes: {}",
                    found.count,
                    found.kind.name(),
                    found.from,
                    found.scripts,
                    found.has_classes
                );
            }
        }
        let cursor = |offset: usize| Cursor {
            path: path.clone(),
            library_type: None,
            text: text.clone(),
            offset: text[..offset].encode_utf16().count(),
        };
        let file = path.rsplit('/').next().unwrap_or(&path);
        for token in sql::tokens(&text, Kind::Other) {
            // The text as a whole is no SQL, but its words are the same.
            let (name, at) = (token.of(&text), token.at.start);
            let is_in_sql = mapper
                .as_ref()
                .is_none_or(|m| m.statement_at(at + 1, &|_| None).is_some());
            if !is_in_sql {
                continue;
            }
            let line = text[..at].matches('\n').count() + 1;
            let place = format!("{name} in {file}:{line}");
            let start = Instant::now();
            match token.sort {
                Sort::Parameter if name.len() > 3 && !name.starts_with(':') => {
                    let end = name.find([',', '}']).unwrap_or(name.len());
                    let known = project
                        .hover(&cursor(at + name[..end].trim_end().len() - 1))
                        .is_some();
                    if mapper.is_some() || known {
                        parameters.add(&place, known);
                        times.push(start.elapsed());
                    }
                }
                Sort::Word | Sort::Name if mapper.is_some() => {
                    let is_call = text[token.at.end..].trim_start().starts_with('(');
                    let is_function = functions(Kind::Mysql)
                        .any(|f| f.split('(').next().is_some_and(|f| f.eq_ignore_ascii_case(name)));
                    let is_new = text[..at].trim_end().to_lowercase().ends_with(" as");
                    if is_call || is_function || is_new || is_joint(name) || is_reserved(Kind::Mysql, name) {
                        continue;
                    }
                    let known = project.mapper_meaning(&cursor(at)).is_some();
                    tables.add(&place, known);
                    times.push(start.elapsed());
                }
                _ => {}
            }
        }
    }
    if with_places {
        return try_places(&project, &texts);
    }
    println!("{mappers} mapper files");
    tables.show("tables and columns", with_names);
    parameters.show("parameters", with_names);
    times.sort();
    if let (Some(middle), Some(last)) = (times.get(times.len() / 2), times.last()) {
        println!("  each in {middle:.1?}, at most {last:.1?}");
    }
}
