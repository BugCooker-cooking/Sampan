//! Rows that leave the IDE: into a file, or as a text for the clipboard.

use super::connection::{Errand, Trouble};
use super::tables::RowsRequest;
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::project::Project;
use sampan_database::Kind;
use sampan_database::bridge::{Item, Query};
use sampan_database::export::{ExportFormat, Exporter, Sheet, Style, write};
use sampan_database::rows::{Cell, Field};
use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;
use ts_rs::TS;

const EXPORT: &str = "export";

/// What goes into a file: a table, or what a query returns.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportRequest {
    /// Chosen by whoever asks, to stop it again.
    pub task: u32,
    /// Of these only the limit does not count.
    pub rows: RowsRequest,
    /// A query instead of the table.
    pub sql: String,
    /// The file the query is in.
    pub console: String,
    pub format: ExportFormat,
    /// Begins with the names of the columns.
    pub with_names: bool,
    /// The table that `INSERT` names.
    pub target: String,
    #[ts(type = "string")]
    pub path: PathBuf,
    /// A file that is there already may go.
    pub overwrite: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Exported {
    pub path: String,
    #[ts(type = "number")]
    pub rows: u64,
    /// A spreadsheet has no room for more.
    pub is_cut: bool,
}

/// Rows that are on the screen, for the clipboard.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CopyRequest {
    pub kind: Kind,
    pub format: ExportFormat,
    pub with_names: bool,
    /// The table that `INSERT` names.
    pub target: String,
    pub fields: Vec<Field>,
    pub rows: Vec<Vec<Cell>>,
}

pub fn copy(request: CopyRequest) -> String {
    let style = Style {
        format: request.format,
        kind: request.kind,
        table: request.target,
        with_names: request.with_names,
    };
    let text = write(style, request.fields, &request.rows);
    match request.format {
        // The last cell would get a line end of its own.
        ExportFormat::Tsv | ExportFormat::Csv => text.trim_end_matches(['\r', '\n']).to_owned(),
        _ => text,
    }
}

/// A file that takes rows in one of the formats.
enum Target<'f> {
    Text(Exporter<BufWriter<&'f mut NamedTempFile>>),
    Sheet(Box<Sheet<BufWriter<&'f mut NamedTempFile>>>),
}

impl<'f> Target<'f> {
    fn new(style: Style, fields: Vec<Field>, file: &'f mut NamedTempFile) -> std::io::Result<Self> {
        let is_csv = style.format == ExportFormat::Csv;
        let mut out = BufWriter::with_capacity(1 << 16, file);
        if style.format == ExportFormat::Xlsx {
            return Ok(Target::Sheet(Box::new(Sheet::new(&fields, out)?)));
        }
        if is_csv {
            // Without this mark, Excel takes the text for another encoding.
            out.write_all(b"\xef\xbb\xbf")?;
        }
        Ok(Target::Text(Exporter::new(style, fields, out)?))
    }

    /// Says whether there is room for another row.
    fn row(&mut self, cells: &[Cell]) -> std::io::Result<bool> {
        match self {
            Target::Text(text) => text.row(cells).map(|()| true),
            Target::Sheet(sheet) => sheet.row(cells),
        }
    }

    fn finish(self) -> std::io::Result<()> {
        match self {
            Target::Text(text) => text.finish()?.flush(),
            Target::Sheet(sheet) => sheet.finish()?.flush(),
        }
    }
}

/// Forgets a task, however it ends.
struct Task<'p>(&'p Project, u32);

impl Drop for Task<'_> {
    fn drop(&mut self) {
        self.0.databases.exports.lock().remove(&self.1);
    }
}

