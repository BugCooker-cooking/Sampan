//! The Java program that runs the tests.
//!
//! Its source is part of the IDE. It is compiled with the JDK of the project
//! and against the test framework of the project, so it fits both, whatever
//! their versions are.

use super::find::Style;
use crate::compile::quote;
use crate::error::{ErrorCode, HostError, Result};
use sampan_maven::{Coordinates, Repository};
use sampan_toolchain::{Jdk, central};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The classes in `runner/` that know how to run tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framework {
    Platform,
    JUnit4,
    JUnit3,
}

impl Framework {
    pub fn class(self) -> &'static str {
        match self {
            Framework::Platform => "Platform",
            Framework::JUnit4 => "JUnit4",
            Framework::JUnit3 => "JUnit3",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Framework::Platform => include_str!("../../runner/Platform.java"),
            Framework::JUnit4 => include_str!("../../runner/JUnit4.java"),
            Framework::JUnit3 => include_str!("../../runner/JUnit3.java"),
        }
    }

    /// Picks what can run these tests with the dependencies of their module.
    /// Without any styles, all tests there are are meant.
    pub fn choose(parts: &[&Coordinates], styles: &[Style]) -> Option<Self> {
        let platform = version(parts, "org.junit.platform", "junit-platform-engine").is_some()
            || version(parts, "org.junit.jupiter", "junit-jupiter-api").is_some();
        let vintage = version(parts, "org.junit.vintage", "junit-vintage-engine").is_some();
        let is_old = !styles.is_empty() && styles.iter().all(|s| *s == Style::Classic);
        if platform && (vintage || !is_old) {
            return Some(Framework::Platform);
        }
        let classic = version(parts, "junit", "junit").or_else(|| version(parts, "junit", "junit-dep"))?;
        Some(if classic.starts_with('3') {
            Framework::JUnit3
        } else {
            Framework::JUnit4
        })
    }
}

const COMMON: [(&str, &str); 4] = [
    ("Main", include_str!("../../runner/Main.java")),
    ("Framework", include_str!("../../runner/Framework.java")),
    ("Wire", include_str!("../../runner/Wire.java")),
    ("Code", include_str!("../../runner/Code.java")),
];

fn version<'c>(parts: &[&'c Coordinates], group: &str, artifact: &str) -> Option<&'c str> {
    let found = parts
        .iter()
        .find(|c| c.group_id == group && c.artifact_id == artifact);
    found.map(|c| c.version.as_str())
}

/// What Maven adds to the class path by itself when it runs tests: the
/// launcher of the platform, and the engine if a project has asked only for
/// the annotations of JUnit 5.
fn absent(parts: &[&Coordinates]) -> Vec<Coordinates> {
    let artifact = |group: &str, artifact: &str, version: &str| Coordinates {
        group_id: group.to_owned(),
        artifact_id: artifact.to_owned(),
        version: version.to_owned(),
        extension: "jar".to_owned(),
        classifier: None,
    };
    let jupiter = version(parts, "org.junit.jupiter", "junit-jupiter-api");
    let engine = version(parts, "org.junit.platform", "junit-platform-engine");
    // JUnit 5.8.2 belongs to the platform 1.8.2. Since 6 they count together.
    let platform = engine.map(str::to_owned).or_else(|| {
        let of_jupiter = jupiter?;
        Some(
            of_jupiter
                .strip_prefix("5.")
                .map_or(of_jupiter.to_owned(), |rest| format!("1.{rest}")),
        )
    });
    let Some(platform) = platform else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if engine.is_none() {
        out.push(artifact("org.junit.platform", "junit-platform-engine", &platform));
        out.extend(jupiter.map(|v| artifact("org.junit.jupiter", "junit-jupiter-engine", v)));
    }
    if version(parts, "org.junit.platform", "junit-platform-launcher").is_none() {
        out.push(artifact(
            "org.junit.platform",
            "junit-platform-launcher",
            &platform,
        ));
    }
    out
}

fn numbers(version: &str) -> Vec<u32> {
    let digits = version.split(['.', '-']).map_while(|p| p.parse().ok());
    digits.collect()
}

