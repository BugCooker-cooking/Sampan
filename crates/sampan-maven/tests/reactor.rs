//! Maven's rules, checked on small projects with a repository made up on the spot.

use sampan_maven::*;
use std::path::{Path, PathBuf};

struct Fixture {
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Fixture {
            tmp: tempfile::tempdir().unwrap(),
        }
    }

    fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.tmp.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// Puts `group:artifact:version` into the repository.
    fn publish(&self, gav: &str, body: &str) {
        let [g, a, v] = gav.split(':').collect::<Vec<_>>()[..] else {
            panic!("{gav}")
        };
        let base = format!("repo/{}/{a}/{v}/{a}-{v}", g.replace('.', "/"));
        self.write(&format!("{base}.jar"), "");
        self.write(
            &format!("{base}.pom"),
            &format!("<project><groupId>{g}</groupId><artifactId>{a}</artifactId><version>{v}</version>{body}</project>"),
        );
    }

    fn load(&self) -> Reactor {
        self.load_with(&[])
    }

    /// With profiles turned on or off by name, as after `-P`.
    fn load_with(&self, profiles: &[&str]) -> Reactor {
        let repository = Repository {
            root: self.tmp.path().join("repo"),
            gradle: None,
        };
        let mut env = Environment::new("17.0.9", None, self.tmp.path().to_path_buf());
        env.profiles = profiles.iter().map(|p| (*p).to_owned()).collect();
        Reactor::load(
            &find_root_poms(&self.tmp.path().join("app")),
            &mut ModelStore::new(repository, env),
        )
    }
}

fn deps(list: &[&str]) -> String {
    let one = |d: &&str| {
        let (gav, extra) = d.split_once(' ').unwrap_or((d, ""));
        let mut parts = gav.split(':');
        let mut tag = |name: &str| {
            parts
                .next()
                .map(|v| format!("<{name}>{v}</{name}>"))
                .unwrap_or_default()
        };
        let body = [tag("groupId"), tag("artifactId"), tag("version")].concat();
        format!("<dependency>{body}{extra}</dependency>")
    };
    format!(
        "<dependencies>{}</dependencies>",
        list.iter().map(one).collect::<String>()
    )
}

fn classpath(reactor: &Reactor, artifact: &str, kind: ClasspathKind) -> Vec<String> {
    let module = reactor
        .modules
        .iter()
        .find(|m| m.coordinates.artifact_id == artifact)
        .unwrap();
    reactor
        .classpath(module.id, kind)
        .iter()
        .map(|d| d.coordinates.to_string())
        .collect()
}

const APP: &str = "<groupId>me</groupId><artifactId>app</artifactId><version>1</version>";

#[test]
fn the_nearest_version_wins_and_the_first_one_on_a_tie() {
    let f = Fixture::new();
    f.publish("g:far:1", &deps(&["g:mid:1"]));
    f.publish("g:mid:1", &deps(&["g:shared:3"]));
    f.publish("g:near:1", &deps(&["g:shared:1", "g:tie:1"]));
    f.publish("g:other:1", &deps(&["g:tie:2"]));
    for v in ["1", "3"] {
        f.publish(&format!("g:shared:{v}"), "");
    }
    for v in ["1", "2"] {
        f.publish(&format!("g:tie:{v}"), "");
    }
    f.write(
        "app/pom.xml",
        &format!(
            "<project>{APP}{}</project>",
            deps(&["g:far:1", "g:near:1", "g:other:1"])
        ),
    );
    assert_eq!(
        classpath(&f.load(), "app", ClasspathKind::Compile),
        [
            "g:far:1",
            "g:mid:1",
            "g:near:1",
            "g:shared:1",
            "g:tie:1",
            "g:other:1"
        ]
    );
}

