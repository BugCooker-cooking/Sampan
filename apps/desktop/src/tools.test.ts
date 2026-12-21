import { afterEach, expect, test } from "vitest";
import { get, set } from "./state";
import { enabled, openTool, pluginIds } from "./tools";

const { settings } = get();
afterEach(() => set({ settings, tool: null, toolTabs: [] }));

test("a tool that is only planned does not open an empty tab", () => {
  expect(pluginIds.every(enabled)).toBe(true);
  expect(enabled("deployment")).toBe(false);
  openTool("deployment");
  expect(get().toolTabs).toEqual([]);
  openTool("graph");
  expect(get().toolTabs).toEqual(["graph"]);
});

test("a tool that was turned off does not open", () => {
  set({ settings: { ...settings, disabledPlugins: ["graph"] } });
  openTool("graph");
  expect([enabled("graph"), get().tool]).toEqual([false, null]);
});
