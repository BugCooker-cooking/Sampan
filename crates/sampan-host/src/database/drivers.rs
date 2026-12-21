//! Where the JDBC driver for a database is.
//!
//! The project usually has it among its dependencies, and then it is the one
//! the program uses as well. Otherwise one that Maven, Gradle or another IDE
//! has downloaded before will do. Nothing is downloaded without being asked.

use crate::error::{ErrorCode, HostError, Result};
use crate::project::Project;
use sampan_database::Kind;
use sampan_database::kind::Artifact;
use sampan_maven::{Artifact as Jar, ClasspathKind, Coordinates, Module, Repository, compare_versions};
use sampan_toolchain::{Machine, Os, central};
use serde::Serialize;
use std::path::{Path, PathBuf};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DriverOrigin {
    /// Somebody has picked the file.
    Chosen,
    /// A dependency of the project.
    Project,
    /// The local repository of Maven, or Gradle's cache.
    Repository,
    /// DataGrip or IntelliJ IDEA has downloaded it.
    OtherIde,
    /// Sampan has downloaded it.
    Downloaded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Driver {
    /// The file name of the jar.
    pub name: String,
    pub origin: DriverOrigin,
    /// The one with the driver first, and then what it needs.
    #[ts(type = "string[]")]
    pub jars: Vec<PathBuf>,
}

impl Driver {
    fn new(origin: DriverOrigin, jars: Vec<PathBuf>) -> Option<Self> {
        let name = jars.first()?.file_name()?.to_string_lossy().into_owned();
        Some(Driver { name, origin, jars })
    }
}

/// What can be said about the driver for a database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DriverStatus {
    pub driver: Option<Driver>,
    /// What would be downloaded: `com.mysql:mysql-connector-j:8.0.33`.
    pub download: Option<String>,
}

/// What a driver is wanted for.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'w> {
    pub kind: Kind,
    /// Its class, if the configuration names one.
    pub class: &'w str,
    /// Jars that somebody has picked.
    pub chosen: &'w [PathBuf],
    /// The module whose configuration names the database.
    pub module: Option<usize>,
    /// The Java release it has to run with.
    pub java: u32,
}

/// Some drivers have a jar for each Java release: `12.6.1.jre8`, `ojdbc11`.
fn runs_with(artifact: &str, version: &str, java: u32) -> bool {
    let release = |text: &str| text.parse::<u32>().ok();
    let of_version = version.rsplit_once(".jre").and_then(|(_, n)| release(n));
    let of_name = artifact.strip_prefix("ojdbc").and_then(release);
    of_version.or(of_name).is_none_or(|n| n <= java)
}

/// The jar of a dependency with everything that it brings along.
fn with_company(module: &Module, at: usize) -> Vec<PathBuf> {
    let all = &module.resolution.dependencies;
    let mut order = vec![at];
    let mut i = 0;
    while let Some(&next) = order.get(i) {
        for child in &all[next].children {
            if !order.contains(child) {
                order.push(*child);
            }
        }
        i += 1;
    }
    // Without its character sets, Oracle's driver cannot read some databases.
    order.extend((0..all.len()).filter(|i| all[*i].coordinates.artifact_id.starts_with("orai18n")));
    let mut jars = Vec::new();
    for i in order {
        if let Jar::File(path) = &all[i].artifact
            && !jars.contains(path)
        {
            jars.push(path.clone());
        }
    }
    jars
}

/// The driver among the dependencies of a module. Tests often have one of
/// their own, which is better than none.
fn in_module(module: &Module, wanted: &Wanted) -> Option<Driver> {
    let all = &module.resolution.dependencies;
    let known = wanted.kind.artifacts();
    let is_it = |c: &Coordinates| known.iter().any(|(g, a)| c.group_id == *g && c.artifact_id == *a);
    let find = |kind: ClasspathKind| {
        let on_path = module.resolution.classpath(kind);
        on_path.into_iter().find_map(|d| {
            let Jar::File(path) = &d.artifact else {
                return None;
            };
            (is_it(&d.coordinates) && path.is_file())
                .then(|| all.iter().position(|o| o.coordinates == d.coordinates))
                .flatten()
        })
    };
    let at = find(ClasspathKind::Runtime).or_else(|| find(ClasspathKind::Test))?;
    Driver::new(DriverOrigin::Project, with_company(module, at))
}