#[test]
fn optional_test_and_excluded_dependencies_are_not_inherited() {
    let f = Fixture::new();
    f.publish(
        "g:lib:1",
        &deps(&[
            "g:opt:1 <optional>true</optional>",
            "g:junit:1 <scope>test</scope>",
            "g:log:1",
            "g:kept:1 <scope>runtime</scope>",
        ]),
    );
    for a in ["opt", "junit", "log", "kept"] {
        f.publish(&format!("g:{a}:1"), "");
    }
    let exclusion =
        "<exclusions><exclusion><groupId>g</groupId><artifactId>log</artifactId></exclusion></exclusions>";
    f.write(
        "app/pom.xml",
        &format!(
            "<project>{APP}{}</project>",
            deps(&[&format!("g:lib:1 {exclusion}")])
        ),
    );
    let reactor = f.load();
    assert_eq!(classpath(&reactor, "app", ClasspathKind::Compile), ["g:lib:1"]);
    assert_eq!(
        classpath(&reactor, "app", ClasspathKind::Runtime),
        ["g:lib:1", "g:kept:1"]
    );
}

#[test]
fn the_widest_scope_wins_unless_the_dependency_is_direct() {
    let f = Fixture::new();
    f.publish("g:tested:1", &deps(&["g:shared:1", "g:own:1"]));
    f.publish("g:used:1", &deps(&["g:deeper:1", "g:own:1"]));
    f.publish("g:deeper:1", &deps(&["g:shared:1"]));
    f.publish("g:shared:1", "");
    f.publish("g:own:1", "");
    f.write(
        "app/pom.xml",
        &format!(
            "<project>{APP}{}</project>",
            deps(&[
                "g:tested:1 <scope>test</scope>",
                "g:own:1 <scope>test</scope>",
                "g:used:1"
            ])
        ),
    );
    // `shared` is first met below a test dependency but is needed to compile.
    let compile = classpath(&f.load(), "app", ClasspathKind::Compile);
    assert!(compile.contains(&"g:shared:1".to_owned()), "{compile:?}");
    assert!(!compile.contains(&"g:own:1".to_owned()), "{compile:?}");
}

#[test]
fn moved_artifacts_use_the_rules_of_their_new_coordinates() {
    let f = Fixture::new();
    let moved = "<distributionManagement><relocation><groupId>com.db</groupId><artifactId>driver</artifactId></relocation></distributionManagement>";
    f.publish("db:driver-java:8", moved);
    f.publish("com.db:driver:8", &deps(&["g:proto:3"]));
    f.publish("g:proto:3", "");
    let exclusion =
        "<exclusions><exclusion><groupId>g</groupId><artifactId>proto</artifactId></exclusion></exclusions>";
    f.write(
        "app/pom.xml",
        &format!(
            "<project>{APP}<dependencyManagement>{}</dependencyManagement>{}</project>",
            deps(&[&format!("com.db:driver:8 {exclusion}")]),
            deps(&["db:driver-java:8 <scope>runtime</scope>"])
        ),
    );
    assert_eq!(
        classpath(&f.load(), "app", ClasspathKind::Runtime),
        ["com.db:driver:8"]
    );
}

#[test]
fn versions_come_from_parents_boms_and_properties() {
    let f = Fixture::new();
    f.publish(
        "org.boot:deps:3",
        &format!(
            "<properties><web.version>6</web.version></properties><dependencyManagement>{}</dependencyManagement>",
            deps(&["org.web:web:${web.version}", "org.web:json:2"])
        ),
    );
    f.publish(
        "org.boot:parent:3",
        "<parent><groupId>org.boot</groupId><artifactId>deps</artifactId><version>3</version></parent>",
    );
    f.publish("org.web:web:7", "");
    f.publish("org.web:json:2", "");
    f.publish(
        "cloud:bom:1",
        &format!(
            "<dependencyManagement>{}</dependencyManagement>",
            deps(&["cloud:client:9", "org.web:json:99"])
        ),
    );
    f.publish("cloud:client:9", "");
    let import = "cloud:bom:1 <type>pom</type><scope>import</scope>";
    f.write(
        "app/pom.xml",
        &format!(
            "<project>{APP}<parent><groupId>org.boot</groupId><artifactId>parent</artifactId><version>3</version><relativePath/></parent>\
             <properties><web.version>7</web.version></properties>\
             <dependencyManagement>{}</dependencyManagement>{}</project>",
            deps(&[import]),
            deps(&["org.web:web", "org.web:json", "cloud:client"])
        ),
    );
    // The child's property reaches into the grandparent, and what the parents
    // manage beats an imported BOM.
    assert_eq!(
        classpath(&f.load(), "app", ClasspathKind::Compile),
        ["org.web:web:7", "org.web:json:2", "cloud:client:9"]
    );
}

