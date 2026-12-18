// Everything that has a shortcut. The keys are those of IntelliJ IDEA.

import { extract, generate, inEditor, inline, optimizeImports, refactorThis, reformat, showActions, surround } from "./coding";
import { newTerminal } from "./consoles";
import { toggleBlame } from "./editor/blame";
import { compareActive, nextDifference, rollbackHere } from "./editor/changes";
import { activeTab, close, editor, go, saveAll } from "./editor/documents";
import { findUsages, goToDefinition, goToImplementations } from "./editor/java";
import { runHere } from "./editor/runButtons";
import { startRename } from "./refactoring";
import { pause, popFrame, resume, runToCursor, step, swapCode, toggleBreakpoint } from "./debugging";
import { askAbout } from "./editor/ask";
import { currentRepository, newBranch, rollbackSelected, run as runGit, showCommit, showHistory, showPush, startRepository, stash, update, useGit } from "./git";
import { isMac } from "./host/platform";
import type { Key } from "./i18n";
import { combination } from "./keys";
import { build, runSelected, stopCurrent } from "./running";
import { type BottomPanel, get, type LeftPanel, report, set, type Tab } from "./state";
import { goToTest } from "./testing";
import type { EditorView } from "@codemirror/view";

export interface Action {
  id: string;
  title: Key;
  /** Physical keys, such as `Mod+Shift+F`. `Mod` is Cmd on a Mac and Ctrl elsewhere. Others can follow after a space. */
  mac?: string;
  other?: string;
  /** Whether the keys are for this now, and not for what has the focus. */
  when?: () => boolean;
  run: () => unknown;
}

const inCode = (act: (tab: Tab, view: EditorView, offset: number) => Promise<void>) => () => {
  const [tab, view] = [activeTab(), editor()];
  if (tab && view) return act(tab, view, view.state.selection.main.head);
};

/** Writes code. The keys only count in the editor, where they mean the same as in IDEA. */
const writing = (id: string, title: Key, mac: string, other: string, act: (tab: Tab, view: EditorView) => Promise<void>): Action =>
  ({ id, title, mac, other, when: inEditor, run: inCode((tab, view) => act(tab, view)) });

const toggleLeft = (panel: LeftPanel) => () => set((s) => ({ left: s.left === panel ? null : panel }));
export const toggleBottom = (panel: BottomPanel) => () => set((s) => ({ bottom: s.bottom === panel ? null : panel }));

export async function showTerminal(): Promise<void> {
  const { project, terminals, bottom } = get();
  if (bottom === "terminal") set({ bottom: null });
  else if (terminals.length > 0) set({ bottom: "terminal" });
  else if (project) await newTerminal(project.root);
}

const inFile = (act: (path: string) => unknown) => () => {
  const tab = activeTab();
  if (tab && !tab.libraryType) return act(tab.path);
};

const inRepository = (act: (root: string) => unknown) => () => {
  const repo = currentRepository();
  if (repo) return act(repo.root);
  if (useGit.getState().state) set({ left: "commit" });
};

/** In the list of changes, whole files are meant. */
const rollBack = () => (document.activeElement?.closest(".commit") ? rollbackSelected() : rollbackHere());

