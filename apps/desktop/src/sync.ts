// Keeps the state in step with the host.

import type { ProjectStatus } from "./bindings/ProjectStatus";
import { receiveActivity, resetActivity, restoreActivity } from "./activity";
import { layout, useCompanion } from "./companion";
import type { CompanionView } from "./bindings/CompanionView";
import { dropAll, focusTerminal, terminalEnded, printRun, printTerminal } from "./consoles";
import { databaseChanged, databasesMayHaveChanged, resetDatabases } from "./database";
import { findSessions, resetDebug, settingsChanged, stateChanged } from "./debugging";
import { compare, open, changedOnDisk, closeAll, mayCloseAll, onSaved, saveAll } from "./editor/documents";
import { rememberWorkspace, restoreWorkspace, watchWorkspace } from "./editor/workspace";
import { changeGit, gitHasSaid, refreshGit, resetGit } from "./git";
import { resetHierarchy } from "./hierarchy";
import { call, inDesktopApp, onEvent } from "./host/api";
import { pickFolder, setWindowTitle } from "./host/platform";
import { languageOf, t } from "./i18n";
import { mappersMayHaveChanged, resetMappers } from "./mappers";
import { resetRefactoring } from "./refactoring";
import { refreshConfigurations } from "./running";
import { resetSheets, startSheets, useExported } from "./sheets";
import { resetSql, startSql } from "./sqlRuns";
import { get, projectId, report, resetProject, set, toast } from "./state";
import { findTests, resetTests, testsChanged, testsEnded } from "./testing";
import { followTally } from "./waiting/tally";
import { filesMoved, noteSaved, resetTurns, watchForReader } from "./waiting/turns";

const CHECK_DELAY = 500;

let nextPreview = 0;
async function showCompanionView(project: number, view: CompanionView) {
  if (project !== projectId() || get().dialog) return;
  if (useCompanion.getState().mode !== "normal" && !await layout("normal")) return;
  if (project !== projectId() || get().dialog) return;
  if (view.kind === "terminal") return focusTerminal();
  if (view.kind === "run") return set({ bottom: "run", focused: "run" });
  if (view.kind === "file") return open({ path: view.path, libraryType: null });
  const { path, kind, line } = view.diff.file;
  // Never offer accept/reject against a different review in this window.
  await compare({
    repo: "", left: { kind: "snapshot", label: t(kind === "added" ? "diff.noFile" : "activity.before") },
    right: kind === "deleted" ? { kind: "nothing", label: t("diff.deleted") } : { kind: "snapshot", label: t("activity.after") },
    snapshot: { kind: "companion", preview: ++nextPreview, line },
  }, path, { texts: view.diff });
}

export async function chooseProject(title: string): Promise<void> {
  const path = await pickFolder(title);
  if (path) await openProject(path);
  else if (path === undefined) set({ dialog: { kind: "folder", title, done: (chosen) => void openProject(chosen).catch(report) } });
}

let closing: Promise<boolean> | undefined;

export async function openProject(path: string): Promise<void> {
  // The welcome page can be visible before the previous root is released.
  if (closing && !(await closing)) return;
  // The single-page HTTP client still replaces its project. The native host
  // routes by canonical root, even when the request comes from a clone or a
  // second welcome page. Never tear down the caller before that decision.
  if (!inDesktopApp && get().project && !(await closeProject())) return;
  const project = await call("project.open", { path });
  if (!project || project.id === projectId()) return;
  resetProject(project);
  resetActivity();
  resetHierarchy();
  resetTests();
  resetDebug();
  resetGit();
  resetTurns();
  resetRefactoring();
  forgetDatabases();
  // The project can already be indexed when an existing window reopens.
  // Read these independently and never replay state into a newer project.
  const [settings, runs, status] = await Promise.all([
    call("settings.get", { system: languageOf("") }),
    call("run.list", { project: project.id }),
    call("project.status", { project: project.id }),
  ]);
  if (projectId() !== project.id) return;
  set({ settings, runs });
  applyStatus(status, true);
  // The empty workbench doesn't require test trees, Git status or the
  // optional review archive. Do not block the first paint on any of them.
  const onError = (e: unknown) => { if (projectId() === project.id) report(e); };
  void findSessions().catch(onError);
  void findTests().catch(onError);
  void setWindowTitle(`${project.name} – Sampan`).catch(onError);
  restoreWorkspace();
  void refreshGit().catch(onError);
  void restoreActivity(project.id).catch(onError);
}