/// The newest one in a repository.
fn in_repository(repository: &Repository, wanted: &Wanted, origin: DriverOrigin) -> Option<Driver> {
    wanted.kind.artifacts().iter().find_map(|(group, artifact)| {
        let versions = repository.versions(group, artifact);
        let jar = versions.into_iter().find_map(|version| {
            if !runs_with(artifact, &version, wanted.java) {
                return None;
            }
            repository.existing(&Coordinates {
                group_id: (*group).to_owned(),
                artifact_id: (*artifact).to_owned(),
                version,
                extension: "jar".to_owned(),
                classifier: None,
            })
        })?;
        Driver::new(origin, vec![jar])
    })
}

/// The folders in which JetBrains' programs keep the drivers they download.
fn other_ides(machine: &Machine) -> Vec<PathBuf> {
    let base = match machine.os {
        Os::MacOs => Some(machine.home.join("Library/Application Support/JetBrains")),
        Os::Windows => machine.var_path("APPDATA").map(|d| d.join("JetBrains")),
        Os::Linux => Some(machine.home.join(".config/JetBrains")),
    };
    let programs = base
        .into_iter()
        .flat_map(|b| std::fs::read_dir(b).into_iter().flatten().flatten());
    let mut folders: Vec<PathBuf> = programs
        .map(|p| p.path().join("jdbc-drivers"))
        .filter(|d| d.is_dir())
        .collect();
    folders.sort();
    folders.reverse();
    folders
}

/// All jars in a folder and a few levels below it.
fn jars_in(folder: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            jars_in(&path, depth - 1, out);
        } else if path.extension().is_some_and(|e| e == "jar") {
            out.push(path);
        }
    }
}

fn in_folders(folders: &[PathBuf], wanted: &Wanted, origin: DriverOrigin) -> Option<Driver> {
    let mut jars = Vec::new();
    for folder in folders {
        jars_in(folder, 9, &mut jars);
    }
    wanted.kind.artifacts().iter().find_map(|(_, artifact)| {
        let mut found: Vec<(String, &PathBuf)> = jars
            .iter()
            .filter_map(|jar| {
                let stem = jar.file_stem()?.to_str()?;
                let version = stem.strip_prefix(artifact)?.strip_prefix('-')?;
                let is_version = version.starts_with(|c: char| c.is_ascii_digit());
                (is_version && runs_with(artifact, version, wanted.java)).then(|| (version.to_owned(), jar))
            })
            .collect();
        found.sort_by(|a, b| compare_versions(&b.0, &a.0));
        Driver::new(origin, vec![found.first()?.1.clone()])
    })
}

fn path_of(artifact: &Artifact) -> String {
    let Artifact { group, name, version } = artifact;
    format!(
        "{}/{name}/{version}/{name}-{version}.jar",
        group.replace('.', "/")
    )
}

impl Project {
    fn downloaded_drivers(&self) -> PathBuf {
        self.shared.dirs.data.join("drivers")
    }

    /// The driver for a database, from the closest place that has one.
    pub(super) fn find_driver(&self, wanted: &Wanted) -> Option<Driver> {
        if !wanted.chosen.is_empty() {
            let there = wanted.chosen.iter().filter(|j| j.is_file()).cloned();
            return Driver::new(DriverOrigin::Chosen, there.collect());
        }
        let snapshot = self.snapshot();
        let modules = &snapshot.reactor.modules;
        let own = wanted.module.and_then(|m| modules.get(m));
        let of_project = own
            .into_iter()
            .chain(modules)
            .find_map(|module| in_module(module, wanted));
        if of_project.is_some() {
            return of_project;
        }
        // A driver that nobody here knows can still be known by its class.
        let archives = &snapshot.classes.library.archives;
        let with_class = || {
            let class = wanted.class.trim();
            let jar = archives.iter().find(|a| !class.is_empty() && a.contains(class))?;
            Driver::new(DriverOrigin::Project, vec![jar.path.clone()])
        };
        // Or all that say they have one, and the address decides.
        let with_any = || {
            let has_one = |a: &&std::sync::Arc<sampan_java::library::Archive>| {
                a.notes
                    .iter()
                    .any(|n| &**n == "META-INF/services/java.sql.Driver")
            };
            let jars = archives.iter().filter(has_one).map(|a| a.path.clone()).collect();
            Driver::new(DriverOrigin::Project, jars)
        };
        if wanted.kind == Kind::Other {
            return with_class().or_else(with_any);
        }
        let local = self.maven_repository().with_gradle(&self.gradle_home());
        in_repository(&local, wanted, DriverOrigin::Repository)
            .or_else(|| {
                let own = Repository {
                    root: self.downloaded_drivers(),
                    gradle: None,
                };
                in_repository(&own, wanted, DriverOrigin::Downloaded)
            })
            .or_else(|| in_folders(&other_ides(self.shared.machine()), wanted, DriverOrigin::OtherIde))
    }

