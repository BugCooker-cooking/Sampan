//! JDK discovery. Every JDK since 8 describes itself in a `release` file.

use crate::machine::{Machine, Os, subdirs};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Jdk {
    #[ts(type = "string")]
    pub home: PathBuf,
    /// As the JDK reports it, for example `17.0.19` or `1.8.0_402`.
    pub version: String,
    /// 8 for `1.8.0_402`, 17 for `17.0.19`.
    pub major: u32,
    pub vendor: Option<String>,
    pub arch: Option<String>,
    pub origin: JdkOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum JdkOrigin {
    Manual,
    JavaHome,
    Path,
    System,
    Homebrew,
    Sdkman,
    IntelliJ,
    Asdf,
    Mise,
    Gradle,
    Scoop,
}

impl Jdk {
    pub fn java(&self) -> PathBuf {
        self.tool("java")
    }

    pub fn javac(&self) -> PathBuf {
        self.tool("javac")
    }

    fn tool(&self, name: &str) -> PathBuf {
        self.home.join("bin").join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_owned()
        })
    }
}

/// Reads the JDK in `dir`. Accepts the JDK home itself and the directories
/// around it, such as a macOS `.jdk` bundle. A runtime without a compiler is
/// not a JDK.
pub fn inspect(dir: &Path, origin: JdkOrigin, machine: &Machine) -> Option<Jdk> {
    [
        dir.join("Contents/Home"),
        dir.join("libexec/openjdk.jdk/Contents/Home"),
        dir.to_path_buf(),
    ]
    .into_iter()
    .filter(|home| home.join("bin").join(machine.exe("javac")).is_file())
    .find_map(|home| {
        let release = std::fs::read_to_string(home.join("release")).ok()?;
        let field = |key: &str| {
            release.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim() == key)
                    .then(|| v.trim().trim_matches('"').to_owned())
                    .filter(|v| !v.is_empty())
            })
        };
        let version = field("JAVA_VERSION")?;
        Some(Jdk {
            major: major_version(&version)?,
            version,
            vendor: field("IMPLEMENTOR"),
            arch: field("OS_ARCH"),
            // Links such as Homebrew's `opt/openjdk` all lead to one JDK.
            home: std::fs::canonicalize(&home).map(strip_verbatim).unwrap_or(home),
            origin,
        })
    })
}

/// Lists the installed JDKs, newest first, each one once.
pub fn discover(machine: &Machine, manual: &[PathBuf]) -> Vec<Jdk> {
    use JdkOrigin::*;
    let mut candidates: Vec<(PathBuf, JdkOrigin)> = manual.iter().map(|p| (p.clone(), Manual)).collect();
    let mut below = |dir: PathBuf, origin: JdkOrigin| {
        candidates.extend(subdirs(&dir).into_iter().map(|p| (p, origin)));
    };

    below(machine.home.join(".sdkman/candidates/java"), Sdkman);
    below(machine.home.join(".jdks"), IntelliJ);
    below(machine.home.join(".asdf/installs/java"), Asdf);
    below(machine.home.join(".local/share/mise/installs/java"), Mise);
    below(machine.home.join(".gradle/jdks"), Gradle);

    match machine.os {
        Os::MacOs => {
            below(machine.home.join("Library/Java/JavaVirtualMachines"), System);
            below(machine.at("/Library/Java/JavaVirtualMachines"), System);
            for prefix in ["/opt/homebrew/opt", "/usr/local/opt"] {
                candidates.extend(
                    subdirs(&machine.at(prefix))
                        .into_iter()
                        .filter(|p| {
                            p.file_name()
                                .is_some_and(|n| n.to_string_lossy().starts_with("openjdk"))
                        })
                        .map(|p| (p, Homebrew)),
                );
            }
        }
        Os::Linux => {
            for dir in ["/usr/lib/jvm", "/usr/java", "/opt/java", "/opt"] {
                below(machine.at(dir), System);
            }
        }
        Os::Windows => {
            let vendors = [
                "Java",
                "Eclipse Adoptium",
                "Eclipse Foundation",
                "Microsoft",
                "Zulu",
                "Amazon Corretto",
                "BellSoft",
                "Semeru",
                "OpenJDK",
            ];
            for base in ["ProgramFiles", "ProgramFiles(x86)"]
                .iter()
                .filter_map(|v| machine.var_path(v))
            {
                for vendor in vendors {
                    below(base.join(vendor), System);
                }
            }
            if let Some(local) = machine.var_path("LOCALAPPDATA") {
                for vendor in vendors {
                    below(local.join("Programs").join(vendor), System);
                }
            }
            candidates.extend(
                subdirs(&machine.home.join("scoop/apps"))
                    .into_iter()
                    .map(|p| (p.join("current"), Scoop)),
            );
        }
    }

    candidates.extend(machine.var_path("JAVA_HOME").map(|p| (p, JavaHome)));
    for dir in machine.path_dirs() {
        let javac = dir.join(machine.exe("javac"));
        // `/usr/bin/javac` on macOS is a stub, which `inspect` turns down
        // because there is no `release` file next to it.
        if let Ok(real) = std::fs::canonicalize(&javac)
            && let Some(home) = real.parent().and_then(std::path::Path::parent)
        {
            candidates.push((home.to_path_buf(), Path));
        }
    }

    let mut seen = HashSet::new();
    let mut jdks: Vec<Jdk> = candidates
        .into_iter()
        .filter_map(|(dir, origin)| inspect(&dir, origin, machine))
        .filter(|jdk| seen.insert(jdk.home.clone()))
        .collect();
    jdks.sort_by_cached_key(|j| (Reverse(version_numbers(&j.version)), j.home.clone()));
    jdks
}

