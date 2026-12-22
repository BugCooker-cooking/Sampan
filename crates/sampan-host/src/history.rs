//! Bounded, local versions of source files before IDE writes and deletes.
//! No new project scan or source snapshots are needed just to open a project.
use crate::{ErrorCode, HostError, Project, Result, files, workspace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use ts_rs::TS;

const MAX_ONE: u64 = 1024 * 1024;
const MAX_TOTAL: u64 = 32 * 1024 * 1024;
const MAX_COUNT: usize = 400;
const WEEK: u64 = 7 * 24 * 60 * 60 * 1000;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Debug, Deserialize, Serialize, TS)]
#[ts(export)]
pub struct Revision {
    pub id: String,
    pub path: String,
    pub time: f64,
    pub bytes: u32,
    pub deleted: bool,
}

#[derive(Debug, Deserialize, Serialize)]
struct Saved {
    path: String,
    text: String,
    encoding: String,
    ends: files::LineEnds,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct HistoryPreview {
    pub text: String,
    pub current: String,
    pub version: Option<String>,
}

/// Do not retain ignored files, hidden files or credential/configuration stores.
fn source(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    if relative.iter().any(|c| c.to_string_lossy().starts_with('.')) {
        return false;
    }
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if [
        "credential",
        "secret",
        "password",
        "private_key",
        "application.",
        "application-",
        "bootstrap.",
        "settings.xml",
    ]
    .iter()
    .any(|part| name.contains(part))
    {
        return false;
    }
    matches!(
        name.rsplit_once('.').map(|(_, ext)| ext),
        Some(
            "java"
                | "kt"
                | "kts"
                | "gradle"
                | "xml"
                | "sql"
                | "properties"
                | "md"
                | "txt"
                | "html"
                | "css"
                | "ts"
                | "js"
                | "groovy"
                | "jsp"
                | "ftl"
                | "vue"
                | "tsx"
                | "jsx"
                | "scala"
                | "rs"
                | "javafx"
                | "fxml"
                | "graphql"
                | "proto"
        )
    )
}

fn version_path(index: &Path, id: &str) -> Option<PathBuf> {
    if id.is_empty() || id.len() > 20 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(index.with_extension("versions").join(format!("{id}.json")))
}

fn entries(index: &Path) -> Vec<Revision> {
    workspace::load(index, 4 * 1024 * 1024).unwrap_or_default()
}

fn prune(index: &Path, items: &mut Vec<Revision>) -> std::io::Result<()> {
    let mut bytes = 0;
    let mut count = 0;
    let mut per_file = std::collections::HashMap::new();
    let limit = now().saturating_sub(WEEK) as f64;
    let mut removed = Vec::new();
    items.retain(|r| {
        let n = per_file.entry(r.path.clone()).or_insert(0);
        if r.time >= limit && *n < 30 && count < MAX_COUNT && bytes + r.bytes as u64 <= MAX_TOTAL {
            bytes += r.bytes as u64;
            count += 1;
            *n += 1;
            true
        } else {
            if let Some(path) = version_path(index, &r.id) {
                removed.push(path);
            }
            false
        }
    });
    workspace::save(index, items)?;
    for p in removed {
        workspace::remove(&p)?;
    }
    Ok(())
}

impl Project {
    // Capture before the action, but publish only after it succeeds. In
    // particular, a stale editor must not put someone else's changes into
    // history simply by failing to save.
    pub(crate) fn with_history<T>(
        &self,
        path: &Path,
        deleted: bool,
        write: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if !self.shared.settings.lock().editor.local_history || !path.starts_with(&self.root) {
            return write();
        }
        // Check current ignore rules once for the whole selection. Rewalking
        // a large package per file can otherwise turn a delete into a long pause.
        let wanted = if deleted && path.is_dir() {
            self.snapshot()
                .index
                .files()
                .filter(|f| f.starts_with(path) && source(&self.root, f))
                .take(MAX_COUNT)
                .map(|f| f.to_path_buf())
                .collect()
        } else if source(&self.root, path) {
            std::collections::BTreeSet::from([path.to_owned()])
        } else {
            return write();
        };
        if wanted.is_empty() {
            return write();
        }
        let candidates = crate::index::find_files_below(&self.root, wanted);
        let mut pending = Vec::new();
        let mut size = 0;
        for file in candidates.into_iter().take(MAX_COUNT) {
            if !source(&self.root, &file)
                || !file
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= MAX_ONE)
            {
                continue;
            }
            let Some(name) = file.to_str() else {
                continue;
            };
            let Ok(path) = files::resolve(&self.root, name) else {
                continue;
            };
            let Ok(before) = files::read(&path) else {
                continue;
            };
            let bytes = before.text.len() as u64;
            if bytes > MAX_ONE || size + bytes > MAX_TOTAL {
                continue;
            }
            size += bytes;
            pending.push(Saved {
                path: name.to_owned(),
                text: before.text,
                encoding: before.encoding,
                ends: before.line_ends,
            });
        }
        let result = write()?;
        if !pending.is_empty() {
            self.store_revisions(pending, deleted);
        }
        Ok(result)
    }

