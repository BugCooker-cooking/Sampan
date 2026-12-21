//! What a database looked like the last time somebody was connected to it. For
//! writing a statement that is enough, so nobody has to connect for it.
//!
//! It is kept in the cache folder of the IDE, with the names and comments of the
//! tables, and without the address, the user or anything that is in the tables.

use super::connection::Connection;
use super::sources::Source;
use crate::event::Event;
use crate::project::Project;
use parking_lot::Mutex;
use sampan_database::Structure;
use sampan_database::structure::{Link, Table};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Page {
    /// Stands for the address and the user. With others, it is another database.
    place: u64,
    home: String,
    schemas: Vec<String>,
    tables: BTreeMap<String, Vec<Table>>,
    links: Vec<Link>,
}

/// A place, and what is remembered of the database there.
type Known = (u64, Option<Arc<Structure>>);

/// What has been read of these files already, by the id of the database.
#[derive(Default)]
pub struct Memory(Mutex<HashMap<String, Known>>);

fn number(what: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

fn place_of(source: &Source) -> u64 {
    number(&(&source.view.url, &source.view.user))
}

impl Project {
    fn memory_file(&self, id: &str) -> PathBuf {
        let folder = crate::compile::folder_name(&self.root);
        let tables = self.shared.dirs.cache.join("tables").join(folder);
        tables.join(format!("{:016x}.json", number(&id)))
    }

    /// Remembers what is known of a database by now.
    pub(super) fn remember(&self, connection: &Connection) {
        let Ok(source) = self.source(&connection.id) else {
            return;
        };
        let structure = connection.whole_structure();
        if structure.tables.values().all(|tables| tables.is_empty()) {
            return;
        }
        let page = Page {
            place: place_of(&source),
            home: structure.home.clone(),
            schemas: structure.schemas.clone(),
            tables: structure
                .tables
                .iter()
                .map(|(schema, tables)| (schema.clone(), tables.to_vec()))
                .collect(),
            links: structure.links.to_vec(),
        };
        let known = (page.place, Some(Arc::new(structure)));
        self.databases
            .memory
            .0
            .lock()
            .insert(connection.id.clone(), known);
        // Without it, one has to connect the next time. That is all.
        let file = self.memory_file(&connection.id);
        let _ = write(&file, &page);
        self.shared.sink.send(Event::TablesRead {
            project: self.id,
            source: connection.id.clone(),
        });
    }

    /// What a database looked like the last time, if it is still the same one.
    pub(super) fn remembered(&self, source: &Source) -> Option<Arc<Structure>> {
        let place = place_of(source);
        let id = &source.view.id;
        if let Some((known, structure)) = self.databases.memory.0.lock().get(id)
            && *known == place
        {
            return structure.clone();
        }
        let found = read(&self.memory_file(id), place);
        let known = (place, found.clone());
        self.databases.memory.0.lock().insert(id.clone(), known);
        found
    }

    /// Forgets a database that is no longer there.
    pub(super) fn forget_tables(&self, id: &str) {
        self.databases.memory.0.lock().remove(id);
        let _ = std::fs::remove_file(self.memory_file(id));
    }
}

fn write(file: &std::path::Path, page: &Page) -> std::io::Result<()> {
    let folder = file.parent().unwrap_or(file);
    std::fs::create_dir_all(folder)?;
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    let mut out = std::io::BufWriter::new(temporary.as_file_mut());
    serde_json::to_writer(&mut out, page)?;
    out.flush()?;
    drop(out);
    temporary.persist(file)?;
    Ok(())
}

fn read(file: &std::path::Path, place: u64) -> Option<Arc<Structure>> {
    let bytes = std::fs::read(file).ok()?;
    let page: Page = serde_json::from_slice(&bytes).ok()?;
    if page.place != place {
        return None;
    }
    let tables = page.tables.into_iter();
    Some(Arc::new(Structure {
        home: page.home,
        schemas: page.schemas,
        tables: tables
            .map(|(schema, tables)| (schema, Arc::new(tables)))
            .collect(),
        links: Arc::new(page.links),
    }))
}
