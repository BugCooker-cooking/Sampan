//! What the host reports without being asked.

use crate::breakpoints::DebugSettings;
use crate::compile::Problem;
use crate::debug::DebugState;
use crate::git::{GitQuestion, GitState};
use crate::project::ProjectStatus;
use crate::run::RunInfo;
use crate::testing::results::{TestNode, TestSummary};
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum Event {
    /// View a file or panel in its owning project, never in another workbench.
    CompanionOpen {
        project: u32,
        view: crate::activity::companion::CompanionView,
    },
    /// Sent after each step of loading a project, and after changes to its POMs.
    ProjectStatus {
        status: Box<ProjectStatus>,
    },
    /// Files or folders that were created, changed or removed on disk.
    FilesChanged {
        project: u32,
        paths: Vec<String>,
    },
    /// Replaces all problems the compiler reported before.
    Problems {
        project: u32,
        problems: Vec<Problem>,
    },
    Building {
        project: u32,
        active: bool,
    },
    RunChanged {
        run: RunInfo,
    },
    RunOutput {
        run: u32,
        /// Counts up from 0 for each run.
        piece: u32,
        /// The test that has printed it, or 0.
        node: u32,
        text: String,
    },
    /// The tests of a run that are new or have changed.
    Tests {
        run: u32,
        nodes: Vec<TestNode>,
        summary: TestSummary,
    },
    /// Replaces everything that was known about breakpoints.
    Breakpoints {
        project: u32,
        debug: Box<DebugSettings>,
    },
    /// A program that is being debugged has stopped, goes on or has ended.
    Debug {
        state: Box<DebugState>,
    },
    TerminalOutput {
        terminal: u32,
        text: String,
    },
    TerminalClosed {
        terminal: u32,
        code: Option<u32>,
    },
    /// A tracking session has changed. The texts themselves are fetched on demand.
    Activity {
        project: u32,
        session: u32,
        state: Option<Box<crate::activity::Activity>>,
    },
    /// Replaces everything that was known about the repositories.
    Git {
        project: u32,
        state: Box<GitState>,
    },
    /// A line that git has written, or a command before it is run.
    GitOutput {
        project: u32,
        task: u32,
        text: String,
    },
    GitQuestion {
        question: GitQuestion,
    },
    /// The tables of a schema are different now.
    DatabaseChanged {
        project: u32,
        source: String,
        schema: String,
    },
    /// The columns of its tables are known now, for everything that offers them.
    TablesRead {
        project: u32,
        source: String,
    },
    /// So many rows are in the file.
    Exported {
        project: u32,
        task: u32,
        #[ts(type = "number")]
        rows: u64,
    },
    Download {
        #[ts(type = "number")]
        received: u64,
        #[ts(type = "number | null")]
        total: Option<u64>,
    },
}

/// Receives events. It is called from many threads and must not block.
pub trait EventSink: Send + Sync + 'static {
    fn send(&self, event: Event);
}

impl<F: Fn(Event) + Send + Sync + 'static> EventSink for F {
    fn send(&self, event: Event) {
        self(event)
    }
}