    fn store_revisions(&self, pending: Vec<Saved>, deleted: bool) {
        let index = self.private_file("history");
        let _guard = self.history_guard.lock();
        let mut list = entries(&index);
        let mut created = Vec::new();
        for saved in pending {
            let bytes = saved.text.len() as u32;
            let when = now();
            let id = when
                .max(
                    list.first()
                        .and_then(|r| r.id.parse::<u64>().ok())
                        .unwrap_or_default()
                        .saturating_add(1),
                )
                .to_string();
            let Some(dest) = version_path(&index, &id) else {
                continue;
            };
            if workspace::save(&dest, &saved).is_ok() {
                created.push(dest);
                list.insert(
                    0,
                    Revision {
                        id,
                        path: saved.path,
                        time: when as f64,
                        bytes,
                        deleted,
                    },
                );
            }
        }
        if !created.is_empty()
            && let Err(e) = prune(&index, &mut list)
        {
            eprintln!("Could not trim local history: {e}");
            // Do not leave source snapshots behind without an index entry.
            let kept = entries(&index);
            for path in created {
                if !kept
                    .iter()
                    .any(|r| version_path(&index, &r.id).as_ref() == Some(&path))
                {
                    let _ = workspace::remove(&path);
                }
            }
        }
    }

    pub(crate) fn history(&self) -> Result<Vec<Revision>> {
        let _guard = self.history_guard.lock();
        let index = self.private_file("history");
        let mut list = entries(&index);
        if !list.is_empty() && list.iter().any(|r| r.time < now().saturating_sub(WEEK) as f64) {
            prune(&index, &mut list)?;
        }
        Ok(list)
    }

    fn revision(&self, id: &str) -> Result<(PathBuf, Saved)> {
        let _guard = self.history_guard.lock();
        let index = self.private_file("history");
        let missing = || HostError::not_found("the local version");
        let record = entries(&index)
            .into_iter()
            .find(|r| r.id == id && r.time >= now().saturating_sub(WEEK) as f64)
            .ok_or_else(missing)?;
        let value: Saved = workspace::load(&version_path(&index, id).ok_or_else(missing)?, MAX_ONE * 7)
            .ok_or_else(missing)?;
        let path = files::resolve(&self.root, &value.path)?;
        if record.path != value.path || !source(&self.root, &path) || value.text.len() as u64 > MAX_ONE {
            return Err(missing());
        }
        Ok((path, value))
    }

    pub(crate) fn history_preview(&self, id: &str) -> Result<HistoryPreview> {
        let (path, value) = self.revision(id)?;
        let current = if path.try_exists()? {
            Some(files::read(&path)?)
        } else {
            None
        };
        Ok(HistoryPreview {
            text: value.text,
            version: current.as_ref().map(|f| f.version.clone()),
            current: current.map(|f| f.text).unwrap_or_default(),
        })
    }

    pub(crate) fn restore_history(&self, id: &str, version: Option<&str>) -> Result<String> {
        let (path, saved) = self.revision(id)?;
        files::check_unlinked(&self.root, &path)?;
        if path.try_exists()? != version.is_some() {
            return Err(HostError::new(
                ErrorCode::Conflict,
                "the file changed after preview",
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        self.while_writing(&path, &saved.text, (&saved.encoding, saved.ends), None, || {
            files::check_unlinked(&self.root, &path)?;
            if version.is_some() {
                files::write(&path, &saved.text, &saved.encoding, saved.ends, version)
            } else {
                files::restore(&path, &saved.text, &saved.encoding, saved.ends)
            }
        })?;
        self.saved(&path);
        Ok(saved.path)
    }

    pub(crate) fn clear_history(&self) -> Result<()> {
        let _guard = self.history_guard.lock();
        let index = self.private_file("history");
        for r in entries(&index) {
            if let Some(file) = version_path(&index, &r.id) {
                workspace::remove(&file)?;
            }
        }
        workspace::remove(&index)?;
        Ok(())
    }
}
