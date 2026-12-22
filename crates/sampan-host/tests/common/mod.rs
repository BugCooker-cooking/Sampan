//! A small Maven project that is opened through the same interface the app
//! uses. Building needs a JDK. Without one the tests that need it do nothing,
//! unless `SAMPAN_REQUIRE_JDK` is set, as it is on the build server.

#![allow(dead_code)]

use sampan_host::{Dirs, Event, Host};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub struct World {
    pub tmp: tempfile::TempDir,
    pub root: PathBuf,
    pub host: Host,
    pub events: Receiver<Event>,
    pub id: u32,
}

pub const PARENT: &str = r#"<project><groupId>shop</groupId><artifactId>shop</artifactId><version>1.2</version><packaging>pom</packaging>
  <modules><module>core</module><module>app</module></modules>
  <properties><maven.compiler.source>1.8</maven.compiler.source><maven.compiler.target>1.8</maven.compiler.target><stage>dev</stage></properties>
</project>"#;
pub const CORE: &str = "<project><parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1.2</version></parent><artifactId>core</artifactId></project>";
pub const APP: &str = r#"<project><parent><groupId>shop</groupId><artifactId>shop</artifactId><version>1.2</version></parent><artifactId>app</artifactId>
  <dependencies><dependency><groupId>shop</groupId><artifactId>core</artifactId><version>1.2</version></dependency></dependencies>
  <build><resources><resource><directory>src/main/resources</directory><filtering>true</filtering></resource></resources></build></project>"#;

pub const PRICE: &str = "package shop.core;\npublic class Price {\n    public static final int LIMIT = 10;\n    private final int cents;\n    public Price(int cents) { this.cents = cents; }\n    /** The amount in <b>cents</b>. */\n    public int cents() { return cents; }\n}\n";
pub const SERVICE: &str =
    "package shop.core;\npublic interface Greeter {\n    String greet(String name);\n}\n";
pub const MAIN: &str = "package shop.app;\n\nimport shop.core.Greeter;\nimport shop.core.Price;\n\npublic class Main implements Greeter {\n    public String greet(String name) { return \"你好 \" + name; }\n    public static void main(String[] args) throws Exception {\n        System.out.println(new Main().greet(\"Sampan\") + \" \" + new Price(42).cents() + \" of \" + Price.LIMIT);\n        if (args.length > 0) Thread.sleep(60000);\n    }\n}\n";
pub const OTHER: &str = "package shop.app;\nclass Other { int twice(int n) { return n * 2; } }\n";

impl World {
    pub fn open() -> Self {
        Self::with(&[])
    }

    /// Opens the project with more files than usual.
    pub fn with(more: &[(&str, &str)]) -> Self {
        let usual = [
            ("pom.xml", PARENT),
            ("core/pom.xml", CORE),
            ("app/pom.xml", APP),
            ("core/src/main/java/shop/core/Price.java", PRICE),
            ("core/src/main/java/shop/core/Greeter.java", SERVICE),
            ("app/src/main/java/shop/app/Main.java", MAIN),
            ("app/src/main/java/shop/app/Other.java", OTHER),
            (
                "app/src/main/resources/app.properties",
                "stage=${stage}\nversion=${project.version}\n",
            ),
            (
                "app/src/main/resources/mapper/GreeterMapper.xml",
                "<mapper namespace=\"shop.core.Greeter\">\n  <select id=\"greet\" resultType=\"shop.core.Price\"/>\n</mapper>",
            ),
        ];
        let all: Vec<(&str, &str)> = usual.iter().chain(more).copied().collect();
        Self::project(&all)
    }

