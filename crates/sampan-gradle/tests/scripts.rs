//! What the build scripts of whole builds are read as.

use sampan_gradle::build::{Build, Node};
use sampan_gradle::eval::{Declaration, Notation, Wanted};
use std::fs;
use std::path::{Path, PathBuf};

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn read(files: &[(&str, &str)]) -> (tempfile::TempDir, Build) {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), files);
    let home = dir.path().join("no-gradle-home");
    let build = Build::read(dir.path(), &home);
    (dir, build)
}

fn project<'b>(build: &'b Build, path: &str) -> &'b Node {
    build
        .projects
        .iter()
        .find(|p| p.path == path)
        .unwrap_or_else(|| panic!("no {path}"))
}

fn module(group: &str, name: &str, version: Option<&str>) -> Wanted {
    Wanted {
        group: group.into(),
        name: name.into(),
        version: version.map(Into::into),
        classifier: None,
        extension: None,
    }
}

/// The declarations of one configuration.
fn declared<'n>(node: &'n Node, configuration: &str) -> Vec<&'n Notation> {
    node.facts
        .declarations
        .iter()
        .filter(|d| d.configuration == configuration)
        .map(|d| &d.notation)
        .collect()
}

#[test]
fn reads_a_groovy_build_with_shared_configuration() {
    let (dir, build) = read(&[
        (
            "settings.gradle",
            "rootProject.name = 'shop'\ninclude 'core', 'app'\ninclude ':libs:util'\n",
        ),
        (
            "gradle.properties",
            "springBootVersion=3.2.0\nguavaVersion=33.0.0-jre\n",
        ),
        (
            "build.gradle",
            r#"
plugins {
    id 'org.springframework.boot' version "${springBootVersion}" apply false
    id 'io.spring.dependency-management' version '1.1.4' apply false
}
ext {
    junitVersion = '5.10.1'
    libs = [guava: "com.google.guava:guava:$guavaVersion"]
}
allprojects {
    group = 'com.example'
    version = '1.0'
}
subprojects {
    apply plugin: 'java'
    sourceCompatibility = '17'
    [compileJava, compileTestJava]*.options*.encoding = 'UTF-8'
    dependencies {
        testImplementation "org.junit.jupiter:junit-jupiter:${junitVersion}"
    }
    test {
        useJUnitPlatform()
        jvmArgs '-Xmx1g'
        systemProperty 'env', 'test'
    }
}
"#,
        ),
        (
            "core/build.gradle",
            r#"
apply plugin: 'java-library'
dependencies {
    api libs.guava
    implementation('org.slf4j:slf4j-api:2.0.9') {
        exclude group: 'x', module: 'y'
    }
    compileOnly 'org.projectlombok:lombok:1.18.30'
    annotationProcessor 'org.projectlombok:lombok:1.18.30'
}
sourceSets {
    main {
        java {
            srcDirs = ['src/main/java', 'src/generated/java']
        }
    }
}
"#,
        ),
        (
            "app/build.gradle",
            r#"
apply plugin: 'org.springframework.boot'
apply plugin: 'io.spring.dependency-management'
dependencies {
    implementation project(':core')
    implementation 'org.springframework.boot:spring-boot-starter-web'
}
"#,
        ),
    ]);
    let paths: Vec<&str> = build.projects.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(paths, [":", ":core", ":app", ":libs", ":libs:util"]);
    assert_eq!(build.projects[0].name, "shop");
    assert_eq!(build.plugin_versions["org.springframework.boot"], "3.2.0");
    assert!(build.problems.is_empty() || build.problems.iter().all(|(_, m)| m.contains("no folder")));

    let core = project(&build, ":core");
    assert_eq!(core.facts.plugins, ["java", "java-library"]);
    assert_eq!(build.group(1), "com.example");
    assert_eq!(build.version(1), "1.0");
    assert_eq!(core.facts.source.as_deref(), Some("17"));
    assert_eq!(core.facts.encoding.as_deref(), Some("UTF-8"));
    assert_eq!(core.facts.jvm_args, ["-Xmx1g"]);
    assert_eq!(core.facts.system_properties, [("env".into(), "test".into())]);
    assert_eq!(
        declared(core, "testImplementation"),
        [&Notation::Module(module(
            "org.junit.jupiter",
            "junit-jupiter",
            Some("5.10.1")
        ))]
    );
    assert_eq!(
        declared(core, "api"),
        [&Notation::Module(module(
            "com.google.guava",
            "guava",
            Some("33.0.0-jre")
        ))]
    );
    let slf4j = core
        .facts
        .declarations
        .iter()
        .find(|d| d.configuration == "implementation");
    assert_eq!(
        slf4j,
        Some(&Declaration {
            configuration: "implementation".into(),
            notation: Notation::Module(module("org.slf4j", "slf4j-api", Some("2.0.9"))),
            exclusions: vec![("x".into(), "y".into())],
            transitive: true,
        })
    );
    assert_eq!(declared(core, "annotationProcessor").len(), 1);
    let root = dir.path().canonicalize().unwrap_or(dir.path().to_path_buf());
    let generated = core.facts.main_java.resolve(PathBuf::new());
    assert_eq!(generated.len(), 2);
    assert!(generated[1].ends_with("core/src/generated/java"), "{generated:?}");
    let _ = root;

    let app = project(&build, ":app");
    assert_eq!(
        app.facts.plugins,
        [
            "java",
            "org.springframework.boot",
            "io.spring.dependency-management"
        ]
    );
    assert_eq!(
        declared(app, "implementation")[0],
        &Notation::Project(":core".into())
    );
    assert_eq!(
        declared(app, "implementation")[1],
        &Notation::Module(module(
            "org.springframework.boot",
            "spring-boot-starter-web",
            None
        ))
    );
    // Gradle makes up the group of a project without one from its path.
    let util = build
        .projects
        .iter()
        .position(|p| p.path == ":libs:util")
        .unwrap();
    assert_eq!(build.group(util), "com.example");
}

