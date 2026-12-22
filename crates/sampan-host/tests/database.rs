//! Databases, from the line in `application.yml` to a changed row. They need a
//! JDK and the driver for SQLite, or a MySQL that is named in
//! `SAMPAN_TEST_MYSQL`. Without these the tests do nothing, unless
//! `SAMPAN_REQUIRE_JDBC` is set, as it is on the build server.

mod common;

use common::{World, provide_sqlite};
use sampan_host::{ErrorCode, Event};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const POM: &str =
    "<project><groupId>shop</groupId><artifactId>shop</artifactId><version>1</version></project>";
const CONFIG: &str = "spring:\n  datasource:\n    url: jdbc:sqlite:${db.file:shop.db}\n    driver-class-name: com.p6spy.engine.spy.P6SpyDriver\n";
const USER_JAVA: &str = "package shop.order.entity;\npublic class User {}\n";

const TABLES: &str = "
create table customer (id integer primary key, name varchar(20) not null, level int default 1);
create table \"order\" (
    id integer primary key,
    customer_id int not null references customer (id),
    total decimal(10, 2),
    note text
);
create index ix_total on \"order\" (total);
create view rich as select * from customer where level > 3;
insert into customer values (1, '张三', 1), (2, 'O''Neil', 5), (3, 'Li Si', null);
insert into \"order\" values (10, 1, 9.5, null), (11, 1, 20, 'fast'), (12, 2, 1, '😀');
";

#[test]
fn entities_get_a_package() {
    let config = ("app/src/main/resources/application.yml", CONFIG);
    let package = |more: &[(&str, &str)]| {
        let w = World::with(&[&[config], more].concat());
        let sources = w.call("database.list", json!({})).unwrap();
        let request = json!({ "source": sources["sources"][0]["id"], "table": "t_order" });
        let found = w.call("database.entityDefaults", request).unwrap();
        let folder = found["folder"].as_str().unwrap().replace('\\', "/");
        let module = folder
            .rsplit_once("/src/")
            .unwrap()
            .0
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned();
        (module, found["style"]["package"].as_str().unwrap().to_owned())
    };
    let is = |module: &str, package: &str| (module.to_owned(), package.to_owned());
    // Where the program has its database, below what its classes share.
    assert_eq!(package(&[]), is("app", "shop.app.entity"));
    let web = (
        "app/src/main/java/shop/web/Page.java",
        "package shop.web;\nclass Page {}\n",
    );
    assert_eq!(package(&[web]), is("app", "shop.entity"));
    // Next to the class that starts it, if there is one.
    let start = (
        "app/src/main/java/shop/app/Start.java",
        "package shop.app;\nimport org.springframework.boot.autoconfigure.SpringBootApplication;\n@SpringBootApplication\npublic class Start { public static void main(String[] args) {} }\n",
    );
    assert_eq!(package(&[web, start]), is("app", "shop.app.entity"));
    // With the others, wherever they are.
    let goods = (
        "core/src/main/java/shop/core/model/Goods.java",
        "package shop.core.model;\npublic class Goods {}\n",
    );
    assert_eq!(package(&[web, start, goods]), is("core", "shop.core.model"));
}

fn code(result: sampan_host::Result<Value>) -> ErrorCode {
    result.unwrap_err().code
}

/// All files below a folder.
fn files(root: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        if entry.path().is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.insert(entry.path());
        }
    }
    found
}

/// Runs all statements of a text, like the user interface does.
fn run_all(w: &World, source: &str, console: &str, text: &str, kind: &str) -> Vec<Value> {
    let found = w
        .call("database.statements", json!({ "text": text, "kind": kind }))
        .unwrap();
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut runs = Vec::new();
    for s in found.as_array().unwrap() {
        let at = s["from"].as_u64().unwrap() as usize..s["to"].as_u64().unwrap() as usize;
        runs.push(run(w, source, console, &String::from_utf16(&units[at]).unwrap()));
    }
    runs
}

