//! Maven discovery, and a verified download for computers without one.

use crate::machine::{Machine, Os, subdirs};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MavenTool {
    /// The `mvn` or `mvnw` script to start.
    #[ts(type = "string")]
    pub launcher: PathBuf,
    pub version: Option<String>,
    pub origin: MavenOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MavenOrigin {
    Manual,
    Wrapper,
    Environment,
    Path,
    Sdkman,
    Homebrew,
    /// Downloaded by Sampan.
    Managed,
    /// The copy that ships inside an installed IntelliJ IDEA.
    IntelliJ,
}

/// Lists usable Maven installations, the preferred one first.
pub fn locate(
    machine: &Machine,
    project: Option<&Path>,
    manual: Option<&Path>,
    managed_dir: &Path,
) -> Vec<MavenTool> {
    use MavenOrigin::*;
    let mut tools: Vec<MavenTool> = manual
        .and_then(|dir| at_home(dir, Manual, machine))
        .into_iter()
        .collect();

    if let Some(project) = project {
        let launcher = project.join(if machine.os == Os::Windows {
            "mvnw.cmd"
        } else {
            "mvnw"
        });
        if launcher.is_file() {
            let version = std::fs::read_to_string(project.join(".mvn/wrapper/maven-wrapper.properties"))
                .ok()
                .and_then(|text| wrapper_version(&text));
            tools.push(MavenTool {
                launcher,
                version,
                origin: Wrapper,
            });
        }
    }
    for name in ["MAVEN_HOME", "M2_HOME"] {
        tools.extend(
            machine
                .var_path(name)
                .and_then(|dir| at_home(&dir, Environment, machine)),
        );
    }
    for dir in machine.path_dirs() {
        if let Ok(real) = std::fs::canonicalize(dir.join(script(machine)))
            && let Some(home) = real.parent().and_then(std::path::Path::parent)
        {
            tools.extend(at_home(home, Path, machine));
        }
    }
    let newest_below = |dir: PathBuf, origin| {
        subdirs(&dir)
            .iter()
            .rev()
            .filter_map(|d| at_home(d, origin, machine))
            .collect::<Vec<_>>()
    };
    tools.extend(newest_below(
        machine.home.join(".sdkman/candidates/maven"),
        Sdkman,
    ));
    for prefix in ["/opt/homebrew/opt/maven", "/usr/local/opt/maven"] {
        tools.extend(at_home(&machine.at(prefix), Homebrew, machine));
    }
    tools.extend(newest_below(managed_dir.to_path_buf(), Managed));
    tools.extend(
        intellij_plugins(machine)
            .iter()
            .filter_map(|p| at_home(&p.join("maven/lib/maven3"), IntelliJ, machine)),
    );

    let mut seen = HashSet::new();
    tools.retain(|t| seen.insert(std::fs::canonicalize(&t.launcher).unwrap_or_else(|_| t.launcher.clone())));
    tools
}

fn script(machine: &Machine) -> &'static str {
    if machine.os == Os::Windows {
        "mvn.cmd"
    } else {
        "mvn"
    }
}

fn at_home(dir: &Path, origin: MavenOrigin, machine: &Machine) -> Option<MavenTool> {
    // Homebrew keeps the real installation in `libexec`.
    [dir.join("libexec"), dir.to_path_buf()]
        .into_iter()
        .find_map(|home| {
            let launcher = home.join("bin").join(script(machine));
            let version = std::fs::read_dir(home.join("lib"))
                .ok()?
                .flatten()
                .find_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    Some(name.strip_prefix("maven-core-")?.strip_suffix(".jar")?.to_owned())
                })?;
            launcher.is_file().then_some(MavenTool {
                launcher,
                version: Some(version),
                origin,
            })
        })
}

fn wrapper_version(properties: &str) -> Option<String> {
    let url = properties
        .lines()
        .find_map(|l| l.trim().strip_prefix("distributionUrl"))?;
    let file = url.rsplit('/').next()?;
    Some(
        file.strip_prefix("apache-maven-")?
            .split("-bin")
            .next()?
            .to_owned(),
    )
}

fn intellij_plugins(machine: &Machine) -> Vec<PathBuf> {
    let named_idea = |dir: PathBuf| {
        subdirs(&dir)
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("IntelliJ IDEA"))
            })
            .collect::<Vec<_>>()
    };
    match machine.os {
        Os::MacOs => [machine.at("/Applications"), machine.home.join("Applications")]
            .into_iter()
            .flat_map(named_idea)
            .map(|app| app.join("Contents/plugins"))
            .collect(),
        Os::Windows => [
            machine.var_path("ProgramFiles").map(|p| p.join("JetBrains")),
            machine.var_path("LOCALAPPDATA").map(|p| p.join("Programs")),
        ]
        .into_iter()
        .flatten()
        .flat_map(named_idea)
        .map(|app| app.join("plugins"))
        .collect(),
        Os::Linux => subdirs(&machine.home.join(".local/share/JetBrains/Toolbox/apps"))
            .into_iter()
            .map(|app| app.join("plugins"))
            .collect(),
    }
}

