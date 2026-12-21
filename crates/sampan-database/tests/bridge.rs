//! Real drivers in the real program.

mod common;

use common::*;
use sampan_database::Why;
use sampan_database::bridge::{Change, How, Item, Opening, Query, Question, Value};
use sampan_database::rows::{Answer, Cell, types};
use std::time::{Duration, Instant};

fn query(sql: &str) -> Query {
    Query {
        sql: sql.to_owned(),
        is_query: true,
        ..Query::default()
    }
}

fn text(text: &str) -> Cell {
    Cell::Text(text.to_owned())
}

#[test]
fn sqlite_answers() {
    let (Some(jar), Some(bridge)) = (sqlite(), bridge()) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("店.db");
    let opening = sqlite_opening(&jar, &file);

    // No file appears just because somebody looked for one.
    let missing = bridge.open("a", &opening).unwrap_err();
    assert_eq!(missing.why, Why::Failed, "{missing:?}");
    assert!(!file.exists());

    std::fs::write(&file, "").unwrap();
    let about = bridge.open("a", &opening).unwrap();
    assert_eq!(about.product, "SQLite");
    let run = |sql: &str| bridge.execute("a", &query(sql)).unwrap();
    run(
        "create table goods (id integer primary key, name text not null, price decimal(10,2), photo blob, note text)",
    );
    let added = run(
        "insert into goods (name, price, photo) values ('茶壶 🫖', 12.5, x'00FF10'), ('cup', null, null)",
    );
    assert_eq!(added.answers, [Answer::Count { count: 2 }]);

    let found = run("select id, name, price, photo from goods order by id");
    let [Answer::Rows(rows)] = &found.answers[..] else {
        panic!("{found:?}")
    };
    assert_eq!(rows.rows.len(), 2);
    assert_eq!(rows.rows[0][..3], [text("1"), text("茶壶 🫖"), text("12.5")]);
    assert_eq!(
        rows.rows[0][3],
        Cell::Binary {
            hex: "00FF10".to_owned(),
            size: 3
        }
    );
    assert_eq!(rows.rows[1][2], Cell::Nothing);
    assert_eq!(rows.fields[1].label, "name");

    // More than one wants to see, of everything.
    let limited = Query {
        rows: 1,
        text: 2,
        ..query("select name from goods order by id")
    };
    let outcome = bridge.execute("a", &limited).unwrap();
    let [Answer::Rows(rows)] = &outcome.answers[..] else {
        panic!()
    };
    assert!(rows.more);
    assert_eq!(
        rows.rows,
        [vec![Cell::Cut {
            text: "茶壶".to_owned(),
            length: Some(5)
        }]]
    );
    let photo = |bytes: u32| {
        let query = Query {
            bytes,
            ..query("select zeroblob(10000)")
        };
        match bridge.execute("a", &query).unwrap().answers.remove(0) {
            Answer::Rows(rows) => match &rows.rows[0][0] {
                Cell::Binary { hex, size } => (hex.len() / 2, *size),
                other => panic!("{other:?}"),
            },
            Answer::Count { .. } => panic!(),
        }
    };
    assert_eq!(photo(4096), (4096, 10_000));
    assert_eq!(photo(0), (10_000, 10_000));

    let wrong = bridge.execute("a", &query("select * from absent")).unwrap_err();
    assert_eq!(wrong.why, Why::Failed);
    assert!(wrong.message.contains("no such table"), "{wrong}");
    assert_eq!(
        bridge.execute("b", &query("select 1")).unwrap_err().why,
        Why::Gone
    );

    let columns = Question {
        what: "columns",
        name: Some("goods"),
        ..Question::default()
    };
    let names: Vec<String> = bridge
        .describe("a", columns)
        .unwrap()
        .by_name()
        .map(|c| c.text("COLUMN_NAME"))
        .collect();
    assert_eq!(names, ["id", "name", "price", "photo", "note"]);
}

