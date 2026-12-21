//! What real drivers say about real tables.

mod common;

use common::*;
use sampan_database::Kind;
use sampan_database::bridge::Query;
use sampan_database::structure::{Inspector, TableKind};

#[test]
fn sqlite_tells_its_structure() {
    let (Some(jar), Some(bridge)) = (sqlite(), bridge()) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("shop.db");
    std::fs::write(&file, "").unwrap();
    bridge.open("a", &sqlite_opening(&jar, &file)).unwrap();
    for sql in [
        "create table user (id integer primary key autoincrement, name varchar(20) not null default 'x', price decimal(10,2))",
        "create table users (id integer)",
        "create table order_item (order_id int, line int, user_id int references user (id), primary key (order_id, line))",
        "create table order1item (wrong int)",
        "create unique index uk_name on user (name)",
        "create view names as select name from user",
    ] {
        let query = Query {
            sql: sql.to_owned(),
            ..Query::default()
        };
        bridge.execute("a", &query).unwrap();
    }
    let inspector = Inspector {
        bridge: &bridge,
        session: "a",
        kind: Kind::Sqlite,
        catalog: "",
    };
    assert_eq!(inspector.schemas().unwrap(), [""]);
    let tables = inspector.tables("").unwrap();
    let names: Vec<_> = tables.iter().map(|t| (t.name.as_str(), t.kind)).collect();
    assert_eq!(
        names,
        [
            ("order1item", TableKind::Table),
            ("order_item", TableKind::Table),
            ("user", TableKind::Table),
            ("users", TableKind::Table),
            ("names", TableKind::View)
        ]
    );
    let all = inspector.columns("", None).unwrap();
    assert_eq!(all.len(), 5, "{all:?}");
    let one = inspector
        .columns("", Some("user"))
        .unwrap()
        .remove("user")
        .unwrap();
    let id = &one[0];
    assert!(id.key && id.counts, "{id:?}");
    let name = &one[1];
    assert!(!name.nullable && !name.key);
    assert_eq!(name.default.as_deref(), Some("'x'"));
    assert_eq!(one[2].type_name, "decimal(10,2)");
    let items = inspector.columns("", Some("order_item")).unwrap();
    assert_eq!(items.len(), 1, "the underscore stands for itself");

    let keys = inspector.keys("", "order_item").unwrap();
    assert_eq!(keys.primary, ["order_id", "line"]);
    assert_eq!(keys.foreign[0].columns, ["user_id"]);
    assert_eq!(
        (keys.foreign[0].table.as_str(), keys.foreign[0].to.join(",")),
        ("user", "id".to_owned())
    );
    let keys = inspector.keys("", "user").unwrap();
    assert!(
        keys.indexes.iter().any(|i| i.unique && i.columns == ["name"]),
        "{keys:?}"
    );
    assert_eq!(keys.referring[0].table, "order_item");
    let links = inspector.links("");
    assert_eq!(links.len(), 1);
    assert_eq!(
        (links[0].table.as_str(), links[0].key.table.as_str()),
        ("order_item", "user")
    );
    assert_eq!(
        (&links[0].key.columns, &links[0].key.to),
        (&vec!["user_id".to_owned()], &vec!["id".to_owned()])
    );
}
