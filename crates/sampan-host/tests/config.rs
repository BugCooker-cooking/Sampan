//! `application.yml` and `application.properties`: what can be written, what
//! a key means, where it is read, and what is wrong.

mod common;

use common::World;
use serde_json::{Value, json};

const YML: &str = "app/src/main/resources/application.yml";
const PROPERTIES: &str = "app/src/main/resources/application.properties";
const JWT: &str = "app/src/main/java/shop/app/Jwt.java";

/// What a jar of Spring Boot would say, kept in the project for the test.
const METADATA: &str = r#"{
  "groups": [{"name": "server", "type": "org.acme.ServerProperties", "sourceType": "org.acme.ServerProperties"}],
  "properties": [
    {"name": "server.port", "type": "java.lang.Integer", "description": "Server HTTP port.", "sourceType": "org.acme.ServerProperties", "defaultValue": 8080},
    {"name": "server.address", "type": "java.net.InetAddress", "sourceType": "org.acme.ServerProperties"},
    {"name": "server.compression.enabled", "type": "java.lang.Boolean", "defaultValue": false},
    {"name": "logging.level", "type": "java.util.Map<java.lang.String,java.lang.String>", "description": "Log levels."},
    {"name": "logging.file", "type": "java.lang.String", "deprecated": true, "deprecation": {"level": "error", "replacement": "logging.file.name"}},
    {"name": "logging.file.name", "type": "java.lang.String"},
    {"name": "logging.path", "type": "java.lang.String", "deprecated": true, "deprecation": {"replacement": "logging.file.path", "reason": "One setting for the file."}},
    {"name": "logging.pattern.console", "type": "java.lang.String", "description": "The pattern of lines."},
    {"name": "spring.profiles.active", "type": "java.util.List<java.lang.String>"},
    {"name": "spring.task.unit", "type": "java.util.concurrent.TimeUnit"}
  ],
  "hints": [
    {"name": "logging.level.keys", "values": [{"value": "root", "description": "The root logger."}], "providers": [{"name": "logger-name"}]},
    {"name": "logging.level.values", "values": [{"value": "debug"}, {"value": "info"}]},
    {"name": "spring.profiles.active", "providers": [{"name": "spring-profile-name"}]}
  ]
}"#;

const SHOP: &str = "package shop.app;

import java.time.Duration;
import java.util.concurrent.TimeUnit;
import org.springframework.boot.context.properties.ConfigurationProperties;

@ConfigurationProperties(prefix = \"shop\")
public class ShopProperties {
    /** The name on the sign. */
    private String name = \"Sampan\";
    private int maxOrders = 10;
    private boolean open;
    private Duration timeout = Duration.ofSeconds(30);
    private TimeUnit unit = TimeUnit.SECONDS;
    private final Pool pool = new Pool();

    public static class Pool {
        /** How many at once. */
        private int size = 4;
    }
}
";

const JWT_CODE: &str = "package shop.app;

import org.springframework.beans.factory.annotation.Value;

public class Jwt {
    @Value(\"${jwt.secret:changeit}\")
    private String secret;
    @Value(\"${jwt.ttl:3600}\") private long ttl;
}
";

fn world() -> World {
    World::with(&[
        (
            "app/src/main/resources/META-INF/additional-spring-configuration-metadata.json",
            METADATA,
        ),
        ("app/src/main/java/shop/app/ShopProperties.java", SHOP),
        (JWT, JWT_CODE),
        (
            YML,
            "server:\n  port: 8080\nshop:\n  name: Corner\njwt:\n  secret: abc\n",
        ),
        (
            "app/src/main/resources/application-dev.yml",
            "server:\n  port: 9090\n",
        ),
    ])
}

/// Asks at `‸` in a text that need not be saved.
fn ask(w: &World, method: &str, path: &str, marked: &str) -> Value {
    let offset = marked[..marked.find('‸').unwrap()].encode_utf16().count();
    let text = marked.replace('‸', "");
    w.call(
        method,
        json!({ "path": w.path(path), "text": text, "offset": offset }),
    )
    .unwrap()
}

fn labels(found: &Value) -> Vec<String> {
    found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_owned())
        .collect()
}

fn item<'v>(found: &'v Value, label: &str) -> &'v Value {
    let items = found["items"].as_array().unwrap();
    items
        .iter()
        .find(|i| i["label"] == label)
        .unwrap_or_else(|| panic!("{label} is offered: {:?}", labels(found)))
}