#[test]
fn changes_are_made_together_or_not_at_all() {
    let (Some(jar), Some(bridge)) = (sqlite(), bridge()) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("shop.db");
    std::fs::write(&file, "").unwrap();
    bridge.open("a", &sqlite_opening(&jar, &file)).unwrap();
    let run = |sql: &str| bridge.execute("a", &query(sql)).unwrap();
    run("create table t (id integer primary key, name text)");
    run("insert into t (name) values ('a'), ('b')");
    let value = |how, jdbc_type, text: Option<&str>| Value {
        how,
        jdbc_type,
        text: text.map(str::to_owned),
    };
    let rename = |id: &str, name: Option<&str>| Change {
        sql: "update t set name = ? where id = ?".to_owned(),
        values: vec![
            value(How::Text, types::VARCHAR, name),
            value(How::Integer, types::INTEGER, Some(id)),
        ],
    };
    let names = || {
        let outcome = run("select coalesce(name, '-') from t order by id");
        let [Answer::Rows(rows)] = &outcome.answers[..] else {
            panic!()
        };
        rows.rows
            .iter()
            .map(|r| r[0].text().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let missed = bridge
        .change("a", &[rename("1", Some("x")), rename("7", Some("y"))])
        .unwrap_err();
    assert_eq!((missed.why, missed.code, missed.position), (Why::Count, 0, 1));
    assert_eq!(names(), ["a", "b"]);
    bridge
        .change("a", &[rename("1", Some("x")), rename("2", None)])
        .unwrap();
    assert_eq!(names(), ["x", "-"]);

    // What was not committed is gone.
    bridge.transaction("a", "manual").unwrap();
    run("delete from t");
    assert!(names().is_empty());
    bridge.transaction("a", "rollback").unwrap();
    bridge.transaction("a", "automatic").unwrap();
    assert_eq!(names().len(), 2);
}

#[test]
fn long_work_can_be_stopped_and_the_program_never_stays_behind() {
    let (Some(jar), Some(bridge)) = (sqlite(), bridge()) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("shop.db");
    std::fs::write(&file, "").unwrap();
    bridge.open("a", &sqlite_opening(&jar, &file)).unwrap();
    const ENDLESS: &str =
        "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";
    let start = Instant::now();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| bridge.execute("a", &query(ENDLESS)));
        std::thread::sleep(Duration::from_millis(300));
        bridge.cancel("a").unwrap();
        assert_eq!(running.join().unwrap().unwrap_err().why, Why::Cancelled);
    });
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(bridge.execute("a", &query("select 1")).is_ok(), "it goes on");

    // Someone who has seen enough does not have to wait for the rest.
    let many = Query {
        fetch: 100,
        ..query(
            "with recursive n(i) as (select 1 union all select i + 1 from n limit 3000000) select i, hex(randomblob(64)) from n",
        )
    };
    let mut seen = 0;
    let _ = bridge.stream("a", &many, &mut |item| {
        seen += u32::from(matches!(item, Item::Row(_)));
        seen < 100
    });
    assert_eq!(seen, 100);
    assert!(bridge.execute("a", &query("select 1")).is_ok());
    let start = Instant::now();
    drop(bridge);
    assert!(start.elapsed() < Duration::from_millis(450), "it ends by itself");
}

#[test]
fn a_driver_that_does_not_fit_is_told_apart() {
    let (Some(jar), Some(bridge)) = (sqlite(), bridge()) else {
        return;
    };
    let opening = Opening {
        jars: vec![jar],
        driver: "com.mysql.cj.jdbc.Driver".to_owned(),
        url: "jdbc:mysql://localhost/shop".to_owned(),
        ..Opening::default()
    };
    let failure = bridge.open("a", &opening).unwrap_err();
    assert_eq!(failure.why, Why::Driver);
    assert!(failure.to_string().contains("jdbc:mysql"), "{failure}");
}
