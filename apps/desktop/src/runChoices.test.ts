import { expect, test } from "vitest";
import type { RunConfiguration } from "./bindings/RunConfiguration";
import type { RunTarget } from "./bindings/RunTarget";
import type { Tab } from "./state";
import { fileTarget, runChoices, runFile } from "./runChoices";

const main = (name: string, path = "/src/" + name + ".java", line = 4): RunTarget => ({
  name, path, line, module: "app", mainClass: "shop." + name, springBoot: false, ambiguous: false,
});
const config = (id: string, kind: RunConfiguration["kind"], mainClass = "", temporary = false) =>
  ({ id, name: id, kind, mainClass, temporary }) as RunConfiguration;
const app = main("App");
const tool = main("Tool");
const appTab = { id: app.path, path: app.path, runTargets: [app] } as Tab;
const empty = { list: [], selected: null };
const recent = config("recent", "application", app.mainClass, true);
const boot = config("dev", "springBoot", app.mainClass);
const server = config("server", "tomcat");

test("the companion can launch a sole main and remembers a specific choice among several", () => {
  expect(runChoices(empty, undefined, [app]).target).toBe(app);
  expect(runChoices(empty, undefined, [app, tool]).canRun).toBe(false);
  expect(runChoices({ list: [recent], selected: recent.id }, undefined, [tool, app]).target).toBe(app);
  expect(runChoices({ list: [boot], selected: null }, undefined, [app]).chosen).toBe(boot);
  expect(runChoices(empty, undefined).targets).toEqual([]);
});

test("only the active source owns the implicit target, even with a cached copy of the same path", () => {
  const state = { active: app.path, tabs: [appTab], tool: null };
  expect(runFile(state)).toBe(appTab);
  expect(runFile({ ...state, tool: "graph" })).toBeUndefined();
  expect(runFile({ ...state, active: null })).toBeUndefined();
  for (const hidden of [{ comparison: {} }, { libraryType: "shop.App" }, { trouble: "deleted" }, { trouble: "conflict" }, { table: {} }, { bundle: true }]) {
    expect(runFile({ ...state, tabs: [{ ...appTab, ...hidden } as Tab] })).toBeUndefined();
  }
  expect(runChoices(empty, appTab)).toMatchObject({ target: app, targets: [app], canRun: true, canDebug: true });
  expect(runChoices(empty, { path: tool.path, runTargets: [app] }).canDebug).toBe(false);
});

test("a temporary main never wins after switching files or closing the editor", () => {
  const tempBoot = config("demo", "springBoot", tool.mainClass, true);
  for (const selected of [recent.id, tempBoot.id, null]) {
    const history = { list: [recent, tempBoot], selected };
    for (const tab of [undefined, { path: "pom.xml" }, { path: app.path, runTargets: [] }]) {
      expect(runChoices(history, tab)).toMatchObject({ configs: [], targets: [], canRun: false, canDebug: false });
    }
    expect(runChoices(history, appTab)).toMatchObject({ target: app, targets: [app], focus: recent.id });
    expect(runChoices(history, { path: tool.path, runTargets: [tool] })).toMatchObject({ target: tool, targets: [tool], focus: tempBoot.id });
  }
});

test("saved configurations stay available and a matching current file appears only once", () => {
  const local = config("local", "application", app.mainClass);
  const junit = config("test", "junit", "", true);
  const list = [recent, local, boot, server, junit];
  const saved = [local, boot, server, junit];
  for (const chosen of saved) {
    const configs = { list, selected: chosen.id };
    expect(runChoices(configs)).toMatchObject({ chosen, configs: saved, targets: [], canRun: true });
    expect(runChoices(configs, appTab)).toMatchObject({ chosen, configs: saved, targets: [] });
    expect(runChoices(configs, { path: tool.path, runTargets: [tool] })).toMatchObject({ chosen, configs: saved, targets: [tool] });
  }
  expect(runChoices({ list: [recent, boot], selected: recent.id }, appTab).chosen).toBe(boot);
  const remote = config("remote", "remote");
  expect(runChoices({ list: [remote], selected: remote.id }, appTab)).toMatchObject({ chosen: remote, canRun: false, canDebug: true });
});

test("the class matching the file name is preferred unless another entry point is selected", () => {
  const path = "C:\\项目\\src\\App.java";
  const demo = main("Demo", path, 1);
  const entry = main("App", path, 5);
  const runTargets = [demo, entry];
  expect(fileTarget(runTargets, path)).toBe(entry);
  expect(fileTarget(runTargets, path, 1)).toBe(demo);
  const selected = config("selected", "application", demo.mainClass, true);
  expect(runChoices({ list: [selected], selected: selected.id }, { path, runTargets }).target).toBe(demo);
});

test("configurations for a class in a different module never shadow the current file", () => {
  const local = { ...app, ambiguous: true };
  const tab = { ...appTab, runTargets: [local] };
  const other = { ...boot, mainFile: "/other/src/App.java" };
  const saved = { ...boot, mainFile: app.path };
  for (const candidate of [other, boot]) {
    const choices = runChoices({ list: [candidate], selected: null }, tab);
    expect(choices).toMatchObject({ configs: [candidate], targets: [local], target: local, focus: undefined });
  }
  expect(runChoices({ list: [saved], selected: null }, tab)).toMatchObject({ chosen: saved, targets: [] });
});