pub const MANAGED_VERSION: &str = "3.9.16";
/// Published next to the archive on archive.apache.org. Because the download
/// is checked against this value, it may come from any mirror.
const MANAGED_SHA512: &str = "ed41650d42485cfc243fad22158caf9cbb5dc408ce7a09ddb94dd42a019de929ca43065bfa450612cf12bf78b5cafa3884b96c090de326ff590448c933454af3";
const MIRRORS: [&str; 3] = [
    "https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven",
    "https://maven.aliyun.com/repository/public/org/apache/maven/apache-maven",
    "https://archive.apache.org/dist/maven/maven-3",
];

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("no mirror could be reached: {0}")]
    Download(String),
    #[error("the downloaded archive does not match its published checksum")]
    Checksum,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the archive is damaged: {0}")]
    Archive(#[from] zip::result::ZipError),
}

/// Downloads Apache Maven into `managed_dir`. `progress` receives the bytes
/// read so far and the total, if the server sent one.
pub fn install(managed_dir: &Path, progress: &dyn Fn(u64, Option<u64>)) -> Result<MavenTool, InstallError> {
    let archive = download(progress)?;
    let machine = Machine::current();
    unpack(&archive, managed_dir)?;
    let home = managed_dir.join(format!("apache-maven-{MANAGED_VERSION}"));
    at_home(&home, MavenOrigin::Managed, &machine).ok_or(InstallError::Checksum)
}

fn download(progress: &dyn Fn(u64, Option<u64>)) -> Result<Vec<u8>, InstallError> {
    let mut last_error = String::new();
    for mirror in MIRRORS {
        let dir = if mirror.contains("archive.apache.org") {
            format!("{mirror}/{MANAGED_VERSION}/binaries")
        } else {
            format!("{mirror}/{MANAGED_VERSION}")
        };
        match fetch(&format!("{dir}/apache-maven-{MANAGED_VERSION}-bin.zip"), progress) {
            Ok(bytes) if hex(&Sha512::digest(&bytes)) == MANAGED_SHA512 => return Ok(bytes),
            Ok(_) => return Err(InstallError::Checksum),
            Err(e) => last_error = e,
        }
    }
    Err(InstallError::Download(last_error))
}

pub(crate) fn fetch(url: &str, progress: &dyn Fn(u64, Option<u64>)) -> Result<Vec<u8>, String> {
    let request = ureq::get(url).config();
    // Some networks swallow requests without an answer.
    let request = request.timeout_connect(Some(Duration::from_secs(10))).build();
    let mut response = request.call().map_err(|e| e.to_string())?;
    let total = response.body().content_length();
    let mut reader = response.body_mut().as_reader();
    let (mut bytes, mut chunk) = (Vec::new(), [0u8; 64 * 1024]);
    loop {
        match reader.read(&mut chunk).map_err(|e| e.to_string())? {
            0 => return Ok(bytes),
            n => bytes.extend_from_slice(&chunk[..n]),
        }
        progress(bytes.len() as u64, total);
    }
}

fn unpack(archive: &[u8], into: &Path) -> Result<(), InstallError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        // `enclosed_name` refuses names that would leave the directory.
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let target = into.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        std::fs::File::create(&target)?.write_all(&bytes)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn fake(home: &Path, version: &str) {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::create_dir_all(home.join("lib")).unwrap();
        std::fs::write(home.join("bin/mvn"), "").unwrap();
        std::fs::write(home.join(format!("lib/maven-core-{version}.jar")), "").unwrap();
    }

    #[test]
    fn the_project_wrapper_wins_and_the_idea_copy_is_the_last_resort() {
        let tmp = tempfile::tempdir().unwrap();
        let m = Machine {
            os: Os::MacOs,
            home: tmp.path().join("home"),
            root: tmp.path().to_path_buf(),
            vars: HashMap::new(),
        };
        fake(
            &tmp.path()
                .join("Applications/IntelliJ IDEA.app/Contents/plugins/maven/lib/maven3"),
            "3.9.11",
        );
        fake(&tmp.path().join("opt/homebrew/opt/maven/libexec"), "3.9.16");
        let project = tmp.path().join("project");
        std::fs::create_dir_all(project.join(".mvn/wrapper")).unwrap();
        std::fs::write(project.join("mvnw"), "").unwrap();
        std::fs::write(
            project.join(".mvn/wrapper/maven-wrapper.properties"),
            "distributionUrl=https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven/3.8.7/apache-maven-3.8.7-bin.zip\n",
        )
        .unwrap();

        let tools = locate(&m, Some(&project), None, &tmp.path().join("managed"));
        let summary: Vec<_> = tools
            .iter()
            .map(|t| (t.origin, t.version.as_deref().unwrap()))
            .collect();
        assert_eq!(
            summary,
            [
                (MavenOrigin::Wrapper, "3.8.7"),
                (MavenOrigin::Homebrew, "3.9.16"),
                (MavenOrigin::IntelliJ, "3.9.11")
            ]
        );
    }

    #[test]
    fn unpacking_keeps_files_inside_the_target_directory() {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for name in ["apache-maven-x/bin/mvn", "../escaped.txt"] {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"x").unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let tmp = tempfile::tempdir().unwrap();
        unpack(&bytes, &tmp.path().join("tools")).unwrap();
        assert!(tmp.path().join("tools/apache-maven-x/bin/mvn").is_file());
        assert!(!tmp.path().join("escaped.txt").exists());
    }
}
