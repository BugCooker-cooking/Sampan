// Starting programs from the user interface.

import type { RunConfiguration } from "./bindings/RunConfiguration";
import type { RunInfo } from "./bindings/RunInfo";
import type { RunTarget } from "./bindings/RunTarget";
import { dropRun } from "./consoles";
import { attach, debug, dropSession, showRun, swapEverywhere } from "./debugging";
import { openLocation, open, saveAll } from "./editor/documents";
import { call } from "./host/api";
import { get, projectId, set } from "./state";
import { dropTests, runTestsAgain } from "./testing";

/** Lists the configurations again, as the host has them now. */
export async function refreshConfigurations(): Promise<void> {
  const configurations = await call("run.configurations", { project: projectId() });
  // The same list must stay the same object, or everything renders again.
  if (JSON.stringify(configurations) !== JSON.stringify(get().configurations)) set({ configurations });
}

/** What the run button starts. */
export function chosenConfiguration(): RunConfiguration | null {
  const { list, selected } = get().configurations;
  return list.find((c) => c.id === selected) ?? null;
}

/** Starts a configuration. What still runs of it is stopped first. */
export async function runConfiguration(id: string, debug = false): Promise<void> {
  await saveAll();
  // A server that is still running would keep its port.
  const old = get().runs.filter((run) => run.config === id);
  await Promise.all(old.filter((run) => run.state !== "exited").map((run) => stopAndWait(run.id)));
  const run = await call("run.start", { project: projectId(), id, debug });
  old.forEach((before) => forgetRun(before.id));
  showStarted(run);
}

/** A class is started with its configuration, which is made if there is none, as IDEA does. */
export async function runTarget(target: RunTarget, debug = false): Promise<void> {
  const id = await chooseTarget(target);
  if (id) await runConfiguration(id, debug);
}

/** Makes the configuration of a class the chosen one. Returns its id. */
export async function chooseTarget(target: RunTarget): Promise<string | null> {
  const configurations = await call("run.select", { project: projectId(), mainClass: target.mainClass });
  set({ configurations });
  return configurations.selected;
}

export async function chooseConfiguration(id: string): Promise<void> {
  set({ configurations: await call("run.select", { project: projectId(), id }) });
}

function showStarted(run: RunInfo): void {
  if (run.debug) {
    showRun(run.id);
    set({ bottom: "debug" });
  } else set({ activeRun: run.id, bottom: "run" });
}

export async function stopAndWait(id: number): Promise<void> {
  await call("run.stop", { run: id });
  for (let i = 0; i < 60; i++) {
    if (get().runs.find((run) => run.id === id)?.state === "exited") return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  await call("run.stop", { run: id });
}

/** Starts the chosen configuration, or else the first class there is. */
export async function runSelected(debug = false): Promise<void> {
  const chosen = chosenConfiguration();
  if (chosen) return runConfiguration(chosen.id, debug);
  const first = get().targets[0];
  if (first) await runTarget(first, debug);
}

export async function runMaven(goals: string, module: number | null): Promise<void> {
  await saveAll();
  const run = await call("run.maven", { project: projectId(), goals, module });
  set({ activeRun: run.id, bottom: "run" });
}

export async function runGradle(tasks: string, module: number | null): Promise<void> {
  await saveAll();
  const run = await call("run.gradle", { project: projectId(), tasks, module });
  set({ activeRun: run.id, bottom: "run" });
}

/** Starts again what was run before. */
export async function runAgain(old: RunInfo): Promise<void> {
  if (old.tests) return runTestsAgain(old, { kind: "everything" });
  if (old.config && get().configurations.list.some((c) => c.id === old.config)) return runConfiguration(old.config, old.debug);
  const target = get().targets.find((x) => x.mainClass === old.mainClass);
  if (target) return runTarget(target, old.debug);
  if (old.debug) {
    forgetRun(old.id);
    return attach(old.title);
  }
  if (old.state !== "exited") await stopRun(old.id);
  if (old.title.startsWith("gradle ")) return runGradle(old.title.slice("gradle ".length), null);
  await runMaven(old.title.replace(/^mvn /, ""), null);
}

export async function stopRun(id: number): Promise<void> {
  await call("run.stop", { run: id });
}

/** Ends the program one is looking at, or else the one that was started last. */
export async function stopCurrent(): Promise<void> {
  const { runs, bottom, activeRun } = get();
  const alive = runs.filter((run) => run.state !== "exited");
  const shown = bottom === "debug" ? debug().active : activeRun;
  const run = alive.find((r) => r.id === shown) ?? alive.at(-1);
  if (run) await stopRun(run.id);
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
  await saveAll();
  const result = await call("build.run", { project: projectId(), path: null });
  if (!result.ok) set({ bottom: "problems" });
  else await swapEverywhere();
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
