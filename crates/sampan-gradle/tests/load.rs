//! Modules and class paths of Gradle builds, resolved from a made-up Gradle cache.

use sampan_maven::{Artifact, ClasspathKind, Environment, ModelStore, Module, ProblemKind, Repository};
use std::fs;
use std::path::Path;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Puts an artifact into Gradle's cache, the POM and the jar in folders named
/// like their hashes.
fn artifact(home: &Path, coordinates: &str, dependencies: &[(&str, &str)]) {
    let [group, name, version] = coordinates.split(':').collect::<Vec<_>>()[..] else {
        panic!("{coordinates}")
    };
    let dependencies: String = dependencies
        .iter()
        .map(|(c, scope)| {
            let [g, a, v] = c.split(':').collect::<Vec<_>>()[..] else {
                panic!("{c}")
            };
            format!(
                "<dependency><groupId>{g}</groupId><artifactId>{a}</artifactId><version>{v}</version><scope>{scope}</scope></dependency>"
            )
        })
        .collect();
    let dir = format!("caches/modules-2/files-2.1/{group}/{name}/{version}");
    write(
        home,
        &format!("{dir}/0a1b/{name}-{version}.pom"),
        &format!(
            "<project><modelVersion>4.0.0</modelVersion><groupId>{group}</groupId><artifactId>{name}</artifactId><version>{version}</version><dependencies>{dependencies}</dependencies></project>"
        ),
    );
    write(home, &format!("{dir}/2c3d/{name}-{version}.jar"), "jar");
}

fn bom(home: &Path, coordinates: &str, managed: &[&str]) {
    let [group, name, version] = coordinates.split(':').collect::<Vec<_>>()[..] else {
        panic!("{coordinates}")
    };
    let managed: String = managed
        .iter()
        .map(|c| {
            let [g, a, v] = c.split(':').collect::<Vec<_>>()[..] else {
                panic!("{c}")
            };
            format!("<dependency><groupId>{g}</groupId><artifactId>{a}</artifactId><version>{v}</version></dependency>")
        })
        .collect();
    write(
        home,
        &format!("caches/modules-2/files-2.1/{group}/{name}/{version}/4e5f/{name}-{version}.pom"),
        &format!(
            "<project><modelVersion>4.0.0</modelVersion><groupId>{group}</groupId><artifactId>{name}</artifactId><version>{version}</version><packaging>pom</packaging><dependencyManagement><dependencies>{managed}</dependencies></dependencyManagement></project>"
        ),
    );
}

/// The class path of a module as `group:name:version`, and `project name` for modules.
fn classpath(modules: &[Module], first: usize, name: &str, kind: ClasspathKind) -> Vec<String> {
    let module = modules.iter().find(|m| m.name == name).unwrap();
    let mut out: Vec<String> = module
        .resolution
        .classpath(kind)
        .iter()
        .map(|d| match &d.artifact {
            Artifact::Module { id, .. } => format!("project {}", modules[id - first].name),
            Artifact::File(_) => d.coordinates.to_string(),
            Artifact::Missing => format!("missing {}", d.coordinates),
        })
        .collect();
    out.sort();
    out
}