#[test]
fn keys_come_from_the_jars_and_the_code() {
    let w = world();
    let found = ask(&w, "config.complete", YML, "server:\n  port: 8080\nsh‸");
    let name = item(&found, "shop.name");
    assert_eq!(name["detail"], "String");
    assert_eq!(name["description"], "The name on the sign.");
    assert_eq!(name["defaultValue"], "Sampan");
    assert_eq!(name["insert"], "shop:\n  name: ");
    assert_eq!(item(&found, "shop.pool.size")["defaultValue"], "4");
    assert_eq!(item(&found, "shop.timeout")["defaultValue"], "30s");
    assert_eq!(item(&found, "shop.unit")["defaultValue"], "seconds");
    assert_eq!(item(&found, "shop.max-orders")["detail"], "int");
    assert_eq!(found["from"], 21);

    // Into the keys that are already there, since YAML must not have them twice.
    let text = "server:\n  port: 8080\nshop:\n  name: x\njwt:\n  secret: y\npool‸";
    let found = ask(&w, "config.complete", YML, text);
    let size = item(&found, "shop.pool.size");
    assert_eq!(size["insert"], "");
    assert_eq!(size["elsewhere"]["text"], "\n  pool:\n    size: ");
    let at = size["elsewhere"]["at"].as_u64().unwrap() as usize;
    assert!(text[..at].ends_with("name: x"), "{at}");

    // What is set already is not offered again.
    let found = ask(&w, "config.complete", YML, "shop:\n  name: x\n  ‸");
    let offered = labels(&found);
    assert!(
        offered.contains(&"pool.size".to_owned()) && !offered.contains(&"name".to_owned()),
        "{offered:?}"
    );

    // `@Value` makes a key known too.
    let found = ask(&w, "config.complete", YML, "jw‸");
    assert_eq!(item(&found, "jwt.ttl")["defaultValue"], "3600");
    assert_eq!(item(&found, "jwt.ttl")["detail"], "long");
}

#[test]
fn values_come_from_types_and_hints() {
    let w = world();
    let values = |marked: &str| labels(&ask(&w, "config.complete", YML, marked));
    assert_eq!(values("shop:\n  open: ‸"), ["true", "false"]);
    assert!(values("spring:\n  profiles:\n    active: ‸").contains(&"dev".to_owned()));
    assert_eq!(values("logging:\n  level:\n    shop.app: ‸"), ["debug", "info"]);
    let loggers = values("logging:\n  level:\n    ‸");
    for logger in ["root", "shop.app", "shop.core"] {
        assert!(loggers.contains(&logger.to_owned()), "{loggers:?}");
    }
    let found = ask(&w, "config.complete", YML, "logging:\n  level:\n    ‸");
    assert_eq!(item(&found, "root")["description"], "The root logger.");
    assert_eq!(item(&found, "root")["insert"], "root: ");
    assert_eq!(item(&found, "root")["hasValues"], true);
    if w.has_jdk() {
        assert_eq!(values("shop:\n  unit: minu‸"), ["minutes"]);
        assert!(values("spring:\n  task:\n    unit: ‸").contains(&"seconds".to_owned()));
    }
}

#[test]
fn mistakes_are_marked_where_everything_is_known() {
    let w = world();
    let text = "server:\n  port: abc\n  prot: 1\n  compression:\n    enabld: true\nshop:\n  open: maybe\n  name: a\n  name: b\n  unit: minutez\napp:\n  anything: 1\nlogging:\n  file: x\n  path: y\n  level:\n    shop: loud\n---\nserver:\n  port: ${PORT:80}\n";
    let problems = w
        .call(
            "config.problems",
            json!({ "path": w.path(YML), "text": text, "offset": 0 }),
        )
        .unwrap();
    let mut found: Vec<(String, String, String)> = problems
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let line = text
                .lines()
                .nth(p["span"]["line"].as_u64().unwrap() as usize)
                .unwrap();
            (
                p["kind"].as_str().unwrap().to_owned(),
                line.trim().to_owned(),
                p["detail"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    if !w.has_jdk() {
        found.retain(|p| p.0 != "notOneOf");
    }
    let mut wanted = vec![
        ("notNumber", "port: abc", ""),
        ("unknown", "prot: 1", ""),
        ("notBoolean", "open: maybe", ""),
        ("duplicate", "name: b", ""),
        (
            "notOneOf",
            "unit: minutez",
            "nanoseconds, microseconds, milliseconds, seconds, minutes, hours, days",
        ),
        ("removed", "file: x", "logging.file.name"),
        ("deprecated", "path: y", "logging.file.path"),
    ];
    if !w.has_jdk() {
        wanted.retain(|p| p.0 != "notOneOf");
    }
    let wanted: Vec<_> = wanted
        .into_iter()
        .map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()))
        .collect();
    assert_eq!(found, wanted);
    let duplicate = &problems.as_array().unwrap()[3];
    assert_eq!(duplicate["isError"], true);
}