/// Picks the JDK for code that targets `target`: the same release if it is
/// installed, otherwise the closest newer one, which can still compile it.
pub fn choose(jdks: &[Jdk], target: Option<u32>) -> Option<&Jdk> {
    let Some(target) = target else {
        return jdks
            .iter()
            .find(|j| j.origin == JdkOrigin::JavaHome)
            .or_else(|| jdks.first());
    };
    jdks.iter()
        .filter(|j| j.major >= target)
        .min_by_key(|j| (j.major, Reverse(version_numbers(&j.version))))
        .or_else(|| jdks.iter().max_by_key(|j| j.major))
}

pub fn major_version(version: &str) -> Option<u32> {
    let numbers = version_numbers(version);
    match numbers.as_slice() {
        [1, minor, ..] => Some(*minor),
        [major, ..] => Some(*major),
        [] => None,
    }
}

fn version_numbers(version: &str) -> Vec<u32> {
    version
        .split(['.', '_', '+', '-'])
        .map_while(|part| part.parse().ok())
        .collect()
}

/// `canonicalize` returns `\\?\C:\…` on Windows, which `java` does not accept.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if !plain.starts_with("UNC") => PathBuf::from(plain),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn fake(home: &Path, version: &str, with_compiler: bool) {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(
            home.join("release"),
            format!("IMPLEMENTOR=\"Acme\"\nJAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
        if with_compiler {
            std::fs::write(home.join("bin/javac"), "").unwrap();
            std::fs::write(home.join("bin/javac.exe"), "").unwrap();
        }
    }

    fn machine(root: &Path, os: Os) -> Machine {
        Machine {
            os,
            home: root.join("home"),
            root: root.to_path_buf(),
            vars: HashMap::new(),
        }
    }

    #[test]
    fn versions_before_and_after_java_9() {
        assert_eq!(major_version("1.8.0_402"), Some(8));
        assert_eq!(major_version("17.0.19"), Some(17));
        assert_eq!(major_version("27-ea"), Some(27));
        assert_eq!(major_version(""), None);
    }

    #[test]
    fn finds_jdks_in_every_usual_place_and_lists_each_once() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = machine(tmp.path(), Os::MacOs);
        fake(
            &m.home
                .join("Library/Java/JavaVirtualMachines/t17.jdk/Contents/Home"),
            "17.0.9",
            true,
        );
        fake(
            &tmp.path()
                .join("opt/homebrew/opt/openjdk@25/libexec/openjdk.jdk/Contents/Home"),
            "25.0.1",
            true,
        );
        fake(&m.home.join(".jdks/corretto-1.8"), "1.8.0_402", true);
        fake(&m.home.join(".sdkman/candidates/java/21-jre"), "21.0.1", false);
        m.vars.insert(
            "JAVA_HOME".into(),
            m.home
                .join("Library/Java/JavaVirtualMachines/t17.jdk/Contents/Home")
                .display()
                .to_string(),
        );

        let found = discover(&m, &[]);
        assert_eq!(found.iter().map(|j| j.major).collect::<Vec<_>>(), [25, 17, 8]);
        assert_eq!(found[0].origin, JdkOrigin::Homebrew);
        assert_eq!(found[1].vendor.as_deref(), Some("Acme"));
    }

    #[test]
    fn windows_locations() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = machine(tmp.path(), Os::Windows);
        let files = tmp.path().join("Program Files");
        fake(
            &files.join("Eclipse Adoptium/jdk-17.0.9.9-hotspot"),
            "17.0.9",
            true,
        );
        fake(&m.home.join("scoop/apps/temurin8-jdk/current"), "1.8.0_402", true);
        m.vars.insert("PROGRAMFILES".into(), files.display().to_string());
        assert_eq!(
            discover(&m, &[]).iter().map(|j| j.major).collect::<Vec<_>>(),
            [17, 8]
        );
    }

    #[test]
    fn picks_the_matching_release_then_the_next_newer_one() {
        let jdk = |major: u32| Jdk {
            home: PathBuf::from(format!("/jdk{major}")),
            version: format!("{major}.0.1"),
            major,
            vendor: None,
            arch: None,
            origin: JdkOrigin::System,
        };
        let installed = [jdk(25), jdk(17), jdk(8)];
        assert_eq!(choose(&installed, Some(8)).unwrap().major, 8);
        assert_eq!(choose(&installed, Some(11)).unwrap().major, 17);
        assert_eq!(choose(&installed, Some(26)).unwrap().major, 25);
        assert_eq!(choose(&installed, None).unwrap().major, 25);
        assert!(choose(&[], Some(8)).is_none());
    }
}