#[test]
fn reads_a_kotlin_build_with_a_version_catalog() {
    let (_dir, build) = read(&[
        (
            "settings.gradle.kts",
            "pluginManagement {\n    repositories { gradlePluginPortal() }\n}\nrootProject.name = \"kshop\"\ninclude(\"api\", \"service\")\n",
        ),
        ("gradle.properties", "mockitoVersion=5.11.0\n"),
        (
            "gradle/libs.versions.toml",
            r#"
[versions]
boot = "3.3.0"
jackson = "2.17.0"

[libraries]
jackson-databind = { module = "com.fasterxml.jackson.core:jackson-databind", version.ref = "jackson" }
boot-starter-web = { module = "org.springframework.boot:spring-boot-starter-web" }

[bundles]
web = ["jackson-databind", "boot-starter-web"]

[plugins]
boot = { id = "org.springframework.boot", version.ref = "boot" }
"#,
        ),
        (
            "build.gradle.kts",
            r#"
plugins {
    java
    alias(libs.plugins.boot) apply false
}

subprojects {
    apply(plugin = "java")
    group = "com.k"
    java {
        toolchain {
            languageVersion.set(JavaLanguageVersion.of(21))
        }
    }
    tasks.withType<JavaCompile> {
        options.encoding = "UTF-8"
        options.compilerArgs.add("-parameters")
    }
    tasks.named<Test>("test") {
        useJUnitPlatform()
        maxHeapSize = "512m"
    }
}
"#,
        ),
        ("api/build.gradle.kts", "plugins { `java-library` }\n"),
        (
            "service/build.gradle.kts",
            r#"
plugins {
    id("org.springframework.boot")
}

val mockitoVersion: String by project

dependencies {
    implementation(projects.api)
    implementation(libs.bundles.web)
    implementation(platform("org.springframework.boot:spring-boot-dependencies:3.3.0"))
    testImplementation("org.mockito:mockito-core:$mockitoVersion")
    "developmentOnly"("org.springframework.boot:spring-boot-devtools")
}
"#,
        ),
    ]);
    assert_eq!(build.projects[0].name, "kshop");
    assert_eq!(build.plugin_versions["org.springframework.boot"], "3.3.0");
    let root = project(&build, ":");
    assert_eq!(root.facts.plugins, ["java"]);
    let api = project(&build, ":api");
    assert_eq!(api.facts.plugins, ["java", "java-library"]);
    let service = project(&build, ":service");
    assert_eq!(service.facts.plugins, ["java", "org.springframework.boot"]);
    assert_eq!(service.facts.toolchain.as_deref(), Some("21"));
    assert_eq!(service.facts.encoding.as_deref(), Some("UTF-8"));
    assert_eq!(service.facts.compiler_args, ["-parameters"]);
    assert_eq!(service.facts.jvm_args, ["-Xmx512m"]);
    let implementation = declared(service, "implementation");
    assert_eq!(implementation[0], &Notation::Project(":api".into()));
    assert_eq!(
        implementation[1],
        &Notation::Module(module(
            "com.fasterxml.jackson.core",
            "jackson-databind",
            Some("2.17.0")
        ))
    );
    assert_eq!(
        implementation[2],
        &Notation::Module(module(
            "org.springframework.boot",
            "spring-boot-starter-web",
            None
        ))
    );
    assert_eq!(
        implementation[3],
        &Notation::Platform(
            module(
                "org.springframework.boot",
                "spring-boot-dependencies",
                Some("3.3.0")
            ),
            false
        )
    );
    assert_eq!(
        declared(service, "testImplementation"),
        [&Notation::Module(module(
            "org.mockito",
            "mockito-core",
            Some("5.11.0")
        ))]
    );
    assert_eq!(declared(service, "developmentOnly").len(), 1);
    let group = build.projects.iter().position(|p| p.path == ":service").unwrap();
    assert_eq!(build.group(group), "com.k");
}

