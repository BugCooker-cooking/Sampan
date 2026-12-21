// Keeps the state in step with the host.

import type { ProjectStatus } from "./bindings/ProjectStatus";
import { receiveActivity, resetActivity, restoreActivity } from "./activity";
import { dropAll, terminalEnded, printRun, printTerminal } from "./consoles";
import { databaseChanged, databasesMayHaveChanged, resetDatabases } from "./database";
import { findSessions, resetDebug, settingsChanged, stateChanged } from "./debugging";
import { changedOnDisk, closeAll, mayCloseAll, onSaved, saveAll } from "./editor/documents";
import { changeGit, gitHasSaid, refreshGit, resetGit } from "./git";
import { resetHierarchy } from "./hierarchy";
import { call, onEvent } from "./host/api";
import { setWindowTitle } from "./host/platform";
import { languageOf } from "./i18n";
import { mappersMayHaveChanged, resetMappers } from "./mappers";
import { resetRefactoring } from "./refactoring";
import { refreshConfigurations } from "./running";
import { resetSheets, startSheets, useExported } from "./sheets";
import { resetSql, startSql } from "./sqlRuns";
import { get, projectId, report, resetProject, set, toast } from "./state";
import { findTests, resetTests, testsChanged, testsEnded } from "./testing";

const CHECK_DELAY = 500;

export async function openProject(path: string): Promise<void> {
  if (get().project && !(await closeProject())) return;
  const project = await call("project.open", { path });
  resetProject(project);
  resetActivity();
  resetHierarchy();
  resetTests();
  resetDebug();
  resetGit();
  resetRefactoring();
  forgetDatabases();
  set({ settings: await call("settings.get", { system: languageOf("") }), runs: await call("run.list", { project: project.id }) });
  await findSessions();
  await restoreActivity(project.id);
  await findTests();
  await setWindowTitle(`${project.name} – Sampan`);
  void refreshGit().catch(report);
  // It may have been loaded already, when the window was opened again.
  applyStatus(await call("project.status", { project: project.id }), true);
}

function forgetDatabases(): void {
  resetMappers();
  resetSql();
  resetSheets();
  resetDatabases();
}

/** Says whether it was closed. Somebody may want to keep what has not been saved. */
export async function closeProject(): Promise<boolean> {
  await saveAll();
  if (!(await mayCloseAll())) return false;
  const id = projectId();
  dropAll();
  resetActivity();
  resetHierarchy();
  closeAll();
  resetProject(null);
  resetTests();
  resetDebug();
  resetGit();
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
  if (!now.loading && (before.loading || first)) void refreshTargets().catch(report);
  if (!now.loading && before.revision !== now.revision) databasesMayHaveChanged();
}

async function refreshTargets(): Promise<void> {
  const targets = await call("run.targets", { project: projectId() });
  // The same list must stay the same object, or everything renders again.
  if (JSON.stringify(targets) !== JSON.stringify(get().targets)) set({ targets });
  await refreshConfigurations();
}

let targetTimer: ReturnType<typeof setTimeout> | undefined;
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
  startSheets();
  startSql();
  onEvent((event) => {
    switch (event.type) {
      case "activity":
        return receiveActivity(event.project, event.session, event.state);
      case "projectStatus":
        return applyStatus(event.status);
      case "filesChanged":
        if (event.project !== projectId()) return;
        set((s) => ({ filesVersion: s.filesVersion + 1 }));
        void changedOnDisk(event.paths).catch(report);
        clearTimeout(targetTimer);
        targetTimer = setTimeout(() => void refreshTargets().catch(() => {}), 300);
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