/// Older launchers work as well, up to the version in which engines began to
/// ask them for more.
fn older_launcher(repository: &Repository, wanted: &Coordinates) -> Option<PathBuf> {
    const DEMANDING: [u32; 2] = [1, 12];
    if wanted.artifact_id != "junit-platform-launcher" {
        return None;
    }
    let engine = numbers(&wanted.version);
    let folder = repository
        .root
        .join("org/junit/platform")
        .join(&wanted.artifact_id);
    let versions = std::fs::read_dir(folder).ok()?.flatten();
    let mut known: Vec<(Vec<u32>, PathBuf)> = versions
        .filter_map(|v| {
            let version = v.file_name().into_string().ok()?;
            let jar = v.path().join(format!("{}-{version}.jar", wanted.artifact_id));
            jar.is_file().then(|| (numbers(&version), jar))
        })
        .filter(|(v, _)| {
            v.first() == engine.first()
                && *v <= engine
                && (v.as_slice() >= &DEMANDING[..]) == (engine.as_slice() >= &DEMANDING[..])
        })
        .collect();
    known.sort();
    known.pop().map(|(_, jar)| jar)
}

/// The jars that have to be added to the class path. They are taken from the
/// local repository if they are there. Otherwise they are downloaded, but to a
/// folder of the IDE.
pub fn extra_jars(
    parts: &[&Coordinates],
    repository: &Repository,
    downloads: &Path,
    before_download: &dyn Fn(&str),
) -> Result<Vec<PathBuf>> {
    let find = |c: &Coordinates| {
        let name = format!("{}-{}.jar", c.artifact_id, c.version);
        let own = downloads.join(&name);
        let known = repository
            .existing(c)
            .or_else(|| own.is_file().then(|| own.clone()))
            .or_else(|| older_launcher(repository, c));
        if let Some(known) = known {
            return Ok(known);
        }
        before_download(&name);
        let group = c.group_id.replace('.', "/");
        let path = format!("{group}/{}/{}/{name}", c.artifact_id, c.version);
        central::download(&path, &own)
            .map_err(|e| HostError::new(ErrorCode::MissingDependencies, format!("{name}: {e}")))?;
        Ok(own)
    };
    absent(parts).iter().map(find).collect()
}

