// Registry of bundled tool windows. Only metadata is imported at startup.
// Views are loaded the first time a tab opens and unmounted when it closes.
import { Database, DiffFile, Graph, type Icon, Leaf, Server } from "./icons";
import type { Plugin } from "./bindings/Plugin";
import { call } from "./host/api";
import { get, set } from "./state";

export const plugins: Record<Plugin, Icon> = {
  graph: Graph,
  spring: Leaf,
  database: Database,
  deployment: Server,
  activity: DiffFile,
};

/** The tools one can use. The others are only planned, so nothing leads to them. */
export const pluginIds = ["database", "graph", "spring", "activity"] as Plugin[];
export const enabled = (plugin: Plugin) => pluginIds.includes(plugin) && !get().settings.disabledPlugins.includes(plugin);

export function openTool(plugin: Plugin) {
  if (!enabled(plugin)) return;
  if (plugin === "activity" || plugin === "database") return set({ right: plugin });
  set((s) => ({ tool: plugin, toolTabs: s.toolTabs.includes(plugin) ? s.toolTabs : [...s.toolTabs, plugin] }));
}

export function closeTool(plugin: Plugin) {
  set((s) => {
    const toolTabs = s.toolTabs.filter((p) => p !== plugin);
    return { toolTabs, springFocus: plugin === "spring" ? undefined : s.springFocus, tool: s.tool !== plugin ? s.tool : s.active ? null : toolTabs.at(-1) ?? null };
  });
}

export async function enablePlugin(plugin: Plugin, on: boolean) {
  const settings = await call("settings.plugin", { plugin, enabled: on });
  if (!on) closeTool(plugin);
  set((s) => ({ settings, right: !on && s.right === plugin ? null : s.right }));
}