#[test]
fn modules_see_each_other_and_are_sorted_by_build_order() {
    let f = Fixture::new();
    let parent =
        "<parent><groupId>me</groupId><artifactId>app</artifactId><version>${revision}</version></parent>";
    f.write(
        "app/pom.xml",
        "<project><groupId>me</groupId><artifactId>app</artifactId><version>${revision}</version><packaging>pom</packaging>\
         <properties><revision>2.1</revision><java.version>17</java.version>\
         <maven.compiler.release>${java.version}</maven.compiler.release></properties>\
         <modules><module>web</module><module>core</module><module>gone</module></modules></project>",
    );
    f.write(
        "app/web/pom.xml",
        &format!(
            "<project>{parent}<artifactId>web</artifactId>{}</project>",
            deps(&["me:core:${project.version}"])
        ),
    );
    f.write(
        "app/core/pom.xml",
        &format!(
            "<project>{parent}<artifactId>core</artifactId>{}</project>",
            deps(&["g:util:1"])
        ),
    );
    f.publish("g:util:1", "");

    let reactor = f.load();
    let names: Vec<_> = reactor
        .modules
        .iter()
        .map(|m| m.coordinates.to_string())
        .collect();
    assert_eq!(names, ["me:app:2.1", "me:core:2.1", "me:web:2.1"]);
    assert_eq!(reactor.modules[2].java.version(), Some(17));
    assert_eq!(
        classpath(&reactor, "web", ClasspathKind::Compile),
        ["me:core:2.1", "g:util:1"]
    );
    assert_eq!(
        reactor.modules[2].resolution.dependencies[0].artifact,
        Artifact::Module { id: 1, tests: false }
    );
    assert!(
        reactor.problems.iter().any(|p| p.message.contains("`gone`")),
        "{:?}",
        reactor.problems
    );

    let file = f.tmp.path().join("app/web/src/main/java/A.java");
    assert_eq!(reactor.module_of(&file).unwrap().coordinates.artifact_id, "web");
    assert!(reactor.module_of(Path::new("/elsewhere")).is_none());
}

#[test]
fn profiles_resources_and_compiler_settings() {
    let f = Fixture::new();
    f.publish("org.map:processor:1", &deps(&["org.map:core:1"]));
    f.publish("org.map:core:1", "");
    f.write(
        "app/pom.xml",
        &format!(
            r#"<project>{APP}
            <properties><project.build.sourceEncoding>GBK</project.build.sourceEncoding></properties>
            <profiles>
              <profile><id>dev</id><activation><activeByDefault>true</activeByDefault></activation>
                <properties><env.name>dev</env.name></properties></profile>
              <profile><id>old</id><activation><jdk>1.8</jdk></activation>
                <properties><env.name>old</env.name></properties></profile>
            </profiles>
            <build>
              <resources><resource><directory>conf/${{env.name}}</directory><filtering>true</filtering>
                <includes><include>*.yml</include></includes></resource></resources>
              <plugins>
                <plugin><artifactId>maven-compiler-plugin</artifactId><configuration>
                  <source>1.8</source><parameters>true</parameters><compilerArgs><arg>-Xlint</arg></compilerArgs>
                  <annotationProcessorPaths><path><groupId>org.map</groupId><artifactId>processor</artifactId>
                    <version>1</version></path></annotationProcessorPaths>
                </configuration></plugin>
                <plugin><artifactId>maven-resources-plugin</artifactId>
                  <configuration><useDefaultDelimiters>false</useDefaultDelimiters></configuration></plugin>
              </plugins>
            </build></project>"#
        ),
    );
    let reactor = f.load();
    let m = &reactor.modules[0];
    assert!(
        m.resources[0].dir.ends_with("conf/dev"),
        "{:?}",
        m.resources[0].dir
    );
    assert!(m.resources[0].filtering && m.resources[0].at_delimiters_only);
    assert_eq!(m.java.source, Some(8));
    assert_eq!(
        (m.compiler.encoding.as_str(), m.compiler.parameters),
        ("GBK", true)
    );
    assert_eq!(m.compiler.args, ["-Xlint"]);
    assert_eq!(
        m.compiler.processor_path.len(),
        2,
        "a processor brings its own dependencies"
    );
    assert_eq!(m.properties["env.name"], "dev");
}