/// Compiles the runner, unless this was done before. Returns the folder with
/// its classes.
pub fn compile(framework: Framework, jdk: &Jdk, jars: &[PathBuf], cache: &Path) -> Result<PathBuf> {
    let sources = || {
        COMMON
            .into_iter()
            .chain([(framework.class(), framework.source())])
    };
    // Only these are used, and a project can have hundreds of others.
    const USED: [&str; 4] = ["junit", "hamcrest", "opentest4j", "apiguardian"];
    let used = |jar: &&PathBuf| {
        let name = jar.file_name().unwrap_or_default().to_string_lossy();
        USED.iter().any(|u| name.starts_with(u))
    };
    let jars: Vec<&PathBuf> = jars.iter().filter(used).collect();
    let key = {
        let mut h = DefaultHasher::new();
        (&jdk.home, &jdk.version, &jars).hash(&mut h);
        sources().for_each(|s| s.hash(&mut h));
        h.finish()
    };
    let target = cache.join(format!("{}-{key:016x}", framework.class().to_lowercase()));
    if target.is_dir() {
        return Ok(target);
    }

    std::fs::create_dir_all(cache)?;
    let temp = tempfile::Builder::new().prefix("compile-").tempdir_in(cache)?;
    let classes = temp.path().join("classes");
    std::fs::create_dir_all(&classes)?;
    let classpath = std::env::join_paths(jars).map_err(|e| HostError::invalid(e.to_string()))?;
    let mut args: Vec<String> = ["-nowarn", "-proc:none", "-encoding", "UTF-8"]
        .map(str::to_owned)
        .into();
    args.extend(["-d".to_owned(), classes.to_string_lossy().into_owned()]);
    args.extend(["-cp".to_owned(), classpath.to_string_lossy().into_owned()]);
    for (name, text) in sources() {
        let file = temp.path().join(format!("{name}.java"));
        std::fs::write(&file, text)?;
        args.push(file.to_string_lossy().into_owned());
    }
    let list = temp.path().join("javac.args");
    std::fs::write(
        &list,
        args.iter().map(|a| quote(a)).collect::<Vec<_>>().join("\n"),
    )?;
    let mut command = Command::new(jdk.javac());
    command
        .args(["-J-XX:+UseSerialGC", "-J-XX:TieredStopAtLevel=1"])
        .arg(format!("@{}", list.display()));
    crate::run::no_window(&mut command);
    let output = command.output()?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(HostError::new(
            ErrorCode::Io,
            format!("the test runner does not compile:\n{text}"),
        ));
    }
    if std::fs::rename(&classes, &target).is_err() && !target.is_dir() {
        return Err(HostError::new(ErrorCode::Io, "the test runner cannot be stored"));
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(list: &[&str]) -> Vec<Coordinates> {
        let one = |text: &&str| {
            let [group, artifact, version] = text.split(':').collect::<Vec<_>>()[..] else {
                panic!("{text}")
            };
            Coordinates {
                group_id: group.into(),
                artifact_id: artifact.into(),
                version: version.into(),
                extension: "jar".into(),
                classifier: None,
            }
        };
        list.iter().map(one).collect()
    }

    const API: &str = "org.junit.jupiter:junit-jupiter-api:5.8.2";
    const ENGINE: &str = "org.junit.platform:junit-platform-engine:1.8.2";
    const VINTAGE: &str = "org.junit.vintage:junit-vintage-engine:5.8.2";

    #[test]
    fn the_framework_follows_from_the_dependencies() {
        use Framework::*;
        let choose = |list: &[&str], styles: &[Style]| {
            Framework::choose(&parts(list).iter().collect::<Vec<_>>(), styles)
        };
        let old = "junit:junit:4.12";
        assert_eq!(choose(&[old], &[]), Some(JUnit4));
        assert_eq!(choose(&["junit:junit:3.8.1"], &[Style::Classic]), Some(JUnit3));
        assert_eq!(choose(&[API, ENGINE], &[]), Some(Platform));
        assert_eq!(choose(&[API, ENGINE, old], &[]), Some(Platform));
        assert_eq!(choose(&[API, ENGINE, old], &[Style::Classic]), Some(JUnit4));
        assert_eq!(choose(&[ENGINE, VINTAGE, old], &[Style::Classic]), Some(Platform));
        assert_eq!(choose(&["org.testng:testng:7.5"], &[Style::TestNg]), None);
    }

    #[test]
    fn what_maven_would_add() {
        let names = |list: &[&str]| -> Vec<String> {
            let parts = parts(list);
            let found = absent(&parts.iter().collect::<Vec<_>>());
            found
                .iter()
                .map(|c| format!("{}:{}", c.artifact_id, c.version))
                .collect()
        };
        assert_eq!(names(&[API, ENGINE]), ["junit-platform-launcher:1.8.2"]);
        assert_eq!(
            names(&[API]),
            [
                "junit-platform-engine:1.8.2",
                "junit-jupiter-engine:5.8.2",
                "junit-platform-launcher:1.8.2"
            ]
        );
        assert_eq!(
            names(&["org.junit.jupiter:junit-jupiter-api:6.0.1"])[0],
            "junit-platform-engine:6.0.1"
        );
        let launcher = "org.junit.platform:junit-platform-launcher:1.8.2";
        assert!(names(&[API, ENGINE, launcher]).is_empty());
        assert!(names(&["junit:junit:4.12"]).is_empty());
    }

    #[test]
    fn another_launcher_has_to_fit() {
        let tmp = tempfile::tempdir().unwrap();
        let repository = Repository {
            root: tmp.path().to_path_buf(),
            gradle: None,
        };
        let launcher = "org/junit/platform/junit-platform-launcher";
        for version in ["1.3.1", "1.10.2", "1.12.0", "1.13.1"] {
            let dir = tmp.path().join(launcher).join(version);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("junit-platform-launcher-{version}.jar")), "").unwrap();
        }
        let find = |engine: &str| {
            let parts = parts(&[&format!("org.junit.platform:junit-platform-engine:{engine}")]);
            let wanted = absent(&parts.iter().collect::<Vec<_>>());
            let found = older_launcher(&repository, &wanted[0])?;
            let version = found.parent()?.file_name()?;
            Some(version.to_string_lossy().into_owned())
        };
        assert_eq!(find("1.8.2").as_deref(), Some("1.3.1"));
        assert_eq!(find("1.11.4").as_deref(), Some("1.10.2"));
        assert_eq!(find("1.12.2").as_deref(), Some("1.12.0"));
        assert_eq!(find("1.2.0"), None, "newer ones ask for what is not there");
        assert_eq!(find("6.0.1"), None);
    }
}