    pub(super) fn driver_status(&self, wanted: &Wanted) -> DriverStatus {
        let download = wanted.kind.download().filter(|a| {
            let Artifact { name, version, .. } = a;
            runs_with(name, version, wanted.java)
        });
        DriverStatus {
            driver: self.find_driver(wanted),
            download: download.map(|a| format!("{}:{}:{}", a.group, a.name, a.version)),
        }
    }

    /// Downloads a driver from Maven's central repository.
    pub(super) fn download_driver(&self, kind: Kind) -> Result<()> {
        let artifact = kind
            .download()
            .ok_or_else(|| HostError::new(ErrorCode::NoDriver, kind.name()))?;
        let path = path_of(&artifact);
        central::download(&path, &self.downloaded_drivers().join(&path))
            .map_err(|e| HostError::invalid(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(kind: Kind, java: u32) -> Wanted<'static> {
        Wanted {
            kind,
            class: "",
            chosen: &[],
            module: None,
            java,
        }
    }

    #[test]
    fn the_newest_jar_that_runs_is_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let put = |path: &str| {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        put("com/mysql/mysql-connector-j/8.0.33/mysql-connector-j-8.0.33.jar");
        put("com/mysql/mysql-connector-j/8.4.0/mysql-connector-j-8.4.0.jar");
        put("com/mysql/mysql-connector-j/9.1.0/mysql-connector-j-9.1.0.pom");
        put("com/microsoft/sqlserver/mssql-jdbc/12.6.1.jre11/mssql-jdbc-12.6.1.jre11.jar");
        put("com/microsoft/sqlserver/mssql-jdbc/12.4.0.jre8/mssql-jdbc-12.4.0.jre8.jar");
        let repository = Repository {
            root: tmp.path().to_path_buf(),
            gradle: None,
        };
        let name = |kind, java| {
            in_repository(&repository, &wanted(kind, java), DriverOrigin::Repository).map(|d| d.name)
        };
        assert_eq!(
            name(Kind::Mysql, 17).as_deref(),
            Some("mysql-connector-j-8.4.0.jar")
        );
        assert_eq!(
            name(Kind::SqlServer, 17).as_deref(),
            Some("mssql-jdbc-12.6.1.jre11.jar")
        );
        assert_eq!(
            name(Kind::SqlServer, 8).as_deref(),
            Some("mssql-jdbc-12.4.0.jre8.jar")
        );
        assert_eq!(name(Kind::Postgres, 17), None);

        // DataGrip has a folder for each driver and version around it.
        put("MySQL/9.7.0/com/mysql/mysql-connector-j/9.7.0/mysql-connector-j-9.7.0.jar");
        put("PostgreSQL/42.6.0/postgresql-42.6.0.jar");
        let folders = [tmp.path().to_path_buf()];
        let name = |kind| in_folders(&folders, &wanted(kind, 17), DriverOrigin::OtherIde).map(|d| d.name);
        assert_eq!(name(Kind::Mysql).as_deref(), Some("mysql-connector-j-9.7.0.jar"));
        assert_eq!(name(Kind::Postgres).as_deref(), Some("postgresql-42.6.0.jar"));
    }

    #[test]
    fn drivers_for_newer_java_are_passed_over() {
        assert!(runs_with("ojdbc8", "21.9.0.0", 8) && !runs_with("ojdbc11", "21.9.0.0", 8));
        assert!(runs_with("mssql-jdbc", "9.4.1.jre8", 8) && !runs_with("mssql-jdbc", "9.4.1.jre11", 8));
        assert!(runs_with("postgresql", "42.7.4", 8));
        assert_eq!(
            path_of(&Kind::Mysql.download().unwrap()),
            "com/mysql/mysql-connector-j/8.0.33/mysql-connector-j-8.0.33.jar"
        );
    }
}