#[test]
fn artifacts_that_are_not_downloaded_are_reported() {
    let f = Fixture::new();
    f.write(
        "app/pom.xml",
        &format!("<project>{APP}{}</project>", deps(&["g:absent:1"])),
    );
    f.write(
        "app/nested/tool/pom.xml",
        "<project><groupId>x</groupId><artifactId>tool</artifactId><version>1</version></project>",
    );
    let reactor = f.load();
    assert_eq!(reactor.missing().into_iter().collect::<Vec<_>>(), ["g:absent:1"]);
    assert_eq!(
        reactor.modules.len(),
        2,
        "independent projects below the folder are loaded too"
    );
}

#[test]
fn tests_have_settings_of_their_own() {
    let f = Fixture::new();
    f.publish("org.mockito:mockito-core:5", "");
    f.write(
        "app/pom.xml",
        &format!(
            r#"<project><groupId>g</groupId><artifactId>app</artifactId><version>1</version>
            <properties><maven.compiler.release>11</maven.compiler.release><size>512m</size></properties>{}
            <build>
              <testResources><testResource><directory>src/it/resources</directory></testResource></testResources>
              <plugins>
                <plugin><artifactId>maven-compiler-plugin</artifactId><configuration><testRelease>17</testRelease></configuration></plugin>
                <plugin><artifactId>maven-surefire-plugin</artifactId><configuration>
                  <argLine>@{{argLine}} -Xmx${{size}} -javaagent:${{org.mockito:mockito-core:jar}}</argLine>
                  <systemPropertyVariables><stage>test</stage><odd>${{nobody.knows}}</odd></systemPropertyVariables>
                  <environmentVariables><TZ>UTC</TZ></environmentVariables>
                </configuration></plugin>
              </plugins>
            </build></project>"#,
            deps(&["org.mockito:mockito-core:5 <scope>test</scope>"])
        ),
    );
    let reactor = f.load();
    let m = &reactor.modules[0];
    assert_eq!((m.java.release, m.test_java.release), (Some(11), Some(17)));
    assert!(m.test_resources[0].dir.ends_with("src/it/resources"));
    assert!(m.resources[0].dir.ends_with("src/main/resources"));
    let agent = f
        .tmp
        .path()
        .join("repo")
        .join("org")
        .join("mockito")
        .join("mockito-core")
        .join("5")
        .join("mockito-core-5.jar");
    assert_eq!(
        m.testing.arg_line,
        format!("-Xmx512m -javaagent:{}", agent.display())
    );
    assert_eq!(
        m.testing.system_properties,
        [("stage".to_owned(), "test".to_owned())]
    );
    assert_eq!(m.testing.environment, [("TZ".to_owned(), "UTC".to_owned())]);
}