#[test]
fn catalogs_built_in_the_settings_and_convention_plugins() {
    let (_dir, build) = read(&[
        (
            "settings.gradle",
            r#"
dependencyResolutionManagement {
    versionCatalogs {
        deps {
            version('guava', '33.0.0-jre')
            library('guava', 'com.google.guava', 'guava').versionRef('guava')
            library('junit', 'org.junit.jupiter:junit-jupiter:5.10.0')
            bundle('testing', ['junit'])
        }
    }
}
include 'lib'
"#,
        ),
        (
            "buildSrc/build.gradle",
            "plugins { id 'groovy-gradle-plugin' }\ndependencies { implementation 'org.springframework.boot:spring-boot-gradle-plugin:3.1.5' }\n",
        ),
        (
            "buildSrc/src/main/groovy/shop.java-conventions.gradle",
            r#"
plugins {
    id 'java'
}
java {
    sourceCompatibility = JavaVersion.VERSION_11
}
tasks.withType(JavaCompile).configureEach {
    options.encoding = 'UTF-8'
}
dependencies {
    testImplementation deps.bundles.testing
}
"#,
        ),
        (
            "lib/build.gradle",
            "plugins {\n    id 'shop.java-conventions'\n    id 'org.springframework.boot'\n}\ndependencies {\n    implementation deps.guava\n}\n",
        ),
    ]);
    let lib = project(&build, ":lib");
    assert_eq!(
        lib.facts.plugins,
        ["shop.java-conventions", "java", "org.springframework.boot"]
    );
    assert_eq!(lib.facts.source.as_deref(), Some("11"));
    assert_eq!(lib.facts.encoding.as_deref(), Some("UTF-8"));
    assert_eq!(
        declared(lib, "testImplementation"),
        [&Notation::Module(module(
            "org.junit.jupiter",
            "junit-jupiter",
            Some("5.10.0")
        ))]
    );
    assert_eq!(
        declared(lib, "implementation"),
        [&Notation::Module(module(
            "com.google.guava",
            "guava",
            Some("33.0.0-jre")
        ))]
    );
    // The version of Spring Boot comes from the build of the plugins.
    assert_eq!(build.plugin_versions["org.springframework.boot"], "3.1.5");
}

#[test]
fn what_cannot_be_known_stays_unknown() {
    let (_dir, build) = read(&[
        ("settings.gradle", "include 'a'\n"),
        (
            "a/build.gradle",
            r#"
apply plugin: 'java'
def computed = System.getenv('VERSION')
dependencies {
    implementation "org.x:y:${computed}"
    implementation someFunction()
    if (System.getenv('CI')) {
        implementation 'never:read:1'
    }
    implementation 'org.ok:fine:1'
}
"#,
        ),
    ]);
    let a = project(&build, ":a");
    assert_eq!(
        declared(a, "implementation"),
        [&Notation::Module(module("org.ok", "fine", Some("1")))]
    );
    assert_eq!(a.facts.unreadable, 2);
}
