// The host API with types. The same calls go to the desktop shell or, in a
// browser, to the local server.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import type { CompanionProject } from "../bindings/CompanionProject";
import type { Activity } from "../bindings/Activity";
import type { ChatPhase } from "../bindings/ChatPhase";
import type { ReviewHunk } from "../bindings/ReviewHunk";
import type { ActivityDiff } from "../bindings/ActivityDiff";
import type { ActivityKind } from "../bindings/ActivityKind";
import type { AgentPrograms } from "../bindings/AgentPrograms";
import type { AgentSettings } from "../bindings/AgentSettings";
import type { UpdateSettings } from "../bindings/UpdateSettings";
import type { WaitingSettings } from "../bindings/WaitingSettings";
import type { SpringQuery } from "../bindings/SpringQuery";
import type { SpringReport } from "../bindings/SpringReport";
import type { SpringRequest } from "../bindings/SpringRequest";
import type { SpringResponse } from "../bindings/SpringResponse";
import type { SharedLocation } from "../bindings/SharedLocation";
import type { AddressParts } from "../bindings/AddressParts";
import type { Again } from "../bindings/Again";
import type { AppInfo } from "../bindings/AppInfo";
import type { Breakpoint } from "../bindings/Breakpoint";
import type { BuildReport } from "../bindings/BuildReport";
import type { Bundle } from "../bindings/Bundle";
import type { Call } from "../bindings/Call";
import type { Impact } from "../bindings/Impact";
import type { Cell } from "../bindings/Cell";
import type { Children } from "../bindings/Children";
import type { ClassGraph } from "../bindings/ClassGraph";
import type { ClassMembers } from "../bindings/ClassMembers";
import type { CodeAction } from "../bindings/CodeAction";
import type { CodeChange } from "../bindings/CodeChange";
import type { CodeValue } from "../bindings/CodeValue";
import type { ColumnValue } from "../bindings/ColumnValue";
import type { Completions } from "../bindings/Completions";
import type { Configurations } from "../bindings/Configurations";
import type { ConfigCompletions } from "../bindings/ConfigCompletions";
import type { ConfigProblem } from "../bindings/ConfigProblem";
import type { Console } from "../bindings/Console";
import type { CopyRequest } from "../bindings/CopyRequest";
import type { Counterpart } from "../bindings/Counterpart";
import type { Cursor } from "../bindings/Cursor";
import type { DatabaseAbout } from "../bindings/DatabaseAbout";
import type { DatabaseAddress } from "../bindings/DatabaseAddress";
import type { DatabaseKind } from "../bindings/DatabaseKind";
import type { DatabaseList } from "../bindings/DatabaseList";
import type { DatabaseTable } from "../bindings/DatabaseTable";
import type { DebugSettings } from "../bindings/DebugSettings";
import type { DebugState } from "../bindings/DebugState";
import type { DirEntry } from "../bindings/DirEntry";
import type { Done } from "../bindings/Done";
import type { DriverStatus } from "../bindings/DriverStatus";
import type { EditorSettings } from "../bindings/EditorSettings";
import type { EditRequest } from "../bindings/EditRequest";
import type { EntityDefaults } from "../bindings/EntityDefaults";
import type { EntityDraft } from "../bindings/EntityDraft";
import type { EntityRequest } from "../bindings/EntityRequest";
import type { ErrorCode } from "../bindings/ErrorCode";
import type { Event } from "../bindings/Event";
import type { Excerpt } from "../bindings/Excerpt";
import type { Exported } from "../bindings/Exported";
import type { ExportRequest } from "../bindings/ExportRequest";
import type { Expression } from "../bindings/Expression";
import type { Extracted } from "../bindings/Extracted";
import type { Extraction } from "../bindings/Extraction";
import type { ExtraKind } from "../bindings/ExtraKind";
import type { Family } from "../bindings/Family";
import type { FileTarget } from "../bindings/FileTarget";
import type { FrameAt } from "../bindings/FrameAt";
import type { Frames } from "../bindings/Frames";
import type { Generated } from "../bindings/Generated";
import type { GitAction } from "../bindings/GitAction";
import type { GitBlame } from "../bindings/GitBlame";
import type { GitChange } from "../bindings/GitChange";
import type { GitCommit } from "../bindings/GitCommit";
import type { GitDetails } from "../bindings/GitDetails";
import type { GitDone } from "../bindings/GitDone";
import type { GitDraft } from "../bindings/GitDraft";
import type { GitLogQuery } from "../bindings/GitLogQuery";
import type { GitOutgoing } from "../bindings/GitOutgoing";
import type { GitRefs } from "../bindings/GitRefs";
import type { GitStash } from "../bindings/GitStash";
import type { GitState } from "../bindings/GitState";
import type { GitTarget } from "../bindings/GitTarget";
import type { GitText } from "../bindings/GitText";
import type { GitWhy } from "../bindings/GitWhy";
import type { Hit } from "../bindings/Hit";
import type { Hover } from "../bindings/Hover";
import type { InlineValue } from "../bindings/InlineValue";
import type { Jdk } from "../bindings/Jdk";
import type { LibraryText } from "../bindings/LibraryText";
import type { LineEnds } from "../bindings/LineEnds";
import type { Location } from "../bindings/Location";
import type { GradleRequest } from "../bindings/GradleRequest";
import type { GradleSettings } from "../bindings/GradleSettings";
import type { GradleTools } from "../bindings/GradleTools";
import type { Hint } from "../bindings/Hint";
import type { MapperCompletions } from "../bindings/MapperCompletions";
import type { MapperInput } from "../bindings/MapperInput";
import type { MapperPreview } from "../bindings/MapperPreview";
import type { MapperStatement } from "../bindings/MapperStatement";
import type { MapperTables } from "../bindings/MapperTables";
import type { MavenDefaults } from "../bindings/MavenDefaults";
import type { MavenRequest } from "../bindings/MavenRequest";
import type { MavenSettings } from "../bindings/MavenSettings";
import type { MavenTool } from "../bindings/MavenTool";
import type { ModuleView } from "../bindings/ModuleView";
import type { NewEntry } from "../bindings/NewEntry";
import type { NewTest } from "../bindings/NewTest";
import type { Occurrence } from "../bindings/Occurrence";
import type { OutlineItem } from "../bindings/OutlineItem";
import type { PackageCatalog } from "../bindings/PackageCatalog";
import type { PackageChange } from "../bindings/PackageChange";
import type { PackageFile } from "../bindings/PackageFile";
import type { Plugin } from "../bindings/Plugin";
import type { Profile } from "../bindings/Profile";
import type { ProjectSettings } from "../bindings/ProjectSettings";
import type { ProjectTools } from "../bindings/ProjectTools";
import type { ProjectStatus } from "../bindings/ProjectStatus";
import type { RefactorPreview } from "../bindings/RefactorPreview";
import type { RefactorTarget } from "../bindings/RefactorTarget";
import type { RevisionRequest } from "../bindings/RevisionRequest";
import type { RenamePlan } from "../bindings/RenamePlan";
import type { RenameStart } from "../bindings/RenameStart";
import type { RowsRequest } from "../bindings/RowsRequest";
import type { RunInfo } from "../bindings/RunInfo";
import type { RunMarkers } from "../bindings/RunMarkers";
import type { RunConfiguration } from "../bindings/RunConfiguration";
import type { RunTarget } from "../bindings/RunTarget";
import type { RunText } from "../bindings/RunText";
import type { SaveFile } from "../bindings/SaveFile";
import type { SchemaInfo } from "../bindings/SchemaInfo";
import type { SearchScope } from "../bindings/SearchScope";
import type { Selection } from "../bindings/Selection";
import type { Settings } from "../bindings/Settings";
import type { Signatures } from "../bindings/Signatures";
import type { SourceDraft } from "../bindings/SourceDraft";
import type { Spot } from "../bindings/Spot";
import type { SqlCompletions } from "../bindings/SqlCompletions";
import type { SqlMeaning } from "../bindings/SqlMeaning";
import type { SqlRequest } from "../bindings/SqlRequest";
import type { SqlRun } from "../bindings/SqlRun";
import type { SqlStatement } from "../bindings/SqlStatement";
import type { TextEdit } from "../bindings/TextEdit";
import type { Step } from "../bindings/Step";
import type { Surrounding } from "../bindings/Surrounding";
import type { Swap } from "../bindings/Swap";
import type { SyntaxIssue } from "../bindings/SyntaxIssue";
import type { TableDetail } from "../bindings/TableDetail";
import type { TableRows } from "../bindings/TableRows";
import type { Template } from "../bindings/Template";
import type { TestComparison } from "../bindings/TestComparison";
import type { TestMark } from "../bindings/TestMark";
import type { TestRequest } from "../bindings/TestRequest";
import type { TestTree } from "../bindings/TestTree";
import type { HistoryPreview } from "../bindings/HistoryPreview";
import type { Revision } from "../bindings/Revision";
import type { TextFile } from "../bindings/TextFile";
import type { TextMatches } from "../bindings/TextMatches";
import type { TextQuery } from "../bindings/TextQuery";
import type { ThreadInfo } from "../bindings/ThreadInfo";
import type { Trouble } from "../bindings/Trouble";
import type { Usages } from "../bindings/Usages";
import type { ValueRequest } from "../bindings/ValueRequest";
import type { Variable } from "../bindings/Variable";