#[test]
fn profiles_chosen_by_name() {
    let f = Fixture::new();
    f.write(
        "app/pom.xml",
        &format!(
            r#"<project>{APP}
            <profiles>
              <profile><id>dev</id><activation><activeByDefault>true</activeByDefault></activation>
                <properties><env.name>dev</env.name></properties></profile>
              <profile><id>prod</id><properties><env.name>prod</env.name></properties></profile>
            </profiles></project>"#
        ),
    );
    let reactor = f.load();
    assert_eq!(
        reactor.modules[0].properties.get("env.name").map(String::as_str),
        Some("dev")
    );
    let listed: Vec<(&str, bool)> = reactor
        .profiles
        .iter()
        .map(|p| (p.id.as_str(), p.active))
        .collect();
    assert_eq!(listed, [("dev", true), ("prod", false)]);

    // One that is chosen turns off the one that is only on by default.
    let reactor = f.load_with(&["prod"]);
    assert_eq!(
        reactor.modules[0].properties.get("env.name").map(String::as_str),
        Some("prod")
    );
    let listed: Vec<(&str, bool)> = reactor
        .profiles
        .iter()
        .map(|p| (p.id.as_str(), p.active))
        .collect();
    assert_eq!(listed, [("dev", false), ("prod", true)]);

    let reactor = f.load_with(&["!dev"]);
    assert_eq!(reactor.modules[0].properties.get("env.name"), None);
}

#[test]
fn the_repository_named_in_a_chosen_settings_file() {
    let f = Fixture::new();
    let settings = f.write(
        "conf/settings.xml",
        "<settings><localRepository>${user.home}/elsewhere</localRepository></settings>",
    );
    let home = f.tmp.path();
    assert_eq!(
        Repository::configured(home, Some(&settings), None).root,
        home.join("elsewhere")
    );
    assert_eq!(
        Repository::configured(home, None, None).root,
        home.join(".m2/repository")
    );
    let chosen = home.join("chosen");
    assert_eq!(
        Repository::configured(home, Some(&settings), Some(&chosen)).root,
        chosen
    );
}

#[test]
fn maven_markers_use_cached_metadata_and_still_report_missing_artifacts() {
    let f = Fixture::new();
    f.publish("org.jetbrains:annotations:26.1.0", &deps(&["g:child:1"]));
    f.publish("g:child:1", "");
    f.publish("g:lib:3-SNAPSHOT", "");
    f.publish("g:unavailable:1", "");
    f.publish("g:literal:4.2.3.RELEASE", "");
    f.publish("g:fallback:2.1", "");
    f.write(
        "repo/g/fallback/maven-metadata-local.xml",
        "<metadata><versioning><release>2.1</release></versioning></metadata>",
    );
    for (dir, name, date, release) in [
        ("org/jetbrains/annotations", "central", "20260218142720", "26.1.0"),
        ("org/jetbrains/annotations", "mirror", "20250101000000", "25.0"),
        ("g/lib", "central", "20260101000000", "2"),
        ("g/unavailable", "central", "20260101000000", "2"),
    ] {
        f.write(&format!("repo/{dir}/maven-metadata-{name}.xml"), &format!(
            "<metadata><versioning><latest>3-SNAPSHOT</latest><release>{release}</release><lastUpdated>{date}</lastUpdated></versioning></metadata>"));
    }
    f.write(
        "repo/org/jetbrains/annotations/maven-metadata-broken.xml",
        "<metadata",
    );
    f.write(
        "app/pom.xml",
        &format!(
            "<project>{APP}{}</project>",
            deps(&[
                "org.jetbrains:annotations:RELEASE",
                "g:lib:LATEST",
                "g:literal:4.2.3.RELEASE",
                "g:fallback:LATEST",
                "g:unavailable:RELEASE",
                "g:unknown:RELEASE",
            ])
        ),
    );
    let reactor = f.load();
    let cp = classpath(&reactor, "app", ClasspathKind::Compile);
    assert_eq!(
        &cp[..5],
        [
            "org.jetbrains:annotations:26.1.0",
            "g:child:1",
            "g:lib:3-SNAPSHOT",
            "g:literal:4.2.3.RELEASE",
            "g:fallback:2.1"
        ]
    );
    assert_eq!(
        reactor.missing().into_iter().collect::<Vec<_>>(),
        ["g:unavailable:2", "g:unknown:RELEASE"]
    );
}