export const actions: Action[] = [
  { id: "search", title: "actions.searchEverywhere", run: () => set({ dialog: { kind: "search", scope: "all" } }) },
  { id: "class", title: "actions.goClass", mac: "Mod+O", other: "Mod+N", run: () => set({ dialog: { kind: "search", scope: "types" } }) },
  { id: "file", title: "actions.goFile", mac: "Mod+Shift+O", other: "Mod+Shift+N", run: () => set({ dialog: { kind: "search", scope: "files" } }) },
  { id: "symbol", title: "actions.goSymbol", mac: "Mod+Alt+O", other: "Mod+Alt+Shift+N", run: () => set({ dialog: { kind: "search", scope: "members" } }) },
  { id: "actions", title: "search.actions", mac: "Mod+Shift+A", other: "Mod+Shift+A", run: () => set({ dialog: { kind: "search", scope: "actions" } }) },
  { id: "find", title: "actions.findInFiles", mac: "Mod+Shift+F", other: "Mod+Shift+F", run: () => set((s) => ({ bottom: "find", find: { ...s.find, usagesOf: null } })) },
  { id: "recent", title: "actions.recentFiles", mac: "Mod+E", other: "Mod+E", run: () => set({ dialog: { kind: "recentFiles" } }) },
  { id: "structure", title: "actions.structure", mac: "Mod+F12", other: "Mod+F12", run: () => set({ dialog: { kind: "structure" } }) },
  { id: "definition", title: "actions.definition", mac: "Mod+B", other: "Mod+B", run: inCode(goToDefinition) },
  { id: "implementations", title: "actions.implementations", mac: "Mod+Alt+B", other: "Mod+Alt+B", run: inCode(goToImplementations) },
  { id: "usages", title: "actions.usages", mac: "Alt+F7", other: "Alt+F7", run: inCode(findUsages) },
  { id: "rename", title: "actions.rename", mac: "Shift+F6", other: "Shift+F6", when: () => !document.activeElement?.closest(".tree"), run: inCode(startRename) },
  writing("showActions", "actions.showActions", "Alt+Enter", "Alt+Enter", showActions),
  writing("generate", "actions.generate", "Mod+N", "Alt+Insert", generate()),
  writing("override", "actions.override", "Ctrl+O", "Mod+O", generate("override")),
  writing("implement", "actions.implement", "Ctrl+I", "Mod+I", generate("implement")),
  writing("reformat", "actions.reformat", "Mod+Alt+L", "Mod+Alt+L", reformat),
  writing("optimizeImports", "actions.optimizeImports", "Ctrl+Alt+O", "Mod+Alt+O", optimizeImports),
  writing("extractVariable", "actions.extractVariable", "Mod+Alt+V", "Mod+Alt+V", extract("variable")),
  writing("extractConstant", "actions.extractConstant", "Mod+Alt+C", "Mod+Alt+C", extract("constant")),
  writing("extractField", "actions.extractField", "Mod+Alt+F", "Mod+Alt+F", extract("field")),
  writing("extractMethod", "actions.extractMethod", "Mod+Alt+M", "Mod+Alt+M", extract("method")),
  writing("inline", "actions.inline", "Mod+Alt+N", "Mod+Alt+N", inline),
  writing("surround", "actions.surround", "Mod+Alt+T", "Mod+Alt+T", surround),
  writing("refactorThis", "actions.refactorThis", "Ctrl+T", "Mod+Alt+Shift+T", refactorThis),
  { id: "back", title: "actions.back", mac: "Mod+BracketLeft", other: "Mod+Alt+ArrowLeft", run: () => go(-1) },
  { id: "forward", title: "actions.forward", mac: "Mod+BracketRight", other: "Mod+Alt+ArrowRight", run: () => go(1) },
  { id: "save", title: "actions.save", mac: "Mod+S", other: "Mod+S", run: saveAll },
  {
    id: "close", title: "actions.closeTab", mac: "Mod+W", other: "Mod+F4",
    run: () => {
      const { active } = get();
      if (active) return close(active);
    },
  },
  { id: "build", title: "actions.build", mac: "Mod+F9", other: "Mod+F9", run: build },
  { id: "run", title: "actions.run", mac: "Ctrl+R", other: "Shift+F10", run: () => runSelected() },
  { id: "debug", title: "title.debug", mac: "Ctrl+D", other: "Shift+F9", run: () => runSelected(true) },
  { id: "runHere", title: "actions.runHere", mac: "Ctrl+Shift+R", other: "Mod+Shift+F10", run: inCode((tab, view, offset) => runHere(tab, view, offset, false)) },
  { id: "debugHere", title: "actions.debugHere", mac: "Ctrl+Shift+D", run: inCode((tab, view, offset) => runHere(tab, view, offset, true)) },
  { id: "test", title: "actions.test", mac: "Mod+Shift+T", other: "Mod+Shift+T", run: inFile(goToTest) },
  { id: "stop", title: "actions.stop", mac: "Mod+F2", other: "Mod+F2", run: stopCurrent },
  { id: "attach", title: "attach.title", mac: "Ctrl+Alt+F5", other: "Mod+Alt+F5", run: () => set({ dialog: { kind: "attach" } }) },
  { id: "resume", title: "debug.resume", mac: "Mod+Alt+R", other: "F9", run: resume },
  { id: "pause", title: "debug.pause", run: pause },
  { id: "stepOver", title: "debug.over", mac: "F8", other: "F8", run: step("over") },
  { id: "stepInto", title: "debug.into", mac: "F7", other: "F7", run: () => (activeTab()?.comparison ? nextDifference(1) : step("into")()) },
  { id: "forceInto", title: "debug.forceInto", mac: "Alt+Shift+F7", other: "Alt+Shift+F7", run: step("forceInto") },
  { id: "stepOut", title: "debug.out", mac: "Shift+F8", other: "Shift+F8", run: step("out") },
  { id: "runToCursor", title: "debug.runToCursor", mac: "Alt+F9", other: "Alt+F9", run: runToCursor },
  { id: "popFrame", title: "debug.popFrame", run: popFrame },
  { id: "swap", title: "debug.swap", run: () => swapCode() },
  { id: "evaluate", title: "debug.evaluate", mac: "Alt+F8", other: "Alt+F8", run: askAbout },
  { id: "toggleBreakpoint", title: "debug.toggleBreakpoint", mac: "Mod+F8", other: "Mod+F8", run: () => toggleBreakpoint() },
  { id: "breakpoints", title: "debug.breakpoints", mac: "Mod+Shift+F8", other: "Mod+Shift+F8", run: () => set({ dialog: { kind: "breakpoints", id: null } }) },
  { id: "update", title: "git.updateProject", mac: "Mod+T", other: "Mod+T", run: inRepository(update) },
  { id: "commit", title: "git.commitDots", mac: "Mod+K", other: "Mod+K", run: showCommit },
  { id: "push", title: "git.pushDots", mac: "Mod+Shift+K", other: "Mod+Shift+K", run: inRepository(showPush) },
  { id: "rollback", title: "git.rollback", mac: "Mod+Alt+Z", other: "Mod+Alt+Z", run: rollBack },
  { id: "fetch", title: "git.fetch", run: inRepository((root) => runGit(root, { kind: "fetch" })) },
  { id: "newBranch", title: "git.newBranchDots", run: inRepository((root) => newBranch(root)) },
  { id: "stash", title: "git.stashAllChanges", run: inRepository((root) => stash(root, [])) },
  { id: "compare", title: "diff.withCommitted", run: inFile(compareActive) },
  { id: "history", title: "git.history", run: inFile(showHistory) },
  { id: "blame", title: "git.blame", run: toggleBlame },
  { id: "nextChange", title: "diff.next", mac: "Ctrl+Alt+Shift+ArrowDown", other: "Mod+Alt+Shift+ArrowDown", run: () => nextDifference(1) },
  { id: "previousChange", title: "diff.previous", mac: "Ctrl+Alt+Shift+ArrowUp Shift+F7", other: "Mod+Alt+Shift+ArrowUp Shift+F7", run: () => nextDifference(-1) },
  { id: "init", title: "git.init", run: () => (currentRepository() ? undefined : startRepository()) },
  { id: "clone", title: "git.cloneDots", run: () => set({ dialog: { kind: "clone" } }) },
  { id: "project", title: "actions.toggleProject", mac: "Mod+1", other: "Alt+1", run: toggleLeft("project") },
  { id: "commitPanel", title: "actions.toggleCommit", mac: "Mod+0", other: "Alt+0", run: toggleLeft("commit") },
  { id: "outline", title: "actions.toggleStructure", mac: "Mod+7", other: "Alt+7", run: toggleLeft("structure") },
  { id: "runPanel", title: "actions.toggleRun", mac: "Mod+4", other: "Alt+4", run: toggleBottom("run") },
  { id: "debugPanel", title: "actions.toggleDebug", mac: "Mod+5", other: "Alt+5", run: toggleBottom("debug") },
  { id: "problems", title: "actions.toggleProblems", mac: "Mod+6", other: "Alt+6", run: toggleBottom("problems") },
  { id: "terminal", title: "actions.terminal", mac: "Alt+F12", other: "Alt+F12", run: showTerminal },
  { id: "gitPanel", title: "actions.toggleGit", mac: "Mod+9", other: "Alt+9", run: toggleBottom("git") },
  { id: "maven", title: "actions.toggleMaven", run: () => set((s) => ({ maven: !s.maven })) },
  { id: "settings", title: "actions.settings", mac: "Mod+Comma", other: "Mod+Alt+S", run: () => set({ dialog: { kind: "settings" } }) },
];