fn run(w: &World, source: &str, console: &str, sql: &str) -> Value {
    let request = json!({ "source": source, "console": console, "sql": sql, "rows": 500 });
    w.call("database.execute", request).unwrap()
}

fn labels(list: &Value, name: &str) -> Vec<String> {
    let all = list.as_array().unwrap().iter();
    all.map(|v| v[name].as_str().unwrap().to_owned()).collect()
}

#[test]
fn generates_matching_mapper_files_only_from_the_checked_preview() {
    let w = World::project(&[
        ("pom.xml", POM),
        ("src/main/resources/application.yml", CONFIG),
        ("src/main/java/shop/order/entity/User.java", USER_JAVA),
        ("shop.db", ""),
    ]);
    if !provide_sqlite(&w) {
        return;
    }
    let before = files(&w.root);
    let source = w.call("database.list", json!({})).unwrap()["sources"][0]["id"].clone();
    w.call("database.connect", json!({ "source": source })).unwrap();
    let console = w
        .call("database.openConsole", json!({ "source": source, "schema": "" }))
        .unwrap();
    let path = console["path"].as_str().unwrap();
    run_all(&w, source.as_str().unwrap(), path, TABLES, "sqlite");
    let found = w
        .call(
            "database.entityDefaults",
            json!({ "source": source, "table": "order" }),
        )
        .unwrap();
    let mut request = json!({
        "source": source, "schema": "", "table": "order", "style": found["style"], "folder": found["folder"],
        "mapper": {
            "package": "shop.order.mapper",
            "resources": found["folders"][0]["resources"][0],
            "directory": "shop/order/mapper",
        },
    });
    let plan = w.call("database.entityFiles", request.clone()).unwrap();
    assert_eq!(plan.as_array().unwrap().len(), 3);
    assert!(
        plan[1]["text"]
            .as_str()
            .unwrap()
            .contains("interface OrderMapper")
    );
    assert_eq!(
        plan[2]["path"],
        w.path("src/main/resources/shop/order/mapper/OrderMapper.xml")
    );
    let xml = plan[2]["text"].as_str().unwrap();
    assert!(xml.contains("column=\"customer_id\" property=\"customerId\""));
    assert!(xml.contains("WHERE id = #{id}"));
    assert_eq!(files(&w.root), before);
    let mut outside = request.clone();
    outside["mapper"]["directory"] = json!("../escape");
    assert!(w.call("database.entityFiles", outside).is_err());
    request["expected"] = plan.clone();
    let mut stale = request.clone();
    stale["expected"][0]["text"] = json!("stale");
    assert_eq!(
        code(w.call("database.createEntityFiles", stale)),
        ErrorCode::Conflict
    );
    let conflict = plan[1]["path"].as_str().unwrap();
    std::fs::create_dir_all(Path::new(conflict).parent().unwrap()).unwrap();
    std::fs::write(conflict, "existing").unwrap();
    assert_eq!(
        code(w.call("database.createEntityFiles", request.clone())),
        ErrorCode::Conflict
    );
    assert_eq!(std::fs::read_to_string(conflict).unwrap(), "existing");
    assert!(!Path::new(plan[0]["path"].as_str().unwrap()).exists());
    std::fs::remove_file(conflict).unwrap();
    let done = w.call("database.createEntityFiles", request).unwrap();
    for draft in plan.as_array().unwrap() {
        assert_eq!(
            std::fs::read_to_string(draft["path"].as_str().unwrap()).unwrap(),
            draft["text"]
        );
    }
    assert_eq!(done["removed"], json!([]));
    let reversed = w.call("changes.undo", json!({ "undo": done["undo"] })).unwrap();
    assert_eq!(reversed["removed"], done["files"]);
    assert_eq!(files(&w.root), before);
}

