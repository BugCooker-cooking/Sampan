//! The program with the drivers, compiled as the IDE does it, and whatever
//! drivers this computer has. Without a JDK or a driver the tests do nothing,
//! unless `SAMPAN_REQUIRE_JDK` or `SAMPAN_REQUIRE_JDBC` is set, as they are on
//! the build server.

#![allow(dead_code)]

use sampan_database::bridge::{Bridge, MAIN, OPTIONS, Opening, Query, SOURCES};
use sampan_database::{Kind, sql};
use sampan_toolchain::{Machine, jdk};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

fn required(variable: &str, found: bool) -> bool {
    assert!(
        found || std::env::var_os(variable).is_none(),
        "{variable} is set, but there is none"
    );
    found
}

struct Program {
    java: PathBuf,
    classes: tempfile::TempDir,
}

fn program() -> Option<&'static Program> {
    static PROGRAM: OnceLock<Option<Program>> = OnceLock::new();
    let compile = || {
        let jdk = jdk::discover(&Machine::current(), &[]).into_iter().next()?;
        let classes = tempfile::tempdir().ok()?;
        let mut command = Command::new(jdk.javac());
        command
            .args(["-nowarn", "-encoding", "UTF-8", "-d"])
            .arg(classes.path());
        for (name, source) in SOURCES {
            let file = classes.path().join(format!("{name}.java"));
            std::fs::write(&file, source).ok()?;
            command.arg(file);
        }
        let output = command.output().ok()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Some(Program {
            java: jdk.java(),
            classes,
        })
    };
    let program = PROGRAM.get_or_init(compile).as_ref();
    required("SAMPAN_REQUIRE_JDK", program.is_some());
    program
}

pub fn bridge() -> Option<Bridge> {
    let program = program()?;
    let mut command = Command::new(&program.java);
    command
        .args(OPTIONS)
        .arg("-cp")
        .arg(program.classes.path())
        .arg(MAIN);
    Some(Bridge::start(command).unwrap())
}

/// The newest jar of an artifact in the local repository, or at another place
/// where a driver is likely to be.
pub fn driver(group: &str, artifact: &str, others: &[&str]) -> Option<PathBuf> {
    let home = Machine::current().home;
    let versions = home
        .join(".m2/repository")
        .join(group.replace('.', "/"))
        .join(artifact);
    let mut found: Vec<PathBuf> = std::fs::read_dir(versions)
        .into_iter()
        .flatten()
        .flatten()
        .map(|v| {
            let version = v.file_name().to_string_lossy().into_owned();
            v.path().join(format!("{artifact}-{version}.jar"))
        })
        .filter(|jar| jar.is_file())
        .collect();
    found.sort();
    let known = found.pop().or_else(|| {
        let others = others
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten());
        others.map(|e| e.path()).find(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            name.starts_with(artifact) && name.ends_with(".jar")
        })
    });
    required("SAMPAN_REQUIRE_JDBC", known.is_some());
    known
}

pub fn sqlite() -> Option<PathBuf> {
    const ANDROID: &str = "/Applications/Android Studio.app/Contents/plugins/android/lib";
    driver("org.xerial", "sqlite-jdbc", &[ANDROID])
}

pub fn sqlite_opening(jar: &Path, file: &Path) -> Opening {
    Opening {
        jars: vec![jar.to_path_buf()],
        url: format!("jdbc:sqlite:{}", file.display()),
        properties: vec![("open_mode".to_owned(), "2".to_owned())],
        ..Opening::default()
    }
}

/// A database of MySQL that the tests may fill and empty, if somebody has named
/// one in `SAMPAN_TEST_MYSQL`, with the user and password in the address. The
/// drivers are those in the local repository, and in `SAMPAN_TEST_MYSQL_JAR`.
pub fn mysql() -> Vec<Opening> {
    let Ok(url) = std::env::var("SAMPAN_TEST_MYSQL") else {
        return Vec::new();
    };
    let another = std::env::var_os("SAMPAN_TEST_MYSQL_JAR").map(PathBuf::from);
    let jars = driver("com.mysql", "mysql-connector-j", &[])
        .into_iter()
        .chain(another);
    let properties = Kind::Mysql.properties(&url);
    let properties: Vec<(String, String)> = properties
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    jars.map(|jar| Opening {
        jars: vec![jar],
        url: url.clone(),
        properties: properties.clone(),
        ..Opening::default()
    })
    .collect()
}

/// Runs every statement of a script.
pub fn run_script(bridge: &Bridge, session: &str, script: &str, kind: Kind) {
    for statement in sql::statements(script, kind) {
        let query = Query {
            sql: script[statement.at.clone()].to_owned(),
            ..Query::default()
        };
        if let Err(failure) = bridge.execute(session, &query) {
            panic!("{failure}\n{}", query.sql);
        }
    }
}