const keysOf = (action: Action) => (isMac ? action.mac : action.other)?.split(" ") ?? [];

const symbols: Record<string, string> = {
  Mod: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧", BracketLeft: "[", BracketRight: "]", Comma: ",", ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓",
};

/** IDEA shows these on a Mac only. */
const macSymbols: Record<string, string> = { Enter: "⏎", Insert: "Ins" };

export function shortcut(id: string): string {
  if (id === "search") return isMac ? "⇧⇧" : "Shift Shift";
  const action = actions.find((a) => a.id === id);
  const [keys] = action ? keysOf(action) : [];
  if (!keys) return "";
  // A Mac shows ⌃⌥⇧⌘ in this order, whatever order they are written in.
  const order = (isMac ? ["Ctrl", "Alt", "Shift", "Mod"] : ["Mod", "Ctrl", "Alt", "Shift"]) as string[];
  const rank = (part: string) => (order.includes(part) ? order.indexOf(part) : order.length);
  const parts = keys.split("+").sort((a, b) => rank(a) - rank(b));
  if (isMac) return parts.map((p) => macSymbols[p] ?? symbols[p] ?? p).join("");
  return parts.map((p) => (p === "Mod" ? "Ctrl" : p.length > 1 && !/^(Alt|Shift|F\d+)$/.test(p) ? (symbols[p] ?? p) : p)).join("+");
}

export function perform(action: Action): void {
  Promise.resolve(action.run()).catch(report);
}

/** Listens for shortcuts before the editor or a terminal sees them. */
export function startShortcuts(): void {
  let lastShift = 0;
  window.addEventListener(
    "keydown",
    (e) => {
      if (e.key !== "Shift") lastShift = 0;
      if (!get().project || e.isComposing) return;
      const pressed = combination(e);
      const action = actions.find((a) => keysOf(a).includes(pressed) && (a.when?.() ?? true));
      // In a terminal, Ctrl belongs to the program that runs there.
      const inTerminal = e.target instanceof Element && e.target.closest(".console") !== null;
      if (!action || (inTerminal && !isMac && e.ctrlKey && !e.shiftKey && !/F\d+$/.test(e.code))) return;
      e.preventDefault();
      e.stopPropagation();
      perform(action);
    },
    true,
  );
  window.addEventListener(
    "keyup",
    (e) => {
      if (e.key !== "Shift" || !get().project) return;
      const now = performance.now();
      if (now - lastShift < 320) {
        lastShift = 0;
        set({ dialog: { kind: "search", scope: "all" } });
      } else lastShift = now;
    },
    true,
  );
  window.addEventListener("mousedown", () => (lastShift = 0), true);
}
