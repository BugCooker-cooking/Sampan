//! The tables that the files of a project tell about: its SQL scripts, and the
//! classes that are for a table. They are what there is to choose from as long
//! as nobody has connected to the database.

use super::consoles::natural;
use super::mapped::{self, Mapped};
use crate::files::decode;
use crate::index::Index;
use crate::nav::{Location, span_at};
use crate::project::{Classes, Project, Snapshot};
use parking_lot::Mutex;
use rayon::prelude::*;
use sampan_database::script::Scripts;
use sampan_database::{Kind, Structure};
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};

/// Larger ones are full of data.
const LARGEST: u64 = 32 << 20;
/// Nobody changes a file and needs its tables sooner than this.
pub(super) const PATIENCE: Duration = Duration::from_secs(2);

/// What the files of a project say about its tables.
#[derive(Default)]
pub(super) struct OwnTables {
    files: Vec<Arc<Path>>,
    scripts: Arc<Scripts>,
    mapped: Arc<Vec<Mapped>>,
    /// Whether the classes say something that is in no script.
    pub has_classes: bool,
    pub structure: Structure,
}

impl OwnTables {
    /// The scripts that say something about tables.
    pub fn files(&self) -> Vec<Arc<Path>> {
        let used = self.scripts.used();
        used.into_iter()
            .filter_map(|i| self.files.get(i).cloned())
            .collect()
    }

    /// Where a table or one of its columns is written.
    pub fn place(&self, project: &Project, table: &str, column: Option<&str>) -> Option<Location> {
        if let Some(place) = self.scripts.place(table, column) {
            let path = self.files.get(place.script)?;
            let (text, _) = decode(std::fs::read(path).ok()?)?;
            // It may have changed a moment ago.
            let name = text.get(place.at.clone())?;
            return Some(Location {
                path: path.to_string_lossy().into_owned(),
                library_type: None,
                span: span_at(&text, place.at.start, name.len()),
                title: column.unwrap_or(table).to_owned(),
                container: path.file_name()?.to_string_lossy().into_owned(),
            });
        }
        let found = self
            .mapped
            .iter()
            .find(|m| m.table.name.eq_ignore_ascii_case(table))?;
        let field = column.and_then(|name| {
            let columns = &found.table.columns;
            let i = columns.iter().position(|c| c.name.eq_ignore_ascii_case(name))?;
            found.fields.get(i)
        });
        Some(match field {
            Some(field) => project.locate_member(field),
            None => project.locate_type(&found.class),
        })
    }
}

/// A file as it was when it was read.
type Stamp = (Arc<Path>, Option<SystemTime>, u64);

struct Read {
    kind: Kind,
    stamps: Vec<Stamp>,
    /// The classes as they were.
    of: (Weak<Index>, Weak<Classes>),
    looked: Instant,
    found: Arc<OwnTables>,
}

#[derive(Default)]
pub struct ScriptCache(Mutex<Option<Read>>);

/// The database a script is for, if its path says so: `sql/mysql/init.sql`.
fn kind_in(path: &Path) -> Option<Kind> {
    const NAMES: [(&str, Kind); 19] = [
        ("mysql", Kind::Mysql),
        ("mariadb", Kind::Mariadb),
        ("postgres", Kind::Postgres),
        ("postgresql", Kind::Postgres),
        ("pgsql", Kind::Postgres),
        ("pg", Kind::Postgres),
        ("oracle", Kind::Oracle),
        ("sqlserver", Kind::SqlServer),
        ("mssql", Kind::SqlServer),
        ("sqlite", Kind::Sqlite),
        ("h2", Kind::H2),
        ("dm", Kind::Dameng),
        ("dm8", Kind::Dameng),
        ("dameng", Kind::Dameng),
        ("kingbase", Kind::Kingbase),
        ("opengauss", Kind::OpenGauss),
        ("db2", Kind::Db2),
        ("clickhouse", Kind::ClickHouse),
        ("oceanbase", Kind::OceanBase),
    ];
    let path = path.to_string_lossy().to_lowercase();
    let mut words = path.split(|c: char| !c.is_alphanumeric());
    words.find_map(|w| NAMES.iter().find(|(name, _)| *name == w).map(|(_, kind)| *kind))
}

/// Whether a script for one is a script for the other as well.
fn is_close(a: Kind, b: Kind) -> bool {
    a == b
        || a.is_mysql() && b.is_mysql()
        || a.is_postgres() && b.is_postgres()
        || a.is_oracle() && b.is_oracle()
}

