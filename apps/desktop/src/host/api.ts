// The host API with types. The same calls go to the desktop shell or, in a
// browser, to the local server.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import type { Again } from "../bindings/Again";
import type { AppInfo } from "../bindings/AppInfo";
import type { Breakpoint } from "../bindings/Breakpoint";
import type { BuildReport } from "../bindings/BuildReport";
import type { Bundle } from "../bindings/Bundle";
import type { Children } from "../bindings/Children";
import type { ClassMembers } from "../bindings/ClassMembers";
import type { CodeAction } from "../bindings/CodeAction";
import type { CodeChange } from "../bindings/CodeChange";
import type { CodeValue } from "../bindings/CodeValue";
import type { Completions } from "../bindings/Completions";
import type { Configurations } from "../bindings/Configurations";
import type { ConfigCompletions } from "../bindings/ConfigCompletions";
import type { ConfigProblem } from "../bindings/ConfigProblem";
import type { Counterpart } from "../bindings/Counterpart";
import type { Cursor } from "../bindings/Cursor";
import type { DebugSettings } from "../bindings/DebugSettings";
import type { DebugState } from "../bindings/DebugState";
import type { DirEntry } from "../bindings/DirEntry";
import type { Done } from "../bindings/Done";
import type { EditorSettings } from "../bindings/EditorSettings";
import type { ErrorCode } from "../bindings/ErrorCode";
import type { Event } from "../bindings/Event";
import type { Expression } from "../bindings/Expression";
import type { Extracted } from "../bindings/Extracted";
import type { Extraction } from "../bindings/Extraction";
import type { ExtraKind } from "../bindings/ExtraKind";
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
import type { MavenDefaults } from "../bindings/MavenDefaults";
import type { MavenRequest } from "../bindings/MavenRequest";
import type { MavenSettings } from "../bindings/MavenSettings";
import type { MavenTool } from "../bindings/MavenTool";
import type { ModuleView } from "../bindings/ModuleView";
import type { NewEntry } from "../bindings/NewEntry";
import type { NewTest } from "../bindings/NewTest";
import type { OutlineItem } from "../bindings/OutlineItem";
import type { Profile } from "../bindings/Profile";
import type { ProjectSettings } from "../bindings/ProjectSettings";
import type { ProjectTools } from "../bindings/ProjectTools";
import type { ProjectStatus } from "../bindings/ProjectStatus";
import type { RenamePlan } from "../bindings/RenamePlan";
import type { RenameStart } from "../bindings/RenameStart";
import type { RunInfo } from "../bindings/RunInfo";
import type { RunConfiguration } from "../bindings/RunConfiguration";
import type { RunTarget } from "../bindings/RunTarget";
import type { RunText } from "../bindings/RunText";
import type { SaveFile } from "../bindings/SaveFile";
import type { SearchScope } from "../bindings/SearchScope";
import type { Selection } from "../bindings/Selection";
import type { Settings } from "../bindings/Settings";
import type { Step } from "../bindings/Step";
import type { Surrounding } from "../bindings/Surrounding";
import type { Swap } from "../bindings/Swap";
import type { SyntaxIssue } from "../bindings/SyntaxIssue";
import type { TestComparison } from "../bindings/TestComparison";
import type { TestMark } from "../bindings/TestMark";
import type { TestRequest } from "../bindings/TestRequest";
import type { TestTree } from "../bindings/TestTree";
import type { TextFile } from "../bindings/TextFile";
import type { TextMatches } from "../bindings/TextMatches";
import type { TextQuery } from "../bindings/TextQuery";
import type { ThreadInfo } from "../bindings/ThreadInfo";
import type { Trouble } from "../bindings/Trouble";
import type { Usages } from "../bindings/Usages";
import type { Variable } from "../bindings/Variable";

type None = Record<string, never>;
type P = { project: number };
type Run = { run: number };
type Terminal = { terminal: number };
/** A repository of the project, named by its folder. */
type Repo = { project: number; repo: string };
/** Work that can be cancelled. The user interface counts it. */
type Task = { task: number };
/** A line of a file or of library code, counted from 0. */
type Line = { path: string; libraryType: string | null; line: number };

type Renaming = { id: number; name: string; extras: ExtraKind[] };