#[test]
fn resolves_like_gradle() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("gradle-home");
    artifact(&home, "org.lib:alpha:1.0", &[("org.lib:beta:1.0", "compile")]);
    for version in ["0.9", "1.0", "1.5", "2.0"] {
        artifact(&home, &format!("org.lib:beta:{version}"), &[]);
    }
    artifact(&home, "org.lib:gamma:1.0", &[("org.lib:delta:1.0", "runtime")]);
    artifact(&home, "org.lib:gamma:1.1", &[("org.lib:delta:1.0", "runtime")]);
    artifact(&home, "org.lib:delta:1.0", &[]);
    artifact(&home, "org.lib:epsilon:1.0", &[("org.lib:beta:1.5", "compile")]);
    artifact(&home, "org.lib:lombok:1.0", &[]);
    artifact(&home, "org.springframework.boot:spring-boot-starter:3.0.0", &[]);
    bom(
        &home,
        "org.lib:platform:1.0",
        &["org.lib:gamma:1.1", "org.lib:unused:9.9"],
    );
    bom(
        &home,
        "org.springframework.boot:spring-boot-dependencies:3.0.0",
        &[
            "org.springframework.boot:spring-boot-starter:3.0.0",
            "org.lib:beta:0.9",
        ],
    );

    let project = tmp.path().join("project");
    write(
        &project,
        "settings.gradle",
        "rootProject.name = 'shop'\ninclude 'core', 'app', 'web'\n",
    );
    write(
        &project,
        "build.gradle",
        "plugins {\n  id 'org.springframework.boot' version '3.0.0' apply false\n}\nsubprojects { group = 'com.shop' }\n",
    );
    write(
        &project,
        "core/build.gradle",
        r#"
plugins { id 'java-library' }
dependencies {
    api 'org.lib:alpha:1.0'
    implementation 'org.lib:gamma:1.0'
    compileOnly 'org.lib:lombok:1.0'
    annotationProcessor 'org.lib:lombok:1.0'
}
"#,
    );
    write(
        &project,
        "app/build.gradle",
        r#"
plugins { id 'java' }
dependencies {
    implementation project(':core')
    implementation 'org.lib:beta:2.0'
    implementation platform('org.lib:platform:1.0')
    implementation files('libs/local.jar')
    testImplementation 'org.lib:epsilon:1.0'
}
"#,
    );
    write(&project, "app/libs/local.jar", "jar");
    write(
        &project,
        "web/build.gradle",
        r#"
plugins {
    id 'java'
    id 'org.springframework.boot'
    id 'io.spring.dependency-management'
}
dependencies {
    implementation 'org.springframework.boot:spring-boot-starter'
    implementation 'org.lib:alpha:1.0'
}
"#,
    );

    let repository = Repository {
        root: tmp.path().join("m2"),
        gradle: None,
    }
    .with_gradle(&home);
    let store = ModelStore::new(repository, Environment::new("17", None, tmp.path().to_path_buf()));
    let roots = sampan_gradle::find_roots(&project);
    assert_eq!(roots, std::slice::from_ref(&project));
    let reactor = sampan_gradle::load(&roots, &store, &home, 5);
    let modules = &reactor.modules;
    assert_eq!(reactor.problems, []);

    let names: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["shop", "core", "app", "web"]);
    let ids: Vec<usize> = modules.iter().map(|m| m.id).collect();
    assert_eq!(ids, [5, 6, 7, 8]);
    assert_eq!(modules[0].packaging, "pom");
    assert_eq!(modules[1].aggregator, Some(5));
    assert_eq!(modules[1].coordinates.to_string(), "com.shop:core:unspecified");
    assert_eq!(modules[1].gradle.as_ref().map(|g| g.path.as_str()), Some(":core"));
    assert!(modules[1].sources[0].ends_with("core/src/main/java"));

    // What core declares with `implementation` is not for the compiler of app,
    // and what it only compiles with is not for app at all.
    assert_eq!(
        classpath(modules, 5, "app", ClasspathKind::Compile),
        [":local:", "org.lib:alpha:1.0", "org.lib:beta:2.0", "project core"]
    );
    // The platform raises gamma, and the newest beta wins.
    assert_eq!(
        classpath(modules, 5, "app", ClasspathKind::Runtime),
        [
            ":local:",
            "org.lib:alpha:1.0",
            "org.lib:beta:2.0",
            "org.lib:delta:1.0",
            "org.lib:gamma:1.1",
            "project core"
        ]
    );
    assert!(classpath(modules, 5, "app", ClasspathKind::Test).contains(&"org.lib:epsilon:1.0".to_owned()));
    assert_eq!(
        classpath(modules, 5, "core", ClasspathKind::Compile),
        [
            "org.lib:alpha:1.0",
            "org.lib:beta:1.0",
            "org.lib:gamma:1.0",
            "org.lib:lombok:1.0"
        ]
    );

    // Spring's plugin forces the versions of Spring Boot's BOM.
    assert_eq!(
        classpath(modules, 5, "web", ClasspathKind::Compile),
        [
            "org.lib:alpha:1.0",
            "org.lib:beta:0.9",
            "org.springframework.boot:spring-boot-starter:3.0.0"
        ]
    );
    let web = &modules[3];
    assert!(web.compiler.parameters);

    // Processors come only from `annotationProcessor`.
    let core = &modules[1];
    assert_eq!(core.compiler.processor_path.len(), 1);
    assert!(core.compiler.processor_path[0].ends_with("lombok-1.0.jar"));
    assert!(!core.compiler.args.contains(&"-proc:none".to_owned()));
    assert!(modules[2].compiler.args.contains(&"-proc:none".to_owned()));
}

