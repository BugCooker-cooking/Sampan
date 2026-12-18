//! Gradle installations, found by reading folders. Gradle itself is not
//! started: that takes seconds and may download a distribution.

use crate::machine::{Machine, Os, subdirs};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GradleTool {
    /// The folder of the installation, with `bin` and `lib` in it.
    #[ts(type = "string")]
    pub home: PathBuf,
    /// The `gradle` or `gradle.bat` script.
    #[ts(type = "string")]
    pub launcher: PathBuf,
    pub version: Option<String>,
    pub origin: GradleOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GradleOrigin {
    Manual,
    Environment,
    Path,
    Sdkman,
    Homebrew,
    Scoop,
}

/// Lists the Gradle installations of this computer, the chosen one first.
pub fn locate(machine: &Machine, manual: Option<&Path>) -> Vec<GradleTool> {
    use GradleOrigin::*;
    let mut tools: Vec<GradleTool> = manual
        .and_then(|dir| found(dir, Manual, machine))
        .into_iter()
        .collect();
    tools.extend(
        machine
            .var_path("GRADLE_HOME")
            .and_then(|dir| found(&dir, Environment, machine)),
    );
    for dir in machine.path_dirs() {
        if let Ok(real) = std::fs::canonicalize(dir.join(script(machine)))
            && let Some(home) = real.parent().and_then(std::path::Path::parent)
        {
            tools.extend(found(home, Path, machine));
        }
    }
    let newest_below = |dir: PathBuf, origin| {
        let mut dirs = subdirs(&dir);
        dirs.retain(|d| d.file_name().is_some_and(|n| n != "current"));
        dirs.sort_by(|a, b| compare_versions(&a.to_string_lossy(), &b.to_string_lossy()));
        dirs.iter()
            .rev()
            .filter_map(|d| found(d, origin, machine))
            .collect::<Vec<_>>()
    };
    tools.extend(newest_below(
        machine.home.join(".sdkman/candidates/gradle"),
        Sdkman,
    ));
    for prefix in ["/opt/homebrew/opt/gradle", "/usr/local/opt/gradle"] {
        tools.extend(found(&machine.at(prefix), Homebrew, machine));
    }
    if machine.os == Os::Windows {
        tools.extend(found(
            &machine.home.join("scoop/apps/gradle/current"),
            Scoop,
            machine,
        ));
    }

    let mut seen = HashSet::new();
    tools.retain(|t| seen.insert(std::fs::canonicalize(&t.launcher).unwrap_or_else(|_| t.launcher.clone())));
    tools
}

/// The installation in `dir`, which the user has chosen.
pub fn at_home(dir: &Path, machine: &Machine) -> Option<GradleTool> {
    found(dir, GradleOrigin::Manual, machine)
}

fn script(machine: &Machine) -> &'static str {
    if machine.os == Os::Windows {
        "gradle.bat"
    } else {
        "gradle"
    }
}

fn found(dir: &Path, origin: GradleOrigin, machine: &Machine) -> Option<GradleTool> {
    // Homebrew keeps the real installation in `libexec`.
    [dir.join("libexec"), dir.to_path_buf()]
        .into_iter()
        .find_map(|home| {
            let launcher = home.join("bin").join(script(machine));
            if !launcher.is_file() {
                return None;
            }
            let version = std::fs::read_dir(home.join("lib")).ok().and_then(|entries| {
                entries.flatten().find_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    let rest = ["gradle-launcher-", "gradle-core-api-", "gradle-base-services-"]
                        .iter()
                        .find_map(|prefix| name.strip_prefix(prefix))?;
                    Some(rest.strip_suffix(".jar")?.to_owned())
                })
            });
            Some(GradleTool {
                home,
                launcher,
                version,
                origin,
            })
        })
}

/// The version of Gradle that the wrapper of a build downloads, as its
/// `gradle-wrapper.properties` says.
pub fn wrapper_version(build: &Path) -> Option<String> {
    let text = std::fs::read_to_string(build.join("gradle/wrapper/gradle-wrapper.properties")).ok()?;
    let url = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("distributionUrl"))?;
    let file = url.rsplit('/').next()?;
    let rest = file.strip_prefix("gradle-")?;
    let version = rest
        .strip_suffix(".zip")?
        .trim_end_matches("-bin")
        .trim_end_matches("-all");
    (!version.is_empty()).then(|| version.to_owned())
}

/// Orders `8.9` before `8.10`.
fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let numbers = |s: &str| -> Vec<u64> {
        let name = s.rsplit(['/', '\\']).next().unwrap_or(s);
        name.split(['.', '-'])
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    numbers(a).cmp(&numbers(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn install(dir: &Path, version: &str) {
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("lib")).unwrap();
        fs::write(dir.join("bin/gradle"), "").unwrap();
        fs::write(dir.join("bin/gradle.bat"), "").unwrap();
        fs::write(dir.join(format!("lib/gradle-launcher-{version}.jar")), "").unwrap();
    }

    #[test]
    fn finds_installations_and_their_versions() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        install(&home.join(".sdkman/candidates/gradle/8.9"), "8.9");
        install(&home.join(".sdkman/candidates/gradle/8.10.2"), "8.10.2");
        install(&root.path().join("opt/homebrew/opt/gradle/libexec"), "9.1.0");
        install(&root.path().join("chosen"), "7.6.4");
        let machine = Machine {
            os: Os::MacOs,
            home,
            root: root.path().to_path_buf(),
            vars: std::collections::HashMap::new(),
        };

        let tools = locate(&machine, Some(&root.path().join("chosen")));
        let found: Vec<(Option<&str>, GradleOrigin)> =
            tools.iter().map(|t| (t.version.as_deref(), t.origin)).collect();
        assert_eq!(
            found,
            [
                (Some("7.6.4"), GradleOrigin::Manual),
                (Some("8.10.2"), GradleOrigin::Sdkman),
                (Some("8.9"), GradleOrigin::Sdkman),
                (Some("9.1.0"), GradleOrigin::Homebrew),
            ]
        );
        assert!(tools[3].home.ends_with("libexec"));
        assert_eq!(at_home(&root.path().join("nothing"), &machine), None);
    }

    #[test]
    fn reads_the_version_of_the_wrapper() {
        let build = tempfile::tempdir().unwrap();
        assert_eq!(wrapper_version(build.path()), None);
        fs::create_dir_all(build.path().join("gradle/wrapper")).unwrap();
        let properties = "distributionBase=GRADLE_USER_HOME\ndistributionUrl=https\\://services.gradle.org/distributions/gradle-8.10.2-bin.zip\n";
        fs::write(
            build.path().join("gradle/wrapper/gradle-wrapper.properties"),
            properties,
        )
        .unwrap();
        assert_eq!(wrapper_version(build.path()).as_deref(), Some("8.10.2"));
        let all = "distributionUrl=https\\://mirrors.example.com/gradle/gradle-9.0-all.zip";
        fs::write(build.path().join("gradle/wrapper/gradle-wrapper.properties"), all).unwrap();
        assert_eq!(wrapper_version(build.path()).as_deref(), Some("9.0"));
    }
}