function forgetDatabases(): void {
  resetMappers();
  resetSql();
  resetSheets();
  resetDatabases();
}

/** Says whether it was closed. Somebody may want to keep what has not been saved. */
export function closeProject(): Promise<boolean> {
  return closing ??= closeCurrentProject().finally(() => { closing = undefined; });
}

async function closeCurrentProject(): Promise<boolean> {
  await saveAll();
  if (!(await mayCloseAll())) return false;
  const id = projectId();
  rememberWorkspace();
  dropAll();
  resetActivity();
  resetHierarchy();
  closeAll();
  resetProject(null);
  resetTests();
  resetDebug();
  resetGit();
  resetTurns();
  resetRefactoring();
  forgetDatabases();
  await call("project.close", { project: id });
  await setWindowTitle("Sampan");
  return true;
}

function applyStatus(status: ProjectStatus, first = false): void {
  const before = get().project;
  if (before?.id !== status.id) return;
  // An answer and an event can overtake each other.
  const now = status.revision < before.revision ? before : status;
  set({ project: now });
  if (!now.loading && (before.loading || first)) void refreshConfigurations().catch(report);
  if (!now.loading && before.revision !== now.revision) databasesMayHaveChanged();
}

let checkTimer: ReturnType<typeof setTimeout> | undefined;

/** Compiles the module of a file that was saved, to show its mistakes. */
function check(path: string): void {
  clearTimeout(checkTimer);
  checkTimer = setTimeout(() => {
    const { project, building, syntax } = get();
    if (!project || project.loading || !project.jdk || project.modules === 0) return;
    if (building) return check(path);
    // The compiler would only repeat that something is missing.
    if (syntax[path]?.length) return;
    call("build.run", { project: project.id, path }).catch(() => {});
  }, CHECK_DELAY);
}

export function startSync(): void {
  onSaved(check);
  onSaved(noteSaved);
  watchWorkspace();
  watchForReader();
  followTally();
  startSheets();
  startSql();
  onEvent((event) => {
    switch (event.type) {
      case "companionOpen":
        return void showCompanionView(event.project, event.view).catch(report);
      case "activity":
        return receiveActivity(event.project, event.session, event.state);
      case "projectStatus":
        return applyStatus(event.status);
      case "filesChanged":
        if (event.project !== projectId()) return;
        set((s) => ({ filesVersion: s.filesVersion + 1 }));
        filesMoved(event.paths);
        void changedOnDisk(event.paths).catch(report);
        // That is where the addresses of databases come from.
        if (event.paths.some((path) => /\.(ya?ml|properties)$/i.test(path))) databasesMayHaveChanged();
        return;
      case "problems":
        if (event.project === projectId()) set({ problems: event.problems });
        return;
      case "building":
        if (event.project === projectId()) set({ building: event.active });
        return;
      case "runChanged": {
        const { run } = event;
        if (run.project !== projectId()) return;
        if (run.tests && run.state === "exited") testsEnded(run);
        return set((s) => ({ runs: s.runs.some((r) => r.id === run.id) ? s.runs.map((r) => (r.id === run.id ? run : r)) : [...s.runs, run] }));
      }
      case "runOutput":
        return printRun(event.run, event);
      case "tests":
        return testsChanged(event.run, event.nodes, event.summary);
      case "breakpoints":
        if (event.project === projectId()) settingsChanged(event.debug);
        return;
      case "debug":
        return stateChanged(event.state);
      case "git":
        if (event.project === projectId()) changeGit({ state: event.state });
        return;
      case "gitOutput":
        return gitHasSaid(event.task, event.text);
      case "gitQuestion":
        return changeGit((s) => ({ questions: [...s.questions, event.question] }));
      case "terminalOutput":
        return void printTerminal(event.terminal, event.text);
      case "terminalClosed":
        return terminalEnded(event.terminal, event.code);
      case "databaseChanged":
        if (event.project !== projectId()) return;
        databaseChanged(event.source, event.schema);
        return mappersMayHaveChanged();
      case "tablesRead":
        if (event.project === projectId()) mappersMayHaveChanged();
        return;
      case "exported":
        if (event.project === projectId()) useExported.setState({ task: event.task, rows: event.rows });
        return;
      case "download":
        return set({ download: { received: event.received, total: event.total } });
    }
  });
  window.addEventListener("blur", () => void saveAll());
  window.addEventListener("unhandledrejection", (e) => toast(String(e.reason?.message ?? e.reason), true));
}