#[test]
fn keys_lead_to_the_code_and_back() {
    let w = world();
    let hover = w.at("java.hover", YML, "  po|rt: 8080");
    assert_eq!(hover["signature"], "server.port: Integer");
    assert_eq!(hover["defaultValue"], "8080");
    assert_eq!(hover["doc"], "Server HTTP port.");
    let hover = w.at("java.hover", YML, "  na|me: Corner");
    assert_eq!(hover["container"], "ShopProperties.java");
    assert_eq!(hover["deprecated"], Value::Null);

    let found = w.at("java.definition", YML, "  na|me: Corner");
    assert!(
        found[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("ShopProperties.java"),
        "{found}"
    );
    assert_eq!(found[0]["span"]["line"], 9);
    let found = w.at("java.definition", YML, "  sec|ret: abc");
    assert!(
        found[0]["path"].as_str().unwrap().ends_with("Jwt.java"),
        "{found}"
    );
    assert_eq!(found[0]["span"]["line"], 5);

    // From the code to where the key is set.
    let found = w.at("java.definition", JWT, "${jwt.sec|ret");
    assert_eq!(found.as_array().unwrap().len(), 1, "{found}");
    assert!(
        found[0]["path"].as_str().unwrap().ends_with("application.yml"),
        "{found}"
    );
    assert_eq!(found[0]["span"]["line"], 5);
    let hover = w.at("java.hover", JWT, "${jwt.t|tl");
    assert_eq!(hover["signature"], "jwt.ttl: long");

    let usages = w.at("java.references", YML, "  sec|ret: abc");
    assert_eq!(usages["title"], "jwt.secret");
    let mut paths: Vec<_> = usages["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            m["path"]
                .as_str()
                .unwrap()
                .rsplit(['/', '\\'])
                .next()
                .unwrap()
                .to_owned()
        })
        .collect();
    paths.sort();
    assert_eq!(paths, ["Jwt.java", "application.yml"]);
}

#[test]
fn deprecated_keys_come_last_and_say_what_to_use() {
    let w = world();
    let found = ask(&w, "config.complete", YML, "logging.pa‸");
    assert_eq!(labels(&found), ["logging.pattern.console", "logging.path"]);
    let path = item(&found, "logging.path");
    assert_eq!(path["deprecated"], "logging.file.path");
    assert_eq!(path["description"], "One setting for the file.");
    assert_eq!(item(&found, "logging.pattern.console")["deprecated"], Value::Null);
    let hover = ask(&w, "java.hover", YML, "logging:\n  pa‸th: x\n");
    assert_eq!(hover["deprecated"], "logging.file.path");
    assert_eq!(hover["doc"], "One setting for the file.");
}

#[test]
fn java_completes_keys_in_placeholders() {
    let w = world();
    let marked = JWT_CODE.replace("${jwt.ttl:3600}", "${sh‸");
    let found = ask(&w, "java.complete", JWT, &marked);
    let name = item(&found, "shop.name");
    assert_eq!(name["kind"], "property");
    assert_eq!(name["detail"], "String");
    assert!(labels(&found).contains(&"shop.pool.size".to_owned()));
}

#[test]
fn properties_files_work_the_same() {
    let w = world();
    let found = ask(&w, "config.complete", PROPERTIES, "server.port=80\nsh‸");
    assert_eq!(item(&found, "shop.name")["insert"], "shop.name=");
    assert!(!labels(&found).contains(&"server.port".to_owned()));
    let found = ask(&w, "config.complete", PROPERTIES, "logging.level.sh‸");
    assert!(
        labels(&found).contains(&"logging.level.shop.app".to_owned()),
        "{:?}",
        labels(&found)
    );
    assert_eq!(
        labels(&ask(&w, "config.complete", PROPERTIES, "shop.open=‸")),
        ["true", "false"]
    );
    let problems = w
        .call(
            "config.problems",
            json!({ "path": w.path(PROPERTIES), "text": "server.port=abc\nserver.port=1\nserver.prot=2\n", "offset": 0 }),
        )
        .unwrap();
    let kinds: Vec<_> = problems
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["notNumber", "duplicate", "unknown"]);
}