#[test]
fn from_the_configuration_to_a_changed_row() {
    let mut w = World::project(&[
        ("pom.xml", POM),
        ("src/main/resources/application.yml", CONFIG),
        ("src/main/java/shop/order/entity/User.java", USER_JAVA),
        ("shop.db", ""),
    ]);
    if !provide_sqlite(&w) {
        return;
    }
    let before = files(&w.root);

    // The configuration says where it is.
    let list = w.call("database.list", json!({})).unwrap();
    let source = &list["sources"][0];
    assert_eq!(
        (source["name"].as_str(), source["kind"].as_str()),
        (Some("shop.db"), Some("sqlite"))
    );
    assert_eq!(source["origin"]["key"], "spring.datasource.url");
    assert_eq!(source["origin"]["line"], 2);
    let id = source["id"].as_str().unwrap().to_owned();
    assert_eq!(
        code(w.call("database.schemas", json!({ "source": id }))),
        ErrorCode::NotConnected
    );
    let about = w.call("database.connect", json!({ "source": id })).unwrap();
    assert_eq!(about["product"], "SQLite");

    // A console is a file outside of the project that can be read and written.
    let console = w
        .call("database.openConsole", json!({ "source": id, "schema": "" }))
        .unwrap();
    let path = console["path"].as_str().unwrap().to_owned();
    assert!(!Path::new(&path).starts_with(&w.root) && Path::new(&path).is_file());
    let again = w
        .call("database.openConsole", json!({ "source": id, "schema": "" }))
        .unwrap();
    assert_eq!(again, console, "there is one already");
    let save = json!({ "path": path, "text": TABLES, "encoding": "UTF-8", "expected": null });
    w.call("fs.write", save).unwrap();
    assert_eq!(
        w.call("fs.read", json!({ "path": path })).unwrap()["text"],
        TABLES
    );
    let settings = w.tmp.path().join("data/settings.json");
    assert_eq!(
        code(w.call("fs.read", json!({ "path": settings }))),
        ErrorCode::Forbidden
    );

    // Statements create tables, and everybody hears about them.
    let runs = run_all(&w, &id, &path, TABLES, "sqlite");
    assert_eq!(runs.len(), 6);
    assert!(runs.iter().all(|r| r["error"].is_null()), "{runs:?}");
    assert_eq!(runs[4]["outcome"]["answers"][0]["count"], 3);
    w.wait(|e| matches!(e, Event::DatabaseChanged { source, .. } if *source == id));
    let deadline = Instant::now() + Duration::from_secs(10);
    let tables = loop {
        let found = w
            .call("database.tables", json!({ "source": id, "schema": "" }))
            .unwrap();
        if found.as_array().unwrap().len() == 3 {
            break found;
        }
        assert!(Instant::now() < deadline, "{found}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(labels(&tables, "name"), ["customer", "order", "rich"]);
    let table = json!({ "source": id, "schema": "", "table": "order" });
    let detail = w.call("database.table", table.clone()).unwrap();
    assert_eq!(
        labels(&detail["table"]["columns"], "name"),
        ["id", "customer_id", "total", "note"]
    );
    assert_eq!(detail["identity"], json!(["id"]));
    assert_eq!(detail["keys"]["foreign"][0]["table"], "customer");
    assert_eq!(
        (&detail["isUnique"], &detail["isEditable"]),
        (&json!(true), &json!(true))
    );
    let definition = w.call("database.definition", table).unwrap();
    assert!(
        definition.as_str().unwrap().contains("INDEX ix_total on"),
        "{definition}"
    );

    // Rows come page by page.
    let page = |more: Value| {
        let mut request = json!({ "source": id, "schema": "", "table": "order", "limit": 2 });
        request
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        w.call("database.rows", request)
    };
    let first = page(json!({})).unwrap();
    assert_eq!(
        first["set"]["rows"],
        json!([["10", "1", "9.5", null], ["11", "1", "20", "fast"]])
    );
    assert_eq!(first["set"]["more"], true);
    assert_eq!(first["sql"], "SELECT * FROM \"order\" ORDER BY id LIMIT 2");
    let second = page(json!({ "offset": 2 })).unwrap();
    assert_eq!(
        (
            second["set"]["rows"].as_array().unwrap().len(),
            &second["set"]["more"]
        ),
        (1, &json!(false))
    );
    let sorted = page(json!({ "sort": [{ "column": "total", "descending": true }] })).unwrap();
    assert_eq!(sorted["set"]["rows"][0][0], "11");
    let chosen = page(json!({ "filter": "customer_id = 2" })).unwrap();
    assert_eq!(chosen["set"]["rows"], json!([["12", "2", "1", "😀"]]));
    assert_eq!(
        code(page(json!({ "filter": "1 = 1; drop table customer" }))),
        ErrorCode::Invalid
    );
    let wrong = page(json!({ "filter": "nothing = 1" })).unwrap_err();
    assert!(
        wrong.code == ErrorCode::Database && wrong.message.contains("nothing"),
        "{wrong}"
    );
    let count = json!({ "source": id, "schema": "", "table": "order", "filter": "total > 5" });
    assert_eq!(w.call("database.count", count).unwrap(), 2);

    // Changes are all made, or none.
    let edit = |edits: Value, preview: bool| {
        let request =
            json!({ "source": id, "schema": "", "table": "order", "edits": edits, "preview": preview });
        w.call("database.edit", request)
    };
    let value = |column: &str, value: &str| json!({ "column": column, "value": value });
    let edits = json!([
        { "kind": "update", "key": [value("id", "10")], "values": [value("note", "it's")] },
        { "kind": "insert", "values": [value("id", "13"), value("customer_id", "3")] },
        { "kind": "delete", "key": [value("id", "12")] },
    ]);
    let expected = json!([
        "UPDATE \"order\" SET note = 'it''s' WHERE id = 10",
        "INSERT INTO \"order\" (id, customer_id) VALUES (13, 3)",
        "DELETE FROM \"order\" WHERE id = 12",
    ]);
    assert_eq!(edit(edits.clone(), true).unwrap(), expected);
    assert_eq!(
        page(json!({})).unwrap()["set"],
        first["set"],
        "that was only a preview"
    );
    edit(edits, false).unwrap();
    let all = page(json!({ "limit": 0 })).unwrap();
    let rows = json!([
        ["10", "1", "9.5", "it's"],
        ["11", "1", "20", "fast"],
        ["13", "3", null, null]
    ]);
    assert_eq!(all["set"]["rows"], rows);
    let half = json!([
        { "kind": "update", "key": [value("id", "10")], "values": [value("note", "x")] },
        { "kind": "delete", "key": [value("id", "99")] },
    ]);
    let refused = edit(half, false).unwrap_err();
    assert_eq!(
        (refused.code, refused.message.as_str()),
        (ErrorCode::NotOneRow, "0")
    );
    assert_eq!(page(json!({ "limit": 0 })).unwrap()["set"]["rows"], rows);

    // What has been typed is understood.
    let cursor = |text: &str| {
        let offset = text.find('|').unwrap();
        let text = text.replace('|', "");
        json!({ "source": id, "kind": "sqlite", "schema": "", "text": text, "offset": offset })
    };
    let found = w
        .call("database.complete", cursor("select o.| from \"order\" o"))
        .unwrap();
    assert_eq!(labels(&found["items"], "label")[..2], ["id", "customer_id"]);
    // A condition is only about its table, and places are counted from where it begins.
    let mut condition = cursor("level > 1 an|");
    condition["table"] = json!("customer");
    let found = w.call("database.complete", condition).unwrap();
    assert_eq!((&found["from"], &found["to"]), (&json!(10), &json!(12)));
    let offered = labels(&found["items"], "label");
    assert!(offered.iter().any(|l| l == "and"), "{offered:?}");
    assert!(!offered.iter().any(|l| l.contains("table")), "{offered:?}");
    let meaning = w
        .call("database.meaning", cursor("select c.na|me from customer c"))
        .unwrap();
    assert_eq!(
        (&meaning["table"]["name"], &meaning["column"]["name"]),
        (&json!("customer"), &json!("name"))
    );

    // Mistakes are an answer too, and say where they are.
    let query = run(&w, &id, &path, "select * from customer where level is not null");
    assert_eq!(query["table"], json!({ "schema": "", "name": "customer" }));
    let wrong = run(&w, &id, &path, "select nme from customer");
    let error = &wrong["error"];
    assert!(error["message"].as_str().unwrap().contains("nme"), "{error}");
    assert_eq!(error["at"], json!([7, 10]));

    // Nothing is final before it is committed.
    let transaction = |what: &str| {
        w.call(
            "database.transaction",
            json!({ "source": id, "console": path, "what": what }),
        )
        .unwrap();
    };
    transaction("manual");
    let deleted = run(&w, &id, &path, "delete from customer where id = 3");
    assert_eq!(
        (&deleted["isManual"], &deleted["hasChanges"]),
        (&json!(true), &json!(true))
    );
    transaction("rollback");
    let left = run(&w, &id, &path, "select count(*) from customer");
    assert_eq!(left["outcome"]["answers"][0]["rows"], json!([["3"]]));
    assert_eq!(left["hasChanges"], false);
    transaction("automatic");

    // Files get their name once they are complete, and nothing is overwritten.
    let target = w.tmp.path().join("orders.csv");
    let export = |format: &str, path: &Path, overwrite: bool| {
        let request = json!({
            "task": 1, "rows": { "source": id, "schema": "", "table": "order" }, "sql": "", "console": "",
            "format": format, "withNames": true, "target": "\"order\"", "path": path, "overwrite": overwrite,
        });
        w.call("database.export", request)
    };
    let done = export("csv", &target, false).unwrap();
    assert_eq!((&done["rows"], &done["isCut"]), (&json!(3), &json!(false)));
    let text = std::fs::read_to_string(&target).unwrap();
    assert_eq!(
        text,
        "\u{feff}id,customer_id,total,note\r\n10,1,9.5,it's\r\n11,1,20,fast\r\n13,3,,\r\n"
    );
    assert_eq!(code(export("csv", &target, false)), ErrorCode::Exists);
    export("insert", &target, true).unwrap();
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(
        text.starts_with(
            "INSERT INTO \"order\" (id, customer_id, total, note) VALUES (10, 1, 9.5, 'it''s');\n"
        )
    );
    export("xlsx", &w.tmp.path().join("orders.xlsx"), false).unwrap();

    // What is no text is shown in part, and complete as soon as it counts.
    run(
        &w,
        &id,
        &path,
        "create table photo (id integer primary key, data blob)",
    );
    run(&w, &id, &path, "insert into photo values (1, zeroblob(10000))");
    let seen = run(&w, &id, &path, "select data from photo");
    let data = &seen["outcome"]["answers"][0]["rows"][0][0];
    assert_eq!(
        (data["hex"].as_str().unwrap().len(), &data["size"]),
        (2 * 4096, &json!(10_000))
    );
    let whole = json!({
        "source": id, "schema": "", "table": "photo", "column": "data", "key": [{ "column": "id", "value": "1" }],
    });
    let whole = w.call("database.value", whole).unwrap();
    assert_eq!(whole["hex"].as_str().unwrap().len(), 20_000);
    let target = w.tmp.path().join("photo.sql");
    let request = json!({
        "task": 2, "rows": { "source": id, "schema": "", "table": "photo" }, "sql": "", "console": "",
        "format": "insert", "withNames": true, "target": "photo", "path": target, "overwrite": false,
    });
    w.call("database.export", request).unwrap();
    let text = std::fs::read_to_string(&target).unwrap();
    assert_eq!(
        text,
        format!(
            "INSERT INTO photo (id, data) VALUES (1, X'{}');\n",
            "00".repeat(10_000)
        )
    );
    run(&w, &id, &path, "drop table photo");

    // A table becomes a class where the others are.
    let found = w
        .call(
            "database.entityDefaults",
            json!({ "source": id, "table": "order" }),
        )
        .unwrap();
    assert_eq!(found["style"]["package"], "shop.order.entity");
    let request = json!({
        "source": id, "schema": "", "table": "order", "style": found["style"], "folder": found["folder"],
    });
    let draft = w.call("database.entity", request).unwrap();
    assert!(
        draft["text"]
            .as_str()
            .unwrap()
            .contains("private Long customerId;"),
        "{draft}"
    );
    assert_eq!(
        draft["path"],
        w.path("src/main/java/shop/order/entity/Order.java")
    );

    // Who only wants to look changes nothing.
    let draft = json!({
        "id": id, "name": "shop", "url": source["url"], "user": "", "driver": source["driver"], "readOnly": true,
    });
    assert_eq!(
        w.call("database.test", json!({ "draft": draft })).unwrap()["product"],
        "SQLite"
    );
    assert_eq!(
        w.call("database.save", json!({ "draft": draft })).unwrap(),
        id.as_str()
    );
    let request = json!({ "source": id, "console": path, "sql": "delete from customer", "rows": 1 });
    assert_eq!(
        code(w.call("database.execute", request.clone())),
        ErrorCode::NotConnected
    );
    w.call("database.connect", json!({ "source": id })).unwrap();
    assert_eq!(code(w.call("database.execute", request)), ErrorCode::ReadOnly);
    let sources = w.call("database.list", json!({})).unwrap();
    assert_eq!(
        (
            &sources["sources"][0]["name"],
            &sources["sources"][0]["isChanged"]
        ),
        (&json!("shop"), &json!(true))
    );
    // Removed once, it is as it was found. Twice, it is out of sight.
    for (name, left) in [("shop.db", 1), ("", 0)] {
        w.call("database.remove", json!({ "source": id })).unwrap();
        let list = w.call("database.list", json!({})).unwrap();
        assert_eq!(list["sources"].as_array().unwrap().len(), left);
        assert_eq!(list["sources"][0]["name"].as_str().unwrap_or(""), name);
    }
    w.call("database.showHidden", json!({})).unwrap();

    let renamed = w
        .call("database.renameConsole", json!({ "path": path, "name": "a/b" }))
        .unwrap();
    assert_eq!(
        (&renamed["name"], &renamed["target"]["source"]),
        (&json!("a b"), &json!(id))
    );
    assert_eq!(files(&w.root), before, "nothing is left in the project");
}

#[test]
fn addresses_that_do_not_work_say_why() {
    let w = World::project(&[
        ("pom.xml", POM),
        ("src/main/resources/application.yml", CONFIG),
        (
            "src/main/resources/application-prod.yml",
            "spring.datasource:\n  url: jdbc:mysql://${DB_HOST}:3306/shop\n  username: app\n  password: ENC(abc)\n",
        ),
    ]);
    if !provide_sqlite(&w) {
        return;
    }
    let list = w.call("database.list", json!({})).unwrap();
    assert_eq!(labels(&list["sources"], "name"), ["shop.db", "shop"]);
    let prod = &list["sources"][1];
    assert_eq!(
        (&prod["readOnly"], &prod["password"]),
        (&json!(true), &json!("encrypted"))
    );
    assert_eq!(prod["missing"], json!(["DB_HOST"]));

    let connect = |source: &Value| {
        w.call("database.connect", json!({ "source": source["id"] }))
            .unwrap_err()
    };
    // A file that is not there is not made.
    let missing = connect(&list["sources"][0]);
    assert_eq!(missing.code, ErrorCode::Database, "{missing}");
    assert!(!w.root.join("shop.db").exists());
    assert_eq!(connect(prod).code, ErrorCode::NeedsPassword);
    let typed = json!({ "source": prod["id"], "password": "x" });
    let nowhere = w.call("database.connect", typed).unwrap_err();
    assert_eq!(
        (nowhere.code, nowhere.message.as_str()),
        (ErrorCode::NoValue, "DB_HOST")
    );

    let draft = |url: &str| json!({ "draft": { "url": url } });
    let status = w
        .call("database.driver", draft("jdbc:dm://localhost:5236"))
        .unwrap();
    assert!(
        status["download"].as_str().unwrap().starts_with("com.dameng:"),
        "{status}"
    );
    let parts = w
        .call(
            "database.address",
            json!({ "url": "jdbc:postgresql://db/shop?ssl=true" }),
        )
        .unwrap();
    assert_eq!(parts["address"]["host"], "db");
    assert_eq!(parts["driver"], "org.postgresql.Driver");
    let back = w
        .call("database.address", json!({ "address": parts["address"] }))
        .unwrap();
    assert_eq!(back["url"], "jdbc:postgresql://db:5432/shop?ssl=true");
}

#[test]
fn a_server_wants_to_know_who_is_there() {
    let Ok(url) = std::env::var("SAMPAN_TEST_MYSQL") else {
        return;
    };
    let w = World::project(&[("pom.xml", POM)]);
    let (address, query) = url.split_once('?').unwrap();
    let option = |name: &str| {
        let found = query
            .split('&')
            .find_map(|o| o.strip_prefix(name)?.strip_prefix('='));
        found.unwrap_or_default().to_owned()
    };
    let (user, password) = (option("user"), option("password"));
    let jar = std::env::var("SAMPAN_TEST_MYSQL_JAR").ok();
    let draft = json!({ "draft": {
        "name": "test", "url": format!("{address}?allowPublicKeyRetrieval=true"), "user": user,
        "jars": jar.into_iter().collect::<Vec<_>>(),
    }});
    let id = w.call("database.save", draft).unwrap();
    let connect =
        |password: Option<&str>| w.call("database.connect", json!({ "source": id, "password": password }));
    assert_eq!(code(connect(None)), ErrorCode::NeedsPassword);
    assert_eq!(code(connect(Some("wrong"))), ErrorCode::NeedsPassword);
    assert_eq!(connect(Some(&password)).unwrap()["product"], "MySQL");
    let list = w.call("database.list", json!({})).unwrap();
    assert_eq!(list["sources"][0]["password"], "typed");
    let settings = std::fs::read_to_string(w.tmp.path().join("data/settings.json")).unwrap();
    assert!(!settings.contains(&password), "passwords are not in the settings");

    // Names without a schema follow `USE`, and another session is not touched.
    let id = id.as_str().unwrap();
    let home = list["sources"][0]["connection"]["home"]
        .as_str()
        .unwrap()
        .to_owned();
    let moved = run(&w, id, "a.sql", "use information_schema");
    assert_eq!(moved["schema"], "information_schema");
    let request = json!({
        "source": id, "console": "a.sql", "schema": "information_schema", "rows": 1,
        "sql": "select table_name from tables where table_schema = :schema",
        "values": { "schema": "information_schema" },
    });
    let named = w.call("database.execute", request).unwrap();
    assert!(named["error"].is_null(), "{named}");
    assert_eq!(named["outcome"]["answers"][0]["more"], true);
    assert_eq!(run(&w, id, "b.sql", "select database()")["schema"], home.as_str());

    // A slow statement is stopped, and the session lives on.
    let host = w.host.clone();
    let cancel = json!({ "project": w.id, "source": id, "console": "a.sql" });
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        host.call("database.cancel", &cancel).unwrap();
    });
    let start = Instant::now();
    run(&w, id, "a.sql", "select sleep(20)");
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(run(&w, id, "a.sql", "select 1")["error"].is_null());

    // The server closes a connection, and nobody notices.
    let own = run(&w, id, "a.sql", "select connection_id()");
    let number = own["outcome"]["answers"][0]["rows"][0][0]
        .as_str()
        .unwrap()
        .to_owned();
    run(&w, id, "b.sql", &format!("kill {number}"));
    let after = run(&w, id, "a.sql", "select connection_id()");
    assert!(after["error"].is_null(), "{after}");
    assert_ne!(after["outcome"]["answers"][0]["rows"][0][0], number.as_str());
}
