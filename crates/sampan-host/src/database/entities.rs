//! Java classes for the rows of tables, written the way the project does it.

use crate::error::{HostError, Result};
use crate::project::Project;
use sampan_database::entity::{self, EntityMapping, EntityStyle, class_name};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use ts_rs::TS;

/// What fits a table in this project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntityDefaults {
    pub style: EntityStyle,
    /// The folder with sources that it should be in.
    pub folder: String,
    /// All of them, each with the packages there are.
    pub folders: Vec<SourceFolder>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceFolder {
    pub path: String,
    /// Relative to the project.
    pub name: String,
    pub packages: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntityRequest {
    pub source: String,
    pub schema: String,
    pub table: String,
    pub style: EntityStyle,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntityDraft {
    pub text: String,
    pub path: String,
    /// There is a file already.
    pub exists: bool,
}

/// How likely a package with this name holds entities.
fn weight(package: &str) -> usize {
    match package.rsplit('.').next().unwrap_or("") {
        "entity" | "entities" => 4,
        "po" | "dataobject" | "pojo" => 3,
        "domain" | "model" => 2,
        "bean" | "beans" | "dao" => 1,
        _ => 0,
    }
}

/// Where entities go if there is no package for them yet.
fn inside(package: &str) -> String {
    if package.is_empty() {
        "entity".to_owned()
    } else {
        format!("{package}.entity")
    }
}

/// The package that all of these are in: `shop` for `shop.web` and `shop.order`.
fn shared_package<'a>(packages: impl IntoIterator<Item = &'a str>) -> String {
    let mut packages = packages.into_iter().map(|p| p.split('.').collect::<Vec<_>>());
    let first = packages.next().unwrap_or_default();
    let shared = packages.fold(first, |shared, next| {
        let same = shared.iter().zip(&next).take_while(|(a, b)| a == b).count();
        shared[..same].to_vec()
    });
    shared.join(".")
}

impl Project {
    pub fn entity_defaults(&self, source: &str, table: &str) -> Result<EntityDefaults> {
        let snapshot = self.snapshot();
        let modules = &snapshot.reactor.modules;
        // How many classes there are in each package of each folder.
        let mut counts: HashMap<(usize, &Path), HashMap<&str, usize>> = HashMap::new();
        let mut folders: Vec<(usize, &Path)> = Vec::new();
        for module in modules {
            for folder in &module.sources {
                if folder.is_dir() {
                    folders.push((module.id, folder));
                }
            }
        }
        for (path, unit) in snapshot.index.java_files() {
            let home = folders
                .iter()
                .filter(|(_, folder)| path.starts_with(folder))
                .max_by_key(|(_, folder)| folder.components().count());
            if let Some(home) = home {
                let packages = counts.entry(*home).or_default();
                *packages.entry(unit.package.as_str()).or_default() += 1;
            }
        }
        // The best place is the package that has most of them already.
        let of_source = self.source(source)?.module;
        let best = counts
            .iter()
            .flat_map(|(home, packages)| {
                packages
                    .iter()
                    .map(move |(package, count)| (home, *package, *count))
            })
            .filter(|(_, package, _)| weight(package) > 0)
            .max_by_key(|((module, _), package, count)| {
                (
                    weight(package),
                    *count,
                    Some(*module) == of_source,
                    std::cmp::Reverse(*package),
                )
            });
        let main = || {
            // Without any, next to the class that starts the program.
            let all = snapshot.index.main_types();
            let (class, _) = all.iter().find(|(_, is_spring)| *is_spring)?;
            let path = crate::index::source_path(class)?;
            let home = folders.iter().find(|(_, folder)| path.starts_with(folder))?;
            Some((*home, inside(&class.unit()?.package)))
        };
        let others = || {
            // Or else below what the classes of the module have in common.
            let (home, packages) = counts.iter().max_by_key(|((module, folder), packages)| {
                let is_here = Some(*module) == of_source;
                (
                    is_here,
                    packages.values().sum::<usize>(),
                    std::cmp::Reverse(*folder),
                )
            })?;
            Some((*home, inside(&shared_package(packages.keys().copied()))))
        };
        let (home, package) = best
            .map(|(home, package, _)| (*home, package.to_owned()))
            .or_else(main)
            .or_else(others)
            .or_else(|| Some((*folders.first()?, inside(""))))
            .ok_or_else(|| HostError::not_found("a folder for sources"))?;

        // What the classes there can use.
        let library = &snapshot.classes.library;
        let visible = snapshot.classes.visible.get(home.0);
        let has = |class: &str| library.archive_of(class, visible).is_some();
        let mapping = if has("com.baomidou.mybatisplus.annotation.TableName") {
            EntityMapping::MybatisPlus
        } else if has("jakarta.persistence.Entity") {
            EntityMapping::Jakarta
        } else if has("javax.persistence.Entity") {
            EntityMapping::Javax
        } else {
            EntityMapping::None
        };
        let folder_view = |(module, folder): &(usize, &Path)| {
            let mut packages: Vec<String> = counts
                .get(&(*module, *folder))
                .map(|p| p.keys().map(|n| (*n).to_owned()).collect())
                .unwrap_or_default();
            packages.sort_by_key(|p| (std::cmp::Reverse(weight(p)), p.clone()));
            SourceFolder {
                path: folder.to_string_lossy().into_owned(),
                name: folder
                    .strip_prefix(&self.root)
                    .unwrap_or(folder)
                    .to_string_lossy()
                    .replace('\\', "/"),
                packages,
            }
        };
        Ok(EntityDefaults {
            style: EntityStyle {
                package,
                name: class_name(table),
                mapping,
                lombok: has("lombok.Data"),
            },
            folder: home.1.to_string_lossy().into_owned(),
            folders: folders.iter().map(folder_view).collect(),
        })
    }

    /// The class for a table, and where it belongs.
    pub fn entity_draft(&self, request: &EntityRequest) -> Result<EntityDraft> {
        let connection = self.databases.get(&request.source)?;
        let table = connection.table(self, &request.schema, &request.table)?;
        let path = self.entity_path(&request.folder, &request.style)?;
        Ok(EntityDraft {
            text: entity::write(connection.kind, &request.schema, &table, &request.style),
            exists: path.exists(),
            path: path.to_string_lossy().into_owned(),
        })
    }

    fn entity_path(&self, folder: &str, style: &EntityStyle) -> Result<PathBuf> {
        let is_name = |name: &str| {
            let mut letters = name.chars();
            letters
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                && letters.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        };
        let parts: Vec<&str> = style.package.split('.').filter(|p| !p.is_empty()).collect();
        if !is_name(&style.name) || !parts.iter().all(|p| is_name(p)) {
            return Err(HostError::invalid("that is no name for a class"));
        }
        let folder = crate::files::resolve(&self.root, folder)?;
        let package: PathBuf = parts.iter().collect();
        Ok(folder.join(package).join(format!("{}.java", style.name)))
    }
}
