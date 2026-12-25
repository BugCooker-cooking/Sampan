import type { Configurations } from "./bindings/Configurations";
import type { RunConfiguration } from "./bindings/RunConfiguration";
import type { RunTarget } from "./bindings/RunTarget";
import type { State, Tab } from "./state";

/** A diff, including a tracked snapshot, can have the same path as a source tab. */
export function runFile({ active, tabs, tool }: Pick<State, "active" | "tabs" | "tool">): Tab | undefined {
  if (tool || !active) return;
  const tab = tabs.find((item) => item.id === active);
  if (tab?.path.endsWith(".java") && !tab.libraryType && !tab.comparison && !tab.table && !tab.bundle && !tab.trouble) return tab;
}

/** Prefer the top-level class named after the file, then declaration order. */
export function fileTarget(targets: RunTarget[], path: string, line?: number) {
  const name = path.split(/[\\/]/).pop()?.replace(/\.java$/, "");
  return targets.find((target) => target.line === line)
    ?? targets.find((target) => target.mainClass.split(".").pop() === name)
    ?? targets[0];
}

const startsClass = (c: RunConfiguration) => c.kind === "application" || c.kind === "springBoot";
const matches = (c: RunConfiguration, target: RunTarget) =>
  startsClass(c) && c.mainClass === target.mainClass && (c.mainFile ? c.mainFile === target.path : !target.ambiguous);

/** One decision for the chooser, the buttons and their keyboard shortcuts.
 * Temporary class configurations remember launch options, not a global selection. */
export function runChoices({ list, selected }: Configurations, tab?: Pick<Tab, "path" | "runTargets">, projectTargets?: RunTarget[]) {
  const configs = list.filter((c) => !c.temporary || !startsClass(c));
  const current = tab?.runTargets?.filter((target) => target.path === tab.path) ?? [];
  const saved = (target: RunTarget) => configs.find((c) => matches(c, target));
  // Only the compact desktop companion has no visible editor. There, allow
  // picking an indexed main without first opening its source in the IDE.
  const available = projectTargets ?? current;
  const targets = available.filter((target) => !saved(target));
  const previous = list.find((c) => c.id === selected && c.temporary && startsClass(c));
  const preferred = (previous && available.find((target) => matches(previous, target)))
    ?? (tab && fileTarget(available.filter(item => item.path === tab.path), tab.path))
    ?? (projectTargets?.length === 1 ? projectTargets[0] : undefined);
  const chosen = configs.find((c) => c.id === selected) ?? (preferred && saved(preferred));
  const target = chosen ? undefined : preferred;
  const focus = chosen?.id ?? (target && list.find((c) => matches(c, target))?.id);
  const canDebug = !!(chosen || target);
  return { configs, targets, chosen, target, focus, canDebug, canRun: canDebug && chosen?.kind !== "remote" };
}