type None = Record<string, never>;
type P = { project: number };
type Run = { run: number };
type Terminal = { terminal: number };
type Session = P & { session: number };
export type CompanionTab = Session & { target: number };
export type CompanionDestination = { kind: "ide" | "run" | "terminal" } | { kind: "file"; path: string } | { kind: "diff"; path: string; revision: number };
/** A repository of the project, named by its folder. */
type Repo = { project: number; repo: string };
/** Work that can be cancelled. The user interface counts it. */
type Task = { task: number };
/** A database of the project, named by its id. */
type Source = P & { source: string };
type InSchema = Source & { schema: string };
type InTable = InSchema & { table: string };
/** A file with statements, which has a connection and a transaction of its own. */
type InConsole = Source & { console: string };
/** Code in an editor. `source` is empty if it belongs to no database. With a `table`, it is only what follows `WHERE`. */
type SqlCursor = InSchema & { kind: DatabaseKind; text: string; offset: number; table?: string };
/** A line of a file or of library code, counted from 0. */
type Line = { path: string; libraryType: string | null; line: number };

type Renaming = { id: number; name: string; extras: ExtraKind[] };

/** Parameters and result of every method. `METHODS` in the host is the same list. */
export interface Methods {
  "app.info": [None, AppInfo];
  /** Native only: no caller-provided window labels, URLs or command lines. */
  "window.new": [None, null];
  "window.projects": [None, string[]];
  "companion.join": [Session & { roots: string[] }, null];
  "companion.projects": [Session & { known: Record<number, number> }, CompanionProject[]];
  "companion.list": [CompanionTab & { path: string }, DirEntry[]];
  "companion.reviewed": [CompanionTab & { path: string; revision: number; reviewed: boolean }, null];
  "companion.show": [CompanionTab & { destination: CompanionDestination }, null];
  /** `system`: the language of the system, for what the host has to say. */
  "settings.get": [{ system: string }, Settings];
  "settings.appearance": [{ theme: string; language: string }, Settings];
  "settings.palette": [{ mode: "light" | "dark"; palette: Settings["palettes"]["light"] }, Settings];
  "settings.plugin": [{ plugin: Plugin; enabled: boolean }, Settings];
  "settings.agents": [{ agents: AgentSettings }, Settings];
  "settings.waiting": [{ waiting: WaitingSettings }, Settings];
  "settings.updates": [{ updates: UpdateSettings }, Settings];
  "settings.editor": [{ editor: EditorSettings }, Settings];
  "settings.keymap": [{ keymap: Settings["keymap"] }, Settings];
  "settings.templates": [{ templates: Settings["templates"] }, Settings];
  "java.templates": [{}, Settings["templates"]];
  "settings.maven": [{ maven: MavenSettings }, Settings];
  "settings.gradle": [{ gradle: GradleSettings }, Settings];
  "settings.forgetRecent": [{ path: string }, Settings];
  "folder.list": [{ path: string }, DirEntry[]];
  "jdk.list": [{ refresh?: boolean }, Jdk[]];
  "jdk.add": [{ home: string }, Jdk];
  "jdk.remove": [{ home: string }, Jdk[]];
  /** Null means the desktop opened or activated another window. */
  "project.open": [{ path: string }, ProjectStatus | null];
  "project.close": [P, null];
  "project.status": [P, ProjectStatus];
  "project.resume": [P & { paths: string[] }, TextFile[]];
  "project.reload": [P, null];
  "project.settings": [P, ProjectSettings];
  "project.configure": [P & ProjectTools, null];
  "fs.list": [P & { path: string }, DirEntry[]];
  "fs.read": [P & { path: string }, TextFile];
  "fs.merge": [{ base: string; mine: string; disk: string }, string | null];
  "fs.write": [P & SaveFile, string];
  "fs.create": [P & { path: string; what: NewEntry; text?: string }, null];
  "fs.rename": [P & { path: string; to: string }, null];
  "fs.delete": [P & { path: string }, null];
  "history.list": [P, Revision[]];
  "history.preview": [P & { id: string }, HistoryPreview];
  "history.restore": [P & { id: string; version: string | null }, string];
  "history.clear": [P & { confirmed: true }, null];
  "search.everywhere": [P & { query: string; scope: SearchScope; includeLibraries?: boolean }, Hit[]];
  "project.graph": [P, ClassGraph];
  "search.text": [P & TextQuery, TextMatches];
  "java.definition": [P & Cursor, Location[]];
  "java.implementations": [P & Cursor, Location[]];
  "java.references": [P & Cursor, Usages];
  "java.hover": [P & Cursor, Hover | null];
  /** Where else the file uses the name at the cursor. */
  "java.occurrences": [P & Cursor, Occurrence[]];
  "java.signatures": [P & Cursor, Signatures | null];
  /** The text of what the name stands for, or of what implements it. */
  "java.excerpts": [P & Cursor & { implementations: boolean }, Excerpt[]];
  "java.overridden": [P & Cursor, Location[]];
  "java.hints": [P & Cursor, Hint[]];
  /** The classes above and below the one at the cursor, or the one around it. */
  "java.family": [P & Cursor, Family];
  "java.familyOf": [P & Spot, Family];
  /** The method at the cursor, or the one around it. */
  "java.callable": [P & Cursor, Call];
  "java.callers": [P & Spot, Call[]];
  "java.impact": [P & Spot & { title: string }, Impact];
  "java.callees": [P & Spot, Call[]];
  "java.complete": [P & Cursor, Completions];
  "java.outline": [{ text: string }, OutlineItem[]];
  "java.syntax": [{ text: string }, SyntaxIssue[]];
  /** The whole file, or the lines of the selection. */
  "java.format": [P & Selection, CodeChange];
  "java.imports": [P & Selection, CodeChange];
  /** Fixes first. */
  "java.actions": [P & Selection, CodeAction[]];
  /** `null` outside of a class. */
  "java.members": [P & Selection, ClassMembers | null];
  /** `chosen`: names of fields, or ids of methods. */
  "java.generate": [P & Selection & { what: Generated; chosen: string[] }, CodeChange];
  /** `all`: whether all equal expressions are meant, once that has been asked. */
  "java.extract": [P & Selection & { what: Extracted; all: boolean | null }, Extraction];
  "java.inline": [P & Selection, CodeChange];
  "java.surround": [P & Selection & { with: Surrounding }, CodeChange];
  "config.complete": [P & Cursor, ConfigCompletions];
  "config.problems": [P & Cursor, ConfigProblem[]];
  /** Optional editor text shadows the current Java file without saving it. */
  "spring.inspect": [P & SpringQuery, SpringReport];
  "spring.request": [P & { request: SpringRequest }, SpringResponse];
  /** The resource bundle a `.properties` file belongs to, if there is one. */
  "bundle.read": [P & { path: string }, Bundle | null];
  /** Sets a value in the file of a locale, or removes it from there with `null`. */
  "bundle.set": [P & { path: string; key: string; locale: string; value: string | null }, Bundle];
  "bundle.rename": [P & { path: string; key: string; to: string }, Bundle];
  /** Removes a key from every file of the bundle. */
  "bundle.remove": [P & { path: string; key: string }, Bundle];
  /** Finds all places first. The answer has an id for the next two calls. */
  "refactor.inspect": [P & Cursor, RefactorTarget];
  "refactor.preview": [P & Cursor & { request: RevisionRequest }, RefactorPreview];
  "refactor.apply": [P & Cursor & { request: RevisionRequest; token: string }, Done];
  "refactor.unused": [P & { path: string | null }, Location[]];
  "rename.start": [P & Cursor, RenameStart];
  "rename.plan": [P & Renaming, RenamePlan];
  "rename.apply": [P & Renaming, Done];
  "changes.undo": [P & { undo: number }, Done];
  "library.read": [P & { archive: string; type: string }, LibraryText];
  "packages.read": [P & { path: string }, PackageFile];
  "packages.change": [P & { path: string } & PackageChange, CodeChange];
  "packages.catalog": [P, PackageCatalog];
  "maven.modules": [P, ModuleView[]];
  "maven.tools": [P, MavenTool[]];
  "maven.install": [None, MavenTool];
  "maven.defaults": [{ userSettings: string | null }, MavenDefaults];
  "maven.profiles": [P, Profile[]];
  "gradle.tools": [P, GradleTools];
  "build.run": [P & { path: string | null }, BuildReport];
  "run.targets": [P, RunTarget[]];
  /** Main methods, tests and optional Spring endpoints for the editor gutter. */
  "run.markers": [P & { path: string; text: string }, RunMarkers];
  "run.java": [P & { mainClass: string; debug?: boolean }, RunInfo];
  "run.maven": [P & MavenRequest, RunInfo];
  "run.gradle": [P & GradleRequest, RunInfo];
  "run.repeatBuild": [P & Run, RunInfo];
  "run.list": [P, RunInfo[]];
  /** `node`: only what this test and those inside of it have printed. */
  "run.output": [Run & { node?: number }, RunText];
  "run.input": [Run & { text: string }, null];
  "run.stop": [Run, null];
  "run.forget": [Run, null];
  "run.configurations": [P, Configurations];
  "run.configure": [P & { list: RunConfiguration[]; selected: string | null }, Configurations];
  "run.select": [P & ({ id: string | null } | { mainClass: string; path?: string }), Configurations];
  "run.start": [P & { id: string; debug?: boolean }, RunInfo];
  "tests.marks": [P & { path: string; text: string }, TestMark[]];
  "tests.related": [P & { selection: TestRequest[] }, RunInfo];
  "tests.run": [P & TestRequest & { debug?: boolean }, RunInfo];
  "tests.again": [P & Run & { what: Again; debug?: boolean }, RunInfo];
  "tests.tree": [P & Run, TestTree];
  "tests.comparison": [P & Run & { node: number }, TestComparison];
  "tests.source": [P & Run & { node: number }, Location];
  "tests.counterpart": [P & { path: string }, Counterpart];
  "tests.create": [P & NewTest, Location];
  "debug.settings": [P, DebugSettings];
  "debug.configure": [P & Partial<Pick<DebugSettings, "exceptions" | "muted" | "watches">>, null];
  "debug.toggle": [P & Line, Breakpoint | null];
  "debug.change": [P & { breakpoint: Breakpoint }, null];
  "debug.remove": [P & { ids: number[] }, null];
  "debug.attach": [P & { address: string }, RunInfo];
  "debug.state": [Run, DebugState];
  "debug.resume": [Run, null];
  "debug.pause": [Run, null];
  "debug.step": [Run & { thread: number; step: Step }, null];
  "debug.runTo": [P & Run & Line, null];
  "debug.popFrame": [Run & FrameAt, null];
  "debug.swap": [P & Run, Swap];
  "debug.threads": [Run, ThreadInfo[]];
  "debug.frames": [Run & { stop: number; thread: number; from: number; count: number }, Frames];
  "debug.locate": [Run & FrameAt, Location | null];
  "debug.variables": [Run & FrameAt, Variable[]];
  "debug.children": [Run & FrameAt & { children: Children }, Variable[]];
  "debug.evaluate": [Run & FrameAt & { text: string }, Variable];
  "debug.text": [Run & FrameAt & { object: number }, string];
  "debug.assign": [Run & FrameAt & { inside: Children | null; name: string; text: string }, Trouble | null];
  "debug.hover": [Run & FrameAt & Cursor, CodeValue | null];
  "debug.inline": [Run & FrameAt, InlineValue[]];
  "debug.complete": [P & Expression, Completions];
  "git.state": [P, GitState];
  /** Also looks for repositories that are new. */
  "git.refresh": [P, GitState];
  "git.init": [P & Task, GitState];
  /** Returns the folder. */
  "git.clone": [Task & { url: string; folder: string }, string];
  "git.act": [Repo & Task & { action: GitAction }, GitDone];
  "git.cancel": [Task, null];
  "git.answer": [{ question: number; answer: string | null }, null];
  "git.ignore": [Repo & { path: string }, null];
  "git.draft": [Repo, GitDraft];
  /** `at`: a revision, or `:2` and `:3` for the sides of a conflict. */
  "git.text": [Repo & { at: string; path: string }, GitText];
  "git.refs": [Repo, GitRefs];
  "git.log": [Repo & { query: Partial<GitLogQuery> }, GitCommit[]];
  "git.details": [Repo & { id: string }, GitDetails];
  "git.between": [Repo & { from: string; to: string }, GitChange[]];
  "git.outgoing": [Repo & { to: GitTarget | null }, GitOutgoing];
  "git.stashes": [Repo, GitStash[]];
  "git.stashed": [Repo & { id: string }, GitChange[]];
  "git.blame": [Repo & { path: string; text: string; encoding: string; lineEnds: LineEnds }, GitBlame];
  "database.list": [P, DatabaseList];
  /** Takes an address apart, or puts one together. */
  "database.address": [P & ({ url: string } | { address: DatabaseAddress }), AddressParts];
  "database.driver": [P & { draft: SourceDraft }, DriverStatus];
  /** Downloads the driver for a kind of database from Maven Central. */
  "database.download": [P & { kind: DatabaseKind }, null];
  "database.test": [P & { draft: SourceDraft }, DatabaseAbout];
  /** Returns the id. */
  "database.save": [P & { draft: SourceDraft }, string];
  /** Forgets what was changed, or hides one that the configuration names. */
  "database.remove": [Source, null];
  "database.showHidden": [P, null];
  /** `keep`: the system should remember the password. */
  "database.connect": [Source & { password?: string | null; keep?: boolean }, DatabaseAbout];
  "database.disconnect": [Source, null];
  "database.schemas": [Source, SchemaInfo[]];
  "database.showSchemas": [Source & { schemas: string[] }, null];
  /** Without their columns. */
  "database.tables": [InSchema & { refresh?: boolean }, DatabaseTable[]];
  "database.table": [InTable, TableDetail];
  /** The statement that makes it. */
  "database.definition": [InTable, string];
  /** A statement to begin with. `home`: the schema that names without one mean. */
  "database.template": [InTable & { home: string; what: Template }, string];
  /** What follows `WHERE` to find the rows with these values, or all others. */
  "database.condition": [InTable & { values: ColumnValue[]; not: boolean }, string];
  "database.rows": [P & RowsRequest, TableRows];
  /** `query`: counts what it returns instead of the rows of a table. */
  "database.count": [P & RowsRequest & { query?: string }, number];
  "database.value": [P & ValueRequest, Cell];
  /** Returns the statements. */
  "database.edit": [P & EditRequest, string[]];
  "database.statements": [P & { text: string; kind: DatabaseKind }, SqlStatement[]];
  "database.format": [P & { text: string; kind: DatabaseKind; from: number; to: number }, TextEdit[]];
  "database.execute": [P & SqlRequest, SqlRun];
  "database.cancel": [InConsole, null];
  "database.transaction": [InConsole & { what: "manual" | "commit" | "rollback" | "automatic" }, null];
  /** Ends the connection of a console, and with it what was not committed. */
  "database.release": [InConsole, null];
  "database.complete": [P & SqlCursor, SqlCompletions];
  "database.meaning": [P & SqlCursor, SqlMeaning | null];
  "database.consoles": [P, Console[]];
  /** With a text it is a new one, and otherwise the one there is. */
  "database.openConsole": [InSchema & { text?: string }, Console];
  "database.renameConsole": [P & { path: string; name: string }, Console];
  "database.deleteConsole": [P & { path: string }, null];
  /** The database a file was tied to. */
  "database.target": [P & { path: string }, FileTarget];
  "database.sendTo": [P & { path: string; target: FileTarget | null }, null];
  "database.export": [P & ExportRequest, Exported];
  "database.cancelExport": [InConsole & Task, null];
  "database.copy": [P & CopyRequest, string];
  "database.entityDefaults": [Source & { table: string }, EntityDefaults];
  "database.entity": [P & EntityRequest, EntityDraft];
  "database.entityFiles": [P & EntityRequest, EntityDraft[]];
  "database.createEntityFiles": [P & EntityRequest & { expected: EntityDraft[] }, Done];
  /** Where the tables of a mapper are known from. It never connects to anything. */
  "mapper.tables": [P & { path: string; text: string }, MapperTables];
  /** What fits the SQL or an attribute at a place in a mapper, or a statement in an annotation. */
  "mapper.complete": [P & Cursor, MapperCompletions];
  "mapper.meaning": [P & Cursor, SqlMeaning | null];
  "mapper.inspect": [P & Cursor & { includeXml?: boolean }, MapperStatement[]];
  "mapper.preview": [P & Cursor & MapperInput & { source?: string }, MapperPreview | null];
  "activity.clients": [P, AgentPrograms];
  "activity.desktopApps": [Session, string[]];
  "activity.chooseDesktop": [P & { clear: boolean; title: string }, string | null];
  "activity.openDesktop": [Session & { app: string }, boolean];
  "activity.localChat": [Session & { app?: "ChatGPT" | "DeepSeek Harness" | "custom"; action: "probe" | "authorize" | "attach" | "check" | "cover" | "detach" }, ChatPhase];
  /** Only built-in CLI presets can request project edits. Omit to inherit CLI settings.
   * `prompt` is the first message for the CLI. `prompted` in the answer says whether it could be handed over. */
  "activity.start": [P & { kind: ActivityKind; projectEdits?: boolean; prompt?: string }, Activity];
  "activity.status": [P, Activity | null];
  "activity.reviewed": [Session & { path: string; revision: number; reviewed: boolean }, null];
  "activity.decide": [Session & { revision: number; path?: string; hunk?: number; keep: boolean }, Activity];
  "activity.lines": [Session & { path: string; revision: number; version: string }, ReviewHunk[]];
  "activity.impact": [Session & { revision: number }, Impact];
  "activity.diff": [Session & { path: string }, ActivityDiff];
  "activity.share": [Session & { location: SharedLocation | null }, Activity];
  "activity.stop": [Session, Activity];
  "activity.clear": [Session, null];
  "terminal.open": [P & { path: string; columns: number; rows: number }, number];
  "terminal.write": [Terminal & { text: string }, null];
  /** A layout update queued before the terminal exited is harmless. */
  "terminal.resize": [Terminal & { columns: number; rows: number }, null];
  "terminal.close": [Terminal, null];
}