/** Parameters and result of every method. `METHODS` in the host is the same list. */
export interface Methods {
  "app.info": [None, AppInfo];
  /** `system`: the language of the system, for what the host has to say. */
  "settings.get": [{ system: string }, Settings];
  "settings.appearance": [{ theme: string; language: string }, Settings];
  "settings.editor": [{ editor: EditorSettings }, Settings];
  "settings.maven": [{ maven: MavenSettings }, Settings];
  "settings.gradle": [{ gradle: GradleSettings }, Settings];
  "settings.forgetRecent": [{ path: string }, Settings];
  "folder.list": [{ path: string }, DirEntry[]];
  "jdk.list": [{ refresh?: boolean }, Jdk[]];
  "jdk.add": [{ home: string }, Jdk];
  "jdk.remove": [{ home: string }, Jdk[]];
  "project.open": [{ path: string }, ProjectStatus];
  "project.close": [P, null];
  "project.status": [P, ProjectStatus];
  "project.reload": [P, null];
  "project.settings": [P, ProjectSettings];
  "project.configure": [P & ProjectTools, null];
  "fs.list": [P & { path: string }, DirEntry[]];
  "fs.read": [P & { path: string }, TextFile];
  "fs.write": [P & SaveFile, string];
  "fs.create": [P & { path: string; what: NewEntry; text?: string }, null];
  "fs.rename": [P & { path: string; to: string }, null];
  "fs.delete": [P & { path: string }, null];
  "search.everywhere": [P & { query: string; scope: SearchScope }, Hit[]];
  "search.text": [P & TextQuery, TextMatches];
  "java.definition": [P & Cursor, Location[]];
  "java.implementations": [P & Cursor, Location[]];
  "java.references": [P & Cursor, Usages];
  "java.hover": [P & Cursor, Hover | null];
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
  /** The resource bundle a `.properties` file belongs to, if there is one. */
  "bundle.read": [P & { path: string }, Bundle | null];
  /** Sets a value in the file of a locale, or removes it from there with `null`. */
  "bundle.set": [P & { path: string; key: string; locale: string; value: string | null }, Bundle];
  "bundle.rename": [P & { path: string; key: string; to: string }, Bundle];
  /** Removes a key from every file of the bundle. */
  "bundle.remove": [P & { path: string; key: string }, Bundle];
  /** Finds all places first. The answer has an id for the next two calls. */
  "rename.start": [P & Cursor, RenameStart];
  "rename.plan": [P & Renaming, RenamePlan];
  "rename.apply": [P & Renaming, Done];
  "changes.undo": [P & { undo: number }, Done];
  "library.read": [P & { archive: string; type: string }, LibraryText];
  "maven.modules": [P, ModuleView[]];
  "maven.tools": [P, MavenTool[]];
  "maven.install": [None, MavenTool];
  "maven.defaults": [{ userSettings: string | null }, MavenDefaults];
  "maven.profiles": [P, Profile[]];
  "gradle.tools": [P, GradleTools];
  "build.run": [P & { path: string | null }, BuildReport];
  "run.targets": [P, RunTarget[]];
  "run.java": [P & { mainClass: string; debug?: boolean }, RunInfo];
  "run.maven": [P & MavenRequest, RunInfo];
  "run.gradle": [P & GradleRequest, RunInfo];
  "run.list": [P, RunInfo[]];
  /** `node`: only what this test and those inside of it have printed. */
  "run.output": [Run & { node?: number }, RunText];
  "run.input": [Run & { text: string }, null];
  "run.stop": [Run, null];
  "run.forget": [Run, null];
  "run.configurations": [P, Configurations];
  "run.configure": [P & { list: RunConfiguration[]; selected: string | null }, Configurations];
  "run.select": [P & ({ id: string | null } | { mainClass: string }), Configurations];
  "run.start": [P & { id: string; debug?: boolean }, RunInfo];
  "tests.marks": [P & { path: string; text: string }, TestMark[]];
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
  "debug.frames": [Run & { thread: number; from: number; count: number }, Frames];
  "debug.locate": [Run & { thread: number; frame: number }, Location | null];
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
  "terminal.open": [P & { path: string; columns: number; rows: number }, number];
  "terminal.write": [Terminal & { text: string }, null];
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

/** Connects to the host's events. Call it once, before the first method. */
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