impl Project {
    /// Writes all rows to a file. It only gets its name when it is complete.
    pub fn export_rows(&self, request: &ExportRequest) -> Result<Exported> {
        let connection = self.databases.get(&request.rows.source)?;
        let kind = connection.kind;
        let path = &request.path;
        let folder = path
            .parent()
            .filter(|_| path.is_absolute() && path.file_name().is_some());
        let folder = folder.ok_or_else(|| HostError::invalid("the path of the file is not complete"))?;
        if !folder.is_dir() {
            return Err(HostError::not_found(folder.display()));
        }
        if path.is_dir() || path.exists() && !request.overwrite {
            return Err(HostError::new(ErrorCode::Exists, file_name(path)));
        }
        let is_query = !request.sql.trim().is_empty();
        let sql = if is_query {
            request.sql.trim().trim_end_matches(';').to_owned()
        } else {
            let keys = connection.keys(self, &request.rows.schema, &request.rows.table);
            let primary = keys.map(|k| k.primary.clone()).unwrap_or_default();
            request.rows.query(kind, &primary)?.0
        };
        // What was not committed is only there in the same session.
        let is_own = is_query && connection.is_special(&request.console);
        let session = if is_own { &request.console } else { EXPORT };
        let is_cancelled = Arc::new(AtomicBool::new(false));
        self.databases
            .exports
            .lock()
            .insert(request.task, is_cancelled.clone());
        let _until_the_end = Task(self, request.task);

        let (fetch, in_transaction) = kind.streaming();
        let query = Query {
            sql,
            fetch,
            in_transaction,
            is_query: true,
            ..Query::default()
        };
        let errand = Errand {
            session,
            schema: if is_query { &request.rows.schema } else { "" },
            is_repeatable: true,
        };
        let written = connection.run(self, &errand, |bridge, session| {
            let stream = |sink: &mut dyn FnMut(Item) -> bool| bridge.stream(session, &query, sink);
            match self.write_rows(request, kind, &is_cancelled, stream) {
                Err(Trouble::Database(failure)) => Err(failure),
                Err(Trouble::Host(e)) => Ok(Err(e)),
                Ok(written) => Ok(Ok(written)),
            }
        });
        let (mut file, rows, is_cut) = written??;
        if is_cancelled.load(Ordering::Relaxed) {
            return Err(HostError::new(ErrorCode::Cancelled, "cancelled"));
        }
        file.flush()?;
        // Temporary files are for their owner only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o644));
        }
        let done = if request.overwrite {
            file.persist(path)
        } else {
            file.persist_noclobber(path)
        };
        done.map_err(|e| e.error)?;
        Ok(Exported {
            path: path.to_string_lossy().into_owned(),
            rows,
            is_cut,
        })
    }

    /// Writes the rows as they come, and says how many there were and whether
    /// something is missing.
    fn write_rows(
        &self,
        request: &ExportRequest,
        kind: Kind,
        is_cancelled: &AtomicBool,
        stream: impl FnOnce(&mut dyn FnMut(Item) -> bool) -> sampan_database::bridge::Result<()>,
    ) -> std::result::Result<(NamedTempFile, u64, bool), Trouble> {
        let folder = request.path.parent().unwrap_or(Path::new("."));
        let io = |e: std::io::Error| Trouble::Host(e.into());
        let mut file = NamedTempFile::new_in(folder).map_err(io)?;
        let mut target: Option<Target> = None;
        let mut trouble: Option<std::io::Error> = None;
        let (mut rows, mut is_cut, mut is_over) = (0u64, false, false);
        let mut told = Instant::now();
        let mut unused = Some(&mut file);
        let done = stream(&mut |item| {
            if is_cancelled.load(Ordering::Relaxed) {
                return false;
            }
            let written = match item {
                // Only the first result has a place in the file.
                Item::Fields(_) if target.is_some() => {
                    is_over = true;
                    Ok(true)
                }
                Item::Fields(fields) => {
                    let style = Style {
                        format: request.format,
                        kind,
                        table: request.target.clone(),
                        with_names: request.with_names,
                    };
                    let file = unused.take().expect("there is one target");
                    Target::new(style, fields, file).map(|t| {
                        target = Some(t);
                        true
                    })
                }
                Item::Row(_) if is_cut || is_over => Ok(true),
                Item::Row(cells) => {
                    rows += 1;
                    target
                        .as_mut()
                        .map_or(Ok(true), |t| t.row(&cells))
                        .inspect(|has_room| is_cut = !has_room)
                }
                _ => Ok(true),
            };
            if told.elapsed() > Duration::from_millis(200) {
                told = Instant::now();
                self.shared.sink.send(Event::Exported {
                    project: self.id,
                    task: request.task,
                    rows,
                });
            }
            written.unwrap_or_else(|e| {
                trouble = Some(e);
                false
            })
        });
        if let Some(trouble) = trouble {
            return Err(io(trouble));
        }
        if is_cancelled.load(Ordering::Relaxed) {
            return Err(HostError::new(ErrorCode::Cancelled, "cancelled").into());
        }
        // It was stopped here, and not by a mistake.
        if let Err(failure) = done
            && !is_cut
        {
            return Err(failure.into());
        }
        let target = target.ok_or_else(|| HostError::invalid("the statement returns no rows"))?;
        target.finish().map_err(io)?;
        Ok((file, rows, is_cut))
    }

    /// Ends an export. Nothing is left of its file.
    pub fn cancel_export(&self, source: &str, console: &str, task: u32) {
        let Some(is_cancelled) = self.databases.exports.lock().get(&task).cloned() else {
            return;
        };
        is_cancelled.store(true, Ordering::Relaxed);
        if let Ok(connection) = self.databases.get(source) {
            let is_own = connection.is_special(console);
            connection.cancel(if is_own { console } else { EXPORT });
        }
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}