export type Method = keyof Methods;

export class HostFailure extends Error {
  constructor(
    readonly code: ErrorCode | "unreachable",
    message: string,
    /** Why git has refused something. */
    readonly why: GitWhy | null = null,
  ) {
    super(message);
  }
}

export const inDesktopApp = isTauri();

type Listener = (event: Event) => void;
const listeners = new Set<Listener>();
const deliver = (event: Event) => listeners.forEach((listener) => listener(event));

function token(): string {
  const url = new URL(location.href);
  const given = url.searchParams.get("token");
  if (given) {
    // Keep it out of the address bar and the history.
    sessionStorage.setItem("token", given);
    url.searchParams.delete("token");
    history.replaceState(null, "", url);
  }
  return sessionStorage.getItem("token") ?? "";
}

async function callServer(method: string, params: unknown): Promise<unknown> {
  const response = await fetch("/api/call", {
    method: "POST",
    headers: { "content-type": "application/json", "x-sampan-token": token() },
    body: JSON.stringify({ method, params }),
  }).catch((e: unknown) => {
    throw new HostFailure("unreachable", String(e));
  });
  if (response.ok) return response.json();
  if (response.status === 422) throw await response.json();
  throw new HostFailure("unreachable", `${response.status} ${await response.text()}`);
}

export async function call<M extends Method>(method: M, params: Methods[M][0]): Promise<Methods[M][1]> {
  try {
    const result = inDesktopApp ? await invoke("call", { method, params }) : await callServer(method, params);
    return result as Methods[M][1];
  } catch (e) {
    if (e instanceof HostFailure) throw e;
    const failure = e as { code?: ErrorCode; message?: string; why?: GitWhy };
    throw new HostFailure(failure.code ?? "unreachable", failure.message ?? String(e), failure.why);
  }
}

/** Connects to the host's events. Connect once before any operation that can emit events. */
export async function connect(): Promise<void> {
  if (inDesktopApp) {
    const channel = new Channel<Event>();
    channel.onmessage = deliver;
    await invoke("subscribe", { channel });
    return;
  }
  const source = new EventSource(`/api/events?token=${encodeURIComponent(token())}`);
  source.onmessage = (message) => deliver(JSON.parse(message.data));
  await new Promise<void>((resolve) => {
    source.onopen = () => resolve();
    source.onerror = () => resolve();
  });
}

export function onEvent(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The folder the app was started with. The tests put it into the address. */
export async function startupFolder(): Promise<string | null> {
  return inDesktopApp ? invoke("startup_folder") : new URL(location.href).searchParams.get("open");
}
