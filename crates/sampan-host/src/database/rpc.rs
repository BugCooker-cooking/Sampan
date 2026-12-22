//! The methods that begin with `database.`.

use super::entities::EntityRequest;
use super::export::{self, CopyRequest, ExportRequest};
use super::sources::{DatabaseAbout, FileTarget, Source, SourceDraft};
use super::statements::{self, SqlCursor, SqlRequest};
use super::tables::{EditRequest, RowsRequest, ValueRequest};
use crate::error::Result;
use crate::project::Project;
use crate::rpc::{field, parse, reply};
use sampan_database::edit::ColumnValue;
use sampan_database::template::Template;
use sampan_database::{Address, Kind};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use ts_rs::TS;

/// An address in one piece and in parts.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddressParts {
    pub url: String,
    pub address: Address,
    /// The class of the driver.
    pub driver: String,
}

impl AddressParts {
    fn new(address: Address, url: String) -> Self {
        let driver = address.kind.driver().to_owned();
        AddressParts { url, address, driver }
    }
}

impl Project {
    /// What the dialog describes, with what is known about it from before.
    fn drafted(&self, params: &Value) -> Result<(Source, Option<String>)> {
        let draft = field::<SourceDraft>(params, "draft")?.tidy();
        let before = self.source(&draft.id).ok();
        let known = before.as_ref().and_then(|s| self.password_of(s));
        let source = draft.over(before);
        let password = draft.password.or(known);
        Ok((source, password))
    }

    fn test_database(&self, params: &Value) -> Result<DatabaseAbout> {
        let (source, password) = self.drafted(params)?;
        self.try_database(&source, password)
    }
}

pub(crate) fn call(project: &Arc<Project>, method: &str, params: &Value) -> Result<Value> {
    let text = |name: &str| field::<String>(params, name);
    let source = || text("source");
    let databases = &project.databases;
    match method {
        // Which ones there are.
        "database.list" => reply(project.database_list()),
        "database.address" => {
            let (url, parts) = (field::<Option<String>>(params, "url")?, field(params, "address")?);
            reply(match (url, parts) {
                (_, Some(address)) => {
                    let url = Address::url(&address);
                    AddressParts::new(address, url)
                }
                (url, None) => {
                    let url = url.unwrap_or_default();
                    AddressParts::new(Address::parse(&url), url)
                }
            })
        }
        "database.driver" => {
            let (source, _) = project.drafted(params)?;
            reply(project.driver_status(&project.wanted(&source)))
        }
        "database.download" => reply(project.download_driver(field::<Kind>(params, "kind")?)?),
        "database.test" => reply(project.test_database(params)?),
        "database.save" => reply(project.save_database(field(params, "draft")?)?),
        "database.remove" => reply(project.remove_database(&source()?)?),
        "database.showHidden" => reply(project.show_databases_again()?),
        "database.connect" => {
            let typed = field::<Option<String>>(params, "password")?;
            let keep = field::<Option<bool>>(params, "keep")?.unwrap_or(false);
            reply(project.connect_database(&source()?, typed.map(|t| (t, keep)))?)
        }
        "database.disconnect" => {
            databases.close(&source()?);
            reply(())
        }

        // What is in them.
        "database.schemas" => reply(project.database_schemas(&source()?)?),
        "database.showSchemas" => reply(project.show_schemas(&source()?, field(params, "schemas")?)?),
        "database.tables" => {
            let refresh = field::<Option<bool>>(params, "refresh")?.unwrap_or(false);
            reply(project.database_tables(&source()?, &text("schema")?, refresh)?)
        }
        "database.table" => reply(project.table_detail(&source()?, &text("schema")?, &text("table")?)?),
        "database.definition" => {
            reply(project.table_definition(&source()?, &text("schema")?, &text("table")?)?)
        }
        "database.template" => {
            let what = field::<Template>(params, "what")?;
            reply(project.statement_for(
                &source()?,
                &text("schema")?,
                &text("table")?,
                &text("home")?,
                what,
            )?)
        }
        "database.condition" => {
            let (values, is_not) = (
                field::<Vec<ColumnValue>>(params, "values")?,
                field(params, "not")?,
            );
            reply(project.condition_for(&source()?, &text("schema")?, &text("table")?, &values, is_not)?)
        }
        "database.rows" => reply(project.table_rows(&parse::<RowsRequest>(params)?)?),
        "database.count" => {
            let query = field::<Option<String>>(params, "query")?.unwrap_or_default();
            reply(project.count_rows(&parse::<RowsRequest>(params)?, &query)?)
        }
        "database.value" => reply(project.table_value(&parse::<ValueRequest>(params)?)?),
        "database.edit" => reply(project.edit_rows(&parse::<EditRequest>(params)?)?),

        // Statements.
        "database.statements" => reply(statements::statements(&text("text")?, field(params, "kind")?)),
        "database.format" => reply(statements::format(
            &text("text")?,
            field(params, "kind")?,
            field(params, "from")?,
            field(params, "to")?,
        )),
        "database.execute" => reply(project.execute_sql(&parse::<SqlRequest>(params)?)?),
        "database.cancel" => {
            databases.get(&source()?)?.cancel(&text("console")?);
            reply(())
        }
        "database.transaction" => {
            reply(project.change_transaction(&source()?, &text("console")?, &text("what")?)?)
        }
        "database.release" => {
            // Without a connection there is nothing to end.
            if let Ok(connection) = databases.get(&source()?) {
                connection.release(&text("console")?);
            }
            reply(())
        }
        "database.complete" => reply(project.complete_sql(&parse::<SqlCursor>(params)?)),
        "database.meaning" => reply(project.sql_meaning(&parse::<SqlCursor>(params)?)),

        // The files they are in.
        "database.consoles" => reply(project.consoles()),
        "database.openConsole" => {
            let start = field::<Option<String>>(params, "text")?;
            reply(project.open_console(&source()?, &text("schema")?, start.as_deref())?)
        }
        "database.renameConsole" => reply(project.rename_console(&text("path")?, &text("name")?)?),
        "database.deleteConsole" => reply(project.delete_console(&text("path")?)?),
        "database.target" => reply(project.file_target(&text("path")?)),
        "database.sendTo" => {
            let target = field::<Option<FileTarget>>(params, "target")?;
            reply(project.send_to(&text("path")?, target)?)
        }

        // What leaves the IDE, and what comes out as code.
        "database.export" => reply(project.export_rows(&parse::<ExportRequest>(params)?)?),
        "database.cancelExport" => {
            project.cancel_export(&source()?, &text("console")?, field(params, "task")?);
            reply(())
        }
        "database.copy" => reply(export::copy(parse::<CopyRequest>(params)?)),
        "database.entityDefaults" => reply(project.entity_defaults(&source()?, &text("table")?)?),
        "database.entity" => reply(project.entity_draft(&parse::<EntityRequest>(params)?)?),
        "database.entityFiles" => reply(project.entity_files(&parse::<EntityRequest>(params)?)?),
        "database.createEntityFiles" => reply(project.create_entity_files(
            &parse::<EntityRequest>(params)?,
            &field::<Vec<_>>(params, "expected")?,
        )?),
        other => Err(crate::HostError::invalid(format!("there is no method {other}"))),
    }
}
