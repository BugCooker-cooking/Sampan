// Starting programs from the user interface.

import type { RunInfo } from "./bindings/RunInfo";
import type { RunTarget } from "./bindings/RunTarget";
import { dropRun } from "./consoles";
import { attach, debug, dropSession, showRun, swapEverywhere } from "./debugging";
import { openLocation, open, saveBeforeLaunch } from "./editor/documents";
import { call } from "./host/api";
import { runChoices, runFile } from "./runChoices";
import { t } from "./i18n";
import { get, projectId, report, set, toast } from "./state";
import { dropTests, runTestsAgain } from "./testing";

/** Lists the configurations again, as the host has them now. */
export async function refreshConfigurations(): Promise<void> {
  const project = projectId();
  const before = get().configurations;
  const configurations = await call("run.configurations", { project });
  if (project !== projectId() || before !== get().configurations) return;
  // The same list must stay the same object, or everything renders again.
  if (JSON.stringify(configurations) !== JSON.stringify(get().configurations)) set({ configurations });
}

/** Starts a configuration. What still runs of it is stopped first. */
export async function runConfiguration(id: string, debug = false): Promise<void> {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  return start(project, id, debug);
}

const starting = new Set<string>();
async function start(project: number, id: string, debug: boolean): Promise<void> {
  const key = project + "/" + id;
  if (starting.has(key)) return;
  starting.add(key);
  try {
    await replaceRun(project, id, debug);
  } finally {
    starting.delete(key);
  }
}

async function replaceRun(project: number, id: string, debug: boolean) {
  // A server that is still running would keep its port.
  const old = get().runs.filter((run) => run.config === id);
  await Promise.all(old.filter((run) => run.state !== "exited").map((run) => stopAndWait(run.id)));
  if (project !== projectId()) return;
  const run = await call("run.start", { project, id, debug });
  if (project !== projectId()) return;
  old.forEach((before) => forgetRun(before.id));
  showStarted(run);
}

type EntryPoint = Pick<RunTarget, "mainClass"> & { path?: string };

/** A class is started with its configuration, which is made if there is none. */
export async function runTarget(target: EntryPoint, debug = false): Promise<void> {
  const project = projectId();
  const id = await chooseTarget(target);
  if (id && project === projectId()) await start(project, id, debug);
}

/** Makes the configuration of a class the chosen one. Returns its id. */
export async function chooseTarget(target: EntryPoint): Promise<string | null> {
  const project = projectId();
  // The new main method may only exist in the editor until this save.
  if (!await saveBeforeLaunch(project)) return null;
  const configurations = await call("run.select", { project, mainClass: target.mainClass, path: target.path });
  if (project !== projectId()) return null;
  set({ configurations });
  return configurations.selected;
}

export async function chooseConfiguration(id: string): Promise<void> {
  const project = projectId();
  const configurations = await call("run.select", { project, id });
  if (project === projectId()) set({ configurations });
}

function showStarted(run: RunInfo): void {
  if (get().bottom === "services" && !run.tests && !run.debug) {
    set({ activeRun: run.id });
    return;
  }
  showConsole(run);
}

export function showConsole(run: RunInfo): void {
  if (run.debug) {
    showRun(run.id);
    set({ bottom: "debug" });
  } else set({ activeRun: run.id, bottom: "run" });
}