    /// Opens a project that is made of these files only.
    pub fn project(files: &[(&str, &str)]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let (send, events) = channel();
        let dirs = Dirs {
            data: tmp.path().join("data"),
            cache: tmp.path().join("cache"),
        };
        let host = Host::new(dirs, move |e| {
            let _ = send.send(e);
        });
        let opened = host.call("project.open", &json!({ "path": root })).unwrap();
        let mut world = World {
            tmp,
            // Use the host's path just like the desktop does. Windows canonical paths
            // can otherwise have a verbatim prefix that the project root lacks.
            root: PathBuf::from(opened["root"].as_str().unwrap()),
            host,
            events,
            id: opened["id"].as_u64().unwrap() as u32,
        };
        world.wait(|e| matches!(e, Event::ProjectStatus { status } if !status.loading));
        world
    }

    pub fn wait(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).expect("the event arrives in time");
            if wanted(&event) {
                return event;
            }
        }
    }

    pub fn call(&self, method: &str, mut params: Value) -> sampan_host::Result<Value> {
        params["project"] = json!(self.id);
        self.host.call(method, &params)
    }

    pub fn path(&self, path: &str) -> String {
        self.root
            .join(path.replace('/', std::path::MAIN_SEPARATOR_STR))
            .to_string_lossy()
            .into_owned()
    }

    pub fn edit(&self, path: &str, from: &str, to: &str) {
        let path = self.root.join(path);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from} is in {}", path.display());
        std::fs::write(path, text.replace(from, to)).unwrap();
    }

    /// Calls a method at the place marked with `|` in `snippet`.
    pub fn at(&self, method: &str, path: &str, snippet: &str) -> Value {
        let text = std::fs::read_to_string(self.root.join(path)).unwrap();
        let mark = snippet.find('|').unwrap();
        let start = text
            .find(&snippet.replace('|', ""))
            .expect("the snippet is in the file");
        let offset = text[..start + mark].encode_utf16().count();
        self.call(
            method,
            json!({ "path": self.path(path), "text": text, "offset": offset }),
        )
        .unwrap()
    }

    pub fn build(&self) -> Value {
        self.call("build.run", json!({ "path": null })).unwrap()
    }

    pub fn has_jdk(&self) -> bool {
        let found = self.call("project.status", json!({})).unwrap()["jdk"].is_object();
        assert!(
            found || std::env::var_os("SAMPAN_REQUIRE_JDK").is_none(),
            "a JDK is required"
        );
        found
    }
}

pub const MAIN_JAVA: &str = "app/src/main/java/shop/app/Main.java";
pub const PRICE_JAVA: &str = "core/src/main/java/shop/core/Price.java";

/// Puts the driver for SQLite where Sampan keeps the ones it downloads. Without
/// one, or without a JDK, the tests that need it do nothing.
pub fn provide_sqlite(w: &World) -> bool {
    let home = sampan_toolchain::Machine::current().home;
    let places = [
        home.join(".m2/repository/org/xerial/sqlite-jdbc"),
        PathBuf::from("/Applications/Android Studio.app/Contents/plugins/android/lib"),
    ];
    fn find(dir: &Path, depth: u32) -> Option<PathBuf> {
        let entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
        let is_it = |p: &&PathBuf| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("sqlite-jdbc-") && name.ends_with(".jar")
        };
        let found = entries.iter().find(is_it).cloned();
        found.or_else(|| {
            entries
                .iter()
                .filter(|p| depth > 0 && p.is_dir())
                .find_map(|p| find(p, depth - 1))
        })
    }
    let jar = places.iter().find_map(|p| find(p, 1));
    assert!(
        jar.is_some() || std::env::var_os("SAMPAN_REQUIRE_JDBC").is_none(),
        "SAMPAN_REQUIRE_JDBC is set, but there is no driver"
    );
    let Some(jar) = jar else { return false };
    let version = jar
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .replace("sqlite-jdbc-", "");
    let folder = w
        .tmp
        .path()
        .join("data/drivers/org/xerial/sqlite-jdbc")
        .join(&version);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(&jar, folder.join(format!("sqlite-jdbc-{version}.jar"))).unwrap();
    w.has_jdk()
}
