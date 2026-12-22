//! Java classes for the rows of tables, written the way the project does it.

use crate::error::{ErrorCode, HostError, Result};
use crate::files;
use crate::project::Project;
use crate::refactor::changes::Done;
use sampan_database::entity::{self, EntityMapping, EntityStyle, class_name};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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
    pub resources: Vec<String>,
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
    #[ts(optional)]
    pub mapper: Option<MapperTarget>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapperTarget {
    pub package: String,
    /// Resource root belonging to the same module.
    pub resources: String,
    /// Folder below the resource root, with slash separators.
    pub directory: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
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
                resources: modules
                    .get(*module)
                    .into_iter()
                    .flat_map(|m| m.resources.iter())
                    .map(|r| r.dir.to_string_lossy().into_owned())
                    .filter(|p| files::resolve(&self.root, p).is_ok())
                    .collect(),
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

    pub fn entity_draft(&self, request: &EntityRequest) -> Result<EntityDraft> {
        self.entity_files(request)?
            .into_iter()
            .next()
            .ok_or_else(|| HostError::invalid("missing entity"))
    }

    /// Resolve every destination while preparing the preview. A mapper can only
    /// go into source and resource roots of the same module.
    pub fn entity_files(&self, request: &EntityRequest) -> Result<Vec<EntityDraft>> {
        let folder = files::resolve(&self.root, &request.folder)?;
        let snapshot = self.snapshot();
        let module = snapshot
            .reactor
            .modules
            .iter()
            .find(|m| m.sources.contains(&folder))
            .ok_or_else(|| HostError::invalid("not a source folder"))?;
        let style = &request.style;
        if !entity::is_java_name(&style.name)
            || matches!(
                style.name.as_str(),
                "var" | "yield" | "record" | "sealed" | "permits"
            )
            || !style.package.is_empty() && !style.package.split('.').all(entity::is_java_name)
        {
            return Err(HostError::invalid("invalid Java class or package name"));
        }
        let connection = self.databases.get(&request.source)?;
        let table = connection.table(self, &request.schema, &request.table)?;
        if !entity::mapper::accepts(&table) {
            return Err(HostError::invalid("missing or ambiguous column names"));
        }
        let planned = |path: PathBuf, text: String| -> Result<EntityDraft> {
            let path = files::resolve(&self.root, &path.to_string_lossy())?;
            Ok(EntityDraft {
                text,
                exists: path.exists(),
                path: path.to_string_lossy().into_owned(),
            })
        };
        let java = |package: &str, class: &str| {
            folder
                .join(package.split('.').collect::<PathBuf>())
                .join(format!("{class}.java"))
        };
        let draft = planned(
            java(&style.package, &style.name),
            entity::write(connection.kind, &request.schema, &table, style),
        )?;
        let mut drafts = vec![draft];
        if let Some(target) = &request.mapper {
            let resources = files::resolve(&self.root, &target.resources)?;
            if !module.resources.iter().any(|r| r.dir == resources) {
                return Err(HostError::invalid("not a resource folder of this module"));
            }
            let mut xml = resources;
            for part in target.directory.split('/').filter(|p| !p.is_empty()) {
                if !part
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '-'))
                {
                    return Err(HostError::invalid("invalid resource directory"));
                }
                xml.push(part);
            }
            let generated =
                entity::mapper::write(connection.kind, &request.schema, &table, style, &target.package)
                    .ok_or_else(|| HostError::invalid("invalid mapper package or column names"))?;
            let class = format!("{}Mapper", style.name);
            drafts.push(planned(java(&target.package, &class), generated.java)?);
            drafts.push(planned(xml.join(format!("{class}.xml")), generated.xml)?);
        }
        Ok(drafts)
    }

    /// Rebuild from the current table. Never write a stale preview or client text.
    pub fn create_entity_files(
        self: &Arc<Self>,
        request: &EntityRequest,
        expected: &[EntityDraft],
    ) -> Result<Done> {
        let drafts = self.entity_files(request)?;
        if drafts != expected || drafts.iter().any(|d| d.exists) {
            return Err(HostError::new(
                ErrorCode::Conflict,
                "the table or output files changed",
            ));
        }
        self.create_group(
            drafts
                .into_iter()
                .map(|d| (PathBuf::from(d.path), d.text))
                .collect(),
        )
    }
}