export async function stopAndWait(id: number): Promise<void> {
  await call("run.stop", { run: id });
  for (let i = 0; i < 90; i++) {
    const status = get().runs.find((run) => run.id === id)?.state;
    if (!status || status === "exited") return;
    if (i === 59) await call("run.stop", { run: id });
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(t("run.stopTimeout"));
}

/** Start exactly what the title bar offers, including when invoked by keyboard. */
export async function runSelected(debug = false): Promise<void> {
  const state = get();
  const { chosen, target, canRun, canDebug } = runChoices(state.configurations, runFile(state));
  if (!(debug ? canDebug : canRun)) return;
  if (chosen) return runConfiguration(chosen.id, debug);
  if (target) await runTarget(target, debug);
}

export async function runMaven(goals: string, module: number | null): Promise<void> {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  const run = await call("run.maven", { project, goals, module });
  if (project !== projectId()) return;
  set({ activeRun: run.id, bottom: "run" });
}

export async function runGradle(tasks: string, module: number | null): Promise<void> {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  const run = await call("run.gradle", { project, tasks, module });
  if (project !== projectId()) return;
  set({ activeRun: run.id, bottom: "run" });
}

/** Starts again what was run before. */
export async function runAgain(old: RunInfo): Promise<void> {
  if (old.tests) return runTestsAgain(old, { kind: "everything" });
  if (old.config && get().configurations.list.some((c) => c.id === old.config)) return runConfiguration(old.config, old.debug);
  if (old.config) return toast(t("run.removed"), true);
  if (old.mainClass) return runTarget(old, old.debug);
  if (old.debug) {
    forgetRun(old.id);
    return attach(old.title);
  }
  const project = old.project;
  if (project !== projectId() || !await saveBeforeLaunch(project)) return;
  if (old.state !== "exited") await stopAndWait(old.id);
  if (project !== projectId()) return;
  const run = await call("run.repeatBuild", { project, run: old.id });
  if (project !== projectId()) return;
  forgetRun(old.id);
  showStarted(run);
}

export async function stopRun(id: number): Promise<void> {
  await call("run.stop", { run: id });
}

/** A launch configuration doesn't necessarily describe the active process. */
export async function stopCurrent(): Promise<void> {
  const { runs, bottom, activeRun } = get();
  const alive = runs.filter((run) => run.state !== "exited");
  if (!alive.length) return;
  if (alive.length === 1) return stopRun(alive[0]!.id);
  const shown = bottom === "debug" ? debug().active : bottom === "run" || bottom === "services" ? activeRun : null;
  const button = document.querySelector(".run-box .stop-button")?.getBoundingClientRect();
  const items = alive.map((run) => ({
    label: t("run.stopNamed", { name: run.title }),
    hint: [run.debug && t("title.debug"), run.pid ? `PID ${run.pid}` : `#${run.id}`].filter(Boolean).join(" · "),
    checked: run.id === shown,
    run: () => void stopRun(run.id).catch(report),
  }));
  set({ dialog: { kind: "menu", x: button?.left ?? 10, y: (button?.bottom ?? 20) + 4, items } });
}

export function forgetRun(id: number): void {
  void call("run.forget", { run: id }).catch(() => {});
  dropRun(id);
  dropSession(id);
  dropTests(id);
  set((s) => {
    const runs = s.runs.filter((run) => run.id !== id);
    return { runs, activeRun: s.activeRun === id ? (runs.at(-1)?.id ?? null) : s.activeRun };
  });
}

export const build = async () => {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  const result = await call("build.run", { project, path: null });
  if (project !== projectId()) return;
  if (!result.ok) set({ bottom: "problems" });
  else {
    if (get().right === "activity") toast(t("review.compiled", { count: result.compiled, time: result.millis }));
    await swapEverywhere();
  }
};

/** Opens the line a stack trace mentions, in the project or in a library. */
export async function openStackFrame(className: string, line: number): Promise<void> {
  const type = className.replace(/\$.*$/, "");
  const simple = type.split(".").pop() ?? type;
  const hits = await call("search.everywhere", { project: projectId(), query: simple, scope: "types" });
  const hit = hits.find((h) => `${h.container}.${h.name}` === type);
  if (!hit) return;
  const span = { line: line - 1, column: 0, endColumn: 0 };
  if (hit.libraryType) await openLocation({ path: hit.path, libraryType: hit.libraryType, span, title: "", container: "" });
  else await open({ path: hit.path, libraryType: null, span });
}