/// The scripts of a project, the ones that matter most first.
fn find(root: &Path, snapshot: &Snapshot, kind: Kind) -> Vec<Arc<Path>> {
    let is_script = |p: &&Arc<Path>| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sql"));
    let mut files: Vec<(bool, Vec<_>, Arc<Path>, Option<Kind>)> = snapshot
        .index
        .files()
        .filter(is_script)
        .map(|path| {
            let inner = path.strip_prefix(root).unwrap_or(path);
            let is_test = inner.components().any(|c| c.as_os_str() == "test");
            let order = natural(&inner.to_string_lossy());
            (is_test, order, path.clone(), kind_in(inner))
        })
        .collect();
    // Some projects have the same scripts for several databases.
    let is_ours = |k: Kind| is_close(k, kind);
    if files.iter().any(|f| f.3.is_some_and(is_ours)) {
        files.retain(|f| f.3.is_none_or(is_ours));
    }
    files.sort_by(|a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
    files.into_iter().map(|f| f.2).collect()
}

impl Project {
    /// What the files of the project say, read again if they have changed.
    pub(super) fn own_tables(&self, kind: Kind) -> Arc<OwnTables> {
        let mut cache = self.databases.scripts.0.lock();
        if let Some(read) = &*cache
            && read.kind == kind
            && read.looked.elapsed() < PATIENCE
        {
            return read.found.clone();
        }
        let snapshot = self.snapshot();
        let files = find(&self.root, &snapshot, kind);
        let stamps: Vec<Stamp> = files
            .into_iter()
            .filter_map(|path| {
                let meta = std::fs::metadata(&path).ok()?;
                (meta.len() <= LARGEST).then(|| (path, meta.modified().ok(), meta.len()))
            })
            .collect();
        let of = (Arc::downgrade(&snapshot.index), Arc::downgrade(&snapshot.classes));
        let known = cache.take();
        let has_same_classes = known
            .as_ref()
            .is_some_and(|r| Weak::ptr_eq(&r.of.0, &of.0) && Weak::ptr_eq(&r.of.1, &of.1));
        let has_same_scripts = known
            .as_ref()
            .is_some_and(|r| r.kind == kind && r.stamps == stamps);
        let known = known.map(|r| r.found);
        if let Some(found) = known.clone().filter(|_| has_same_classes && has_same_scripts) {
            let looked = Instant::now();
            *cache = Some(Read {
                kind,
                stamps,
                of,
                looked,
                found: found.clone(),
            });
            return found;
        }
        let scripts = match known.as_ref().filter(|_| has_same_scripts) {
            Some(known) => known.scripts.clone(),
            None => {
                let texts: Vec<String> = stamps
                    .par_iter()
                    .map(|(path, ..)| {
                        let text = std::fs::read(path).ok().and_then(decode);
                        text.map(|(text, _)| text).unwrap_or_default()
                    })
                    .collect();
                let all: Vec<(&str, Kind)> = texts.iter().map(|t| (t.as_str(), kind)).collect();
                Arc::new(Scripts::read(&all))
            }
        };
        let mapped = match known.filter(|_| has_same_classes) {
            Some(known) => known.mapped.clone(),
            None => Arc::new(mapped::tables(&snapshot)),
        };
        let mut structure = scripts.structure();
        let home = structure.home.clone();
        let tables = Arc::make_mut(structure.tables.entry(home).or_default());
        let mut has_classes = false;
        for Mapped { table, .. } in mapped.iter() {
            // A script can be older than the code.
            let known = tables
                .iter_mut()
                .find(|t| t.name.eq_ignore_ascii_case(&table.name));
            has_classes |= match known {
                Some(known) => known.add(table),
                None => {
                    tables.push(table.clone());
                    true
                }
            };
        }
        tables.sort_by_key(|t| t.name.to_lowercase());
        let found = Arc::new(OwnTables {
            files: stamps.iter().map(|s| s.0.clone()).collect(),
            scripts,
            mapped,
            has_classes,
            structure,
        });
        *cache = Some(Read {
            kind,
            stamps,
            of,
            looked: Instant::now(),
            found: found.clone(),
        });
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_tell_which_database_a_script_is_for() {
        let kind = |path: &str| kind_in(Path::new(path));
        assert_eq!(kind("sql/mysql/init.sql"), Some(Kind::Mysql));
        assert_eq!(kind("db/schema-h2.sql"), Some(Kind::H2));
        assert_eq!(kind("db/ry_Oracle.sql"), Some(Kind::Oracle));
        assert_eq!(kind("sql/admin.sql"), None);
    }
}