#[test]
fn says_what_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("gradle-home");
    let project = tmp.path().join("project");
    write(
        &project,
        "build.gradle.kts",
        r#"
plugins { java }
dependencies {
    implementation(platform("org.lib:bom:1.0"))
    implementation("org.lib:absent:1.0")
    implementation(computeIt())
}
"#,
    );
    let repository = Repository {
        root: tmp.path().join("m2"),
        gradle: None,
    }
    .with_gradle(&home);
    let store = ModelStore::new(repository, Environment::new("17", None, tmp.path().to_path_buf()));
    let reactor = sampan_gradle::load(std::slice::from_ref(&project), &store, &home, 0);
    let messages: Vec<&str> = reactor.problems.iter().map(|p| p.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "org.lib:bom:1.0 is not in the local repository",
            "1 dependencies are computed by the script and could not be read without running it"
        ]
    );
    assert!(reactor.problems[0].pom.ends_with("build.gradle.kts"));
    let kinds: Vec<_> = reactor
        .problems
        .iter()
        .map(|p| (p.kind, p.subject.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            (ProblemKind::Missing, "org.lib:bom:1.0"),
            (ProblemKind::Unreadable, "1")
        ]
    );
    // The BOM has to be downloaded as well.
    assert_eq!(
        reactor.missing().into_iter().collect::<Vec<_>>(),
        ["org.lib:absent:1.0", "org.lib:bom:1.0"]
    );
}

#[test]
fn android_projects_are_named_but_not_resolved() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("gradle-home");
    let project = tmp.path().join("project");
    write(&project, "settings.gradle", "include ':app'\n");
    write(
        &project,
        "app/build.gradle",
        r#"
plugins { id 'com.android.application' version '8.9.2' }
dependencies {
    implementation 'androidx.core:core-ktx:1.15.0'
    testImplementation 'junit:junit:4.13.2'
}
"#,
    );
    let repository = Repository {
        root: tmp.path().join("m2"),
        gradle: None,
    }
    .with_gradle(&home);
    let store = ModelStore::new(repository, Environment::new("17", None, tmp.path().to_path_buf()));
    let reactor = sampan_gradle::load(std::slice::from_ref(&project), &store, &home, 0);
    let kinds: Vec<_> = reactor.problems.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [ProblemKind::Android]);
    assert!(reactor.problems[0].pom.ends_with("build.gradle"));
    assert!(reactor.missing().is_empty());
    let app = &reactor.modules[1];
    assert!(app.sources.is_empty() && app.resolution.dependencies.is_empty());
}

#[test]
fn finds_builds_below_a_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(root, "multi/settings.gradle", "include 'a'\n");
    write(root, "multi/a/build.gradle", "");
    write(root, "multi/buildSrc/build.gradle", "");
    write(root, "single/build.gradle.kts", "");
    write(root, "single/nested/build.gradle", "");
    write(root, "node_modules/x/build.gradle", "");
    let roots = sampan_gradle::find_roots(root);
    let roots: Vec<String> = roots
        .iter()
        .map(|r| r.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(roots, ["multi", "single", "single/nested"]);
}
