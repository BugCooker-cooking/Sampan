//! MySQL has answers of its own to most questions. These tests need a server,
//! see `common::mysql`, and do nothing without one.

mod common;

use common::*;
use sampan_database::bridge::Query;
use sampan_database::rows::{Answer, Cell, Sense};
use sampan_database::structure::{Inspector, TableKind};
use sampan_database::{Kind, Why};
use std::time::{Duration, Instant};

const SHOP: &str = include_str!("shop.mysql.sql");

fn text(text: &str) -> Cell {
    Cell::Text(text.to_owned())
}

#[test]
fn every_driver_gives_the_same_answers() {
    for opening in mysql() {
        let bridge = bridge().unwrap();
        let about = bridge.open("a", &opening).unwrap();
        println!("{about:?}");
        assert_eq!(about.product, "MySQL");
        run_script(&bridge, "a", SHOP, Kind::Mysql);
        let schema = about.catalog.as_str();
        let inspector = Inspector {
            bridge: &bridge,
            session: "a",
            kind: Kind::Mysql,
            catalog: schema,
        };
        assert!(inspector.schemas().unwrap().iter().any(|s| s == schema));
        let tables = inspector.tables(schema).unwrap();
        let names: Vec<_> = tables
            .iter()
            .map(|t| (t.name.as_str(), t.kind, t.comment.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("no_key", TableKind::Table, ""),
                ("t_order", TableKind::Table, "订单"),
                ("t_order_item", TableKind::Table, ""),
                ("t_user", TableKind::Table, "用户"),
                ("v_paid", TableKind::View, "")
            ]
        );
        let all = inspector.columns(schema, None).unwrap();
        assert_eq!(all.len(), 5);
        let user = &all["t_user"];
        let column = |name: &str| user.iter().find(|c| c.name == name).unwrap();
        let id = column("id");
        assert!(id.key && id.counts && !id.nullable && id.type_name == "bigint unsigned");
        assert_eq!(id.comment, "用户编号");
        assert_eq!(column("level").default.as_deref(), Some("'normal'"));
        assert_eq!(column("created_at").default.as_deref(), Some("CURRENT_TIMESTAMP"));
        assert_eq!(column("status").default.as_deref(), Some("1"));
        assert_eq!(column("status").sense, Sense::Number);
        assert_eq!(column("profile").sense, Sense::Json);
        assert!(column("shout").computed && !column("phone").computed);

        let keys = inspector.keys(schema, "t_order").unwrap();
        assert_eq!(keys.primary, ["id"]);
        assert_eq!(keys.foreign.len(), 1);
        assert_eq!(
            (keys.foreign[0].table.as_str(), keys.foreign[0].schema.as_str()),
            ("t_user", schema)
        );
        assert!(
            keys.indexes
                .iter()
                .any(|i| !i.unique && i.columns == ["user_id", "order_no"])
        );
        let keys = inspector.keys(schema, "t_user").unwrap();
        assert_eq!(keys.referring[0].table, "t_order");
        assert_eq!(keys.referring[0].columns, ["user_id"]);

        let links = inspector.links(schema);
        assert_eq!(links.len(), 1);
        assert_eq!(
            (links[0].table.as_str(), links[0].key.table.as_str()),
            ("t_order", "t_user")
        );

        let query = |sql: &str| Query {
            sql: sql.to_owned(),
            is_query: true,
            ..Query::default()
        };
        let rows = |sql: &str| match bridge.execute("a", &query(sql)).unwrap().answers.remove(0) {
            Answer::Rows(rows) => rows,
            Answer::Count { .. } => panic!(),
        };
        let found = rows("select * from t_order order by id");
        let row = |i: usize| -> Vec<(&str, Cell)> {
            let cells = found.rows[i].iter().cloned();
            found.fields.iter().map(|f| f.label.as_str()).zip(cells).collect()
        };
        for (name, cell) in row(0) {
            println!("{name:10} {cell:?}");
        }
        let value = |i: usize, name: &str| row(i).into_iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(value(0, "amount"), text("10.00"));
        assert_eq!(value(0, "remark"), text("第一行\n第二行"));
        assert_eq!(value(0, "year_of"), text("2024"));
        assert_eq!(
            value(0, "raw_data"),
            Cell::Binary {
                hex: "DEADBEEF".to_owned(),
                size: 4
            }
        );
        assert_eq!(
            value(0, "odd"),
            text("0000-00-00 00:00:00"),
            "such a day was never"
        );
        assert_eq!(value(1, "odd"), text("2024-02-29 08:00:00"));
        assert_eq!(value(0, "ratio"), text("0.1"));
        assert_eq!(value(0, "paid"), text("1"));
        assert_eq!(value(0, "flags"), text("5"));
        assert_eq!(
            (found.fields[0].table.as_str(), found.fields[0].schema.as_str()),
            ("t_order", schema)
        );

        let users = rows(
            "select user_name, nick_name as nick, profile, status, birthday, created_at from t_user order by id",
        );
        assert_eq!(users.rows[2][..2], [text("wang\\wu"), text("O'Neil")]);
        assert_eq!(users.rows[1][1], text("李四 🚣"));
        assert_eq!(
            (users.rows[0][3].clone(), users.rows[0][4].clone()),
            (text("1"), text("1990-01-02"))
        );
        let created = users.rows[0][5].text().unwrap();
        assert_eq!(created.len(), "2024-01-01 00:00:00".len(), "{created}");
        assert_eq!(
            (users.fields[1].label.as_str(), users.fields[1].name.as_str()),
            ("nick", "nick_name")
        );

        // A statement that takes long can be stopped, and one after it works.
        let start = Instant::now();
        std::thread::scope(|scope| {
            let running = scope.spawn(|| bridge.execute("a", &query("select sleep(20)")));
            std::thread::sleep(Duration::from_millis(400));
            bridge.cancel("a").unwrap();
            let stopped = running.join().unwrap();
            println!("{stopped:?}");
            assert!(start.elapsed() < Duration::from_secs(5));
        });
        assert!(bridge.execute("a", &query("select 1")).is_ok());

        let wrong = bridge.execute("a", &query("selct 1")).unwrap_err();
        assert_eq!((wrong.why, wrong.code), (Why::Failed, 1064));
    }
}
