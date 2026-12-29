// Everything that has a shortcut. The keys are those of IntelliJ IDEA.

import { compactMode, inWorkbench, layout, useCompanion } from "./companion";
import { extract, generate, inEditor, inline, optimizeImports, refactorThis, reformat, showActions, surround } from "./coding";
import { focusTerminal, terminalCompanion } from "./consoles";
import { currentLocation, shareLocation, startActivity, useActivity } from "./activity";
import { toggleBlame } from "./editor/blame";
import { compareActive, nextDifference, rollbackHere } from "./editor/changes";
import { activate, activeTab, close, editor, go, reveal, saveAll } from "./editor/documents";
import { describe, findUsages, goToDefinition, goToImplementations, goToSuper, peek } from "./editor/java";
import { blockEdge, completeStatement, extendSelection, joinLines, moveStatement, selectAllOccurrences, shrinkSelection, sortLines, startLineBefore, toggleCase, unselectOccurrence } from "./editor/moves";
import { nextMarked } from "./editor/occurrences";
import { showParameters } from "./editor/parameters";
import { runHere } from "./editor/runButtons";
import { goToTable, sourceIn } from "./editor/sql";
import { nextProblem, showDocumentation } from "./editor/tips";
import { showCalls, showTypes } from "./hierarchy";
import { findUnused, startRename, startRevision, undoLastChange } from "./refactoring";
import { pause, popFrame, resume, runToCursor, step, swapCode, toggleBreakpoint } from "./debugging";
import { askAbout } from "./editor/ask";
import { currentRepository, newBranch, rollbackSelected, run as runGit, showCommit, showHistory, showPush, startRepository, stash, update, useGit } from "./git";
import { isMac } from "./host/platform";
import { call, inDesktopApp } from "./host/api";
import { chooseProject } from "./sync";
import { type Key, t } from "./i18n";
import { combination, DoubleModifier, inputMethodKey, terminalShortcut, watchModifiers } from "./keys";
import { previewable, previewMapper } from "./mappers";
import { build, runSelected, stopCurrent } from "./running";
import { submit } from "./sheets";
import { type Keys, keysOf, setStandardKeys, shortcut } from "./shortcuts";
import { isSql, runSql, runsOf, stopSql, type Wanted } from "./sqlRuns";
import { type BottomPanel, type Dialog, get, type LeftPanel, report, type RightPanel, set, type Tab } from "./state";
import { closeTool, enabled, openTool } from "./tools";
import { openSpring, showSpringHere } from "./spring";
import { goToTest } from "./testing";
import { cursorMatchingBracket, insertBlankLine, toggleBlockComment } from "@codemirror/commands";
import { foldAll, foldCode, unfoldAll, unfoldCode } from "@codemirror/language";
import { selectNextOccurrence } from "@codemirror/search";
import type { Command, EditorView } from "@codemirror/view";

export interface Action extends Keys {
  id: string;
  title: Key;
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

/** Changes the text or the selection at once, without asking the host. */
const typing = (id: string, title: Key, mac: string | undefined, other: string | undefined, command: Command): Action => ({
  id, title, mac, other, when: inEditor,
  run: () => {
    const view = editor();
    if (view) command(view);
  },
});

/** Capture the destination before the picker covers both editors. Hover alone
 * must never take keyboard focus or change the selection on cancellation. */
export function openSearch(scope: Extract<Dialog, { kind: "search" }>["scope"]) {
  const { split, dialog } = get();
  let pane = scope !== "run" && dialog?.kind === "search" ? dialog.pane : undefined;
  if (split && scope === "all" && !pane) {
    const hovered = document.querySelector(".editor-pane:hover");
    pane = hovered ? (hovered.classList.contains("secondary") ? "second" : "first") : split.focus;
  }
  set({ dialog: { kind: "search", scope, pane } });
}

/** `12` or `12:5`, both counted from 1. */
const goToLine = () => {
  if (!editor()) return;
  const { cursor } = get();
  const done = (value: string) => {
    const [, line, column] = /^\s*(\d+)(?:\s*[:,\s]\s*(\d+))?\s*$/.exec(value) ?? [];
    if (line) reveal({ line: Math.max(0, Number(line) - 1), column: Math.max(0, Number(column ?? 1) - 1), endColumn: 0 });
  };
  set({ dialog: { kind: "prompt", title: t("actions.goToLine"), value: `${cursor.line}:${cursor.column}`, done } });
};

/** The tab to the left or right, round and round. */
const turnTab = (step: 1 | -1) => () => {
  const { tabs, active } = get();
  const next = tabs[(tabs.findIndex((tab) => tab.id === active) + step + tabs.length) % tabs.length];
  if (next) activate(next.id);
};

export const toggleLeft = (panel: LeftPanel) => () => set((s) => ({ left: s.left === panel ? null : panel }));
export const toggleRight = (panel: RightPanel) => () => set((s) => ({ right: s.right === panel ? null : panel }));
export const toggleBottom = (panel: BottomPanel) => () => set((s) => ({ bottom: s.bottom === panel ? null : panel }));

const inFile = (act: (path: string) => unknown) => () => {
  const tab = activeTab();
  if (tab && !tab.libraryType && !tab.table) return act(tab.path);
};

const inRepository = (act: (root: string) => unknown) => () => {
  const repo = currentRepository();
  if (repo) return act(repo.root);
  if (useGit.getState().state) set({ left: "commit" });
};

/** Runs statements of the file one is in, if it has any. */
const sql = (wanted: Wanted) => inCode(async (tab, view) => {
  if (isSql(tab)) await runSql(tab, sourceIn(view.state), wanted);
});

/** Rows have keys of their own. */
const inGrid = () => document.activeElement?.closest(".grid") != null;

const definition = (tab: Tab, view: EditorView, offset: number) => (isSql(tab) ? goToTable : goToDefinition)(tab, view, offset);

/** What was changed in the rows of a table goes into the database. Everything else is a file. */
function save(): Promise<unknown> {
  const tab = activeTab();
  return tab?.table ? submit(tab.id) : saveAll();
}

function stop(): unknown {
  const tab = activeTab();
  return tab && isSql(tab) && runsOf(tab.path).running ? stopSql(tab.path) : stopCurrent();
}

/** In the list of changes, whole files are meant. */
const rollBack = () => (document.activeElement?.closest(".commit") ? rollbackSelected() : rollbackHere());

export const actions: Action[] = [
  ...(inDesktopApp ? [
    { id: "newWindow", title: "app.newWindow", run: () => call("window.new", {}) },
    { id: "openProject", title: "app.openWindow", run: () => chooseProject(t("app.choose")) },
  ] satisfies Action[] : []),
  { id: "localHistory", title: "history.name", run: () => set({ dialog: { kind: "history" } }) },
  { id: "search", title: "actions.searchEverywhere", mac: "DoubleShift", other: "DoubleShift", run: () => openSearch("all") },
  { id: "runAnything", title: "runAnything.title", mac: "DoubleCtrl", other: "DoubleCtrl", run: () => openSearch("run") },
  { id: "class", title: "actions.goClass", mac: "Mod+O", other: "Mod+N", run: () => openSearch("types") },
  { id: "file", title: "actions.goFile", mac: "Mod+Shift+O", other: "Mod+Shift+N", run: () => openSearch("files") },
  { id: "symbol", title: "actions.goSymbol", mac: "Mod+Alt+O", other: "Mod+Alt+Shift+N", run: () => openSearch("members") },
  { id: "actions", title: "search.actions", mac: "Mod+Shift+A", other: "Mod+Shift+A", run: () => openSearch("actions") },
  { id: "find", title: "actions.findInFiles", mac: "Mod+Shift+F", other: "Mod+Shift+F", run: () => set((s) => ({ bottom: "find", find: { ...s.find, usagesOf: null } })) },
  { id: "recent", title: "actions.recentFiles", mac: "Mod+E", other: "Mod+E", run: () => set({ dialog: { kind: "recentFiles" } }) },
  { id: "structure", title: "actions.structure", mac: "Mod+F12", other: "Mod+F12", run: () => set({ dialog: { kind: "structure" } }) },
  { id: "definition", title: "actions.definition", mac: "Mod+B", other: "Mod+B", when: () => !inGrid(), run: inCode(definition) },
  { id: "implementations", title: "actions.implementations", mac: "Mod+Alt+B", other: "Mod+Alt+B", run: inCode(goToImplementations) },
  { id: "superMethod", title: "actions.superMethod", mac: "Mod+U", other: "Mod+U", when: inEditor, run: inCode(goToSuper) },
  { id: "quickDefinition", title: "actions.quickDefinition", mac: "Alt+Space Mod+Y", other: "Mod+Shift+I", when: inEditor, run: inCode(peek(false)) },
  { id: "quickImplementations", title: "actions.quickImplementations", mac: "Mod+Alt+Y", other: "Mod+Alt+Shift+I", when: inEditor, run: inCode(peek(true)) },
  { id: "documentation", title: "actions.documentation", mac: "F1 Ctrl+J", other: "Mod+Q", when: inEditor, run: inCode((tab, view) => showDocumentation(tab, view, describe)) },
  { id: "parameters", title: "actions.parameters", mac: "Mod+P", other: "Mod+P", when: inEditor, run: inCode(showParameters) },
  { id: "typeHierarchy", title: "actions.typeHierarchy", mac: "Ctrl+H", other: "Mod+H", when: inEditor, run: inCode(showTypes) },
  { id: "callHierarchy", title: "actions.callHierarchy", mac: "Ctrl+Alt+H", other: "Mod+Alt+H", when: inEditor, run: inCode(showCalls) },
  { id: "nextProblem", title: "actions.nextProblem", mac: "F2", other: "F2", when: inEditor, run: inCode(async (_, view) => nextProblem(view, 1, shortcut("showActions"))) },
  { id: "previousProblem", title: "actions.previousProblem", mac: "Shift+F2", other: "Shift+F2", when: inEditor, run: inCode(async (_, view) => nextProblem(view, -1, shortcut("showActions"))) },
  typing("nextUsage", "actions.nextUsage", "Ctrl+Alt+ArrowDown", "Mod+Alt+ArrowDown", nextMarked(1)),
  typing("previousUsage", "actions.previousUsage", "Ctrl+Alt+ArrowUp", "Mod+Alt+ArrowUp", nextMarked(-1)),
  { id: "usages", title: "actions.usages", mac: "Alt+F7", other: "Alt+F7", run: inCode(findUsages) },
  { id: "rename", title: "actions.rename", mac: "Shift+F6", other: "Shift+F6", when: () => !document.activeElement?.closest(".tree"), run: inCode(startRename) },
  writing("changeSignature", "actions.changeSignature", "Mod+F6", "Mod+F6", startRevision("signature")),
  writing("moveClass", "actions.moveClass", "F6", "F6", startRevision("move")),
  writing("safeDelete", "actions.safeDelete", "Mod+Delete", "Alt+Delete", startRevision("delete")),
  { id: "unused", title: "actions.unused", run: () => findUnused(null) },
  { id: "undoChange", title: "actions.undoChange", run: undoLastChange },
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
  typing("completeStatement", "actions.completeStatement", "Mod+Shift+Enter", "Mod+Shift+Enter", completeStatement),
  typing("extendSelection", "actions.extendSelection", "Alt+ArrowUp", "Mod+W", extendSelection),
  typing("shrinkSelection", "actions.shrinkSelection", "Alt+ArrowDown", "Mod+Shift+W", shrinkSelection),
  typing("nextOccurrence", "actions.nextOccurrence", "Ctrl+G", "Alt+J", selectNextOccurrence),
  typing("unselectOccurrence", "actions.unselectOccurrence", "Ctrl+Shift+G", "Alt+Shift+J", unselectOccurrence),
  typing("allOccurrences", "actions.allOccurrences", "Mod+Ctrl+G", "Mod+Alt+Shift+J", selectAllOccurrences),
  typing("moveStatementUp", "actions.moveStatementUp", "Mod+Shift+ArrowUp", "Mod+Shift+ArrowUp", moveStatement(-1)),
  typing("moveStatementDown", "actions.moveStatementDown", "Mod+Shift+ArrowDown", "Mod+Shift+ArrowDown", moveStatement(1)),
  typing("joinLines", "actions.joinLines", "Ctrl+Shift+J", "Mod+Shift+J", joinLines),
  typing("sortLines", "actions.sortLines", undefined, undefined, sortLines),
  typing("newLine", "actions.newLine", "Shift+Enter", "Shift+Enter", insertBlankLine),
  typing("newLineBefore", "actions.newLineBefore", "Mod+Alt+Enter", "Mod+Alt+Enter", startLineBefore),
  typing("toggleCase", "actions.toggleCase", "Mod+Shift+U", "Mod+Shift+U", toggleCase),
  typing("blockComment", "actions.blockComment", "Mod+Alt+Slash", "Mod+Shift+Slash", toggleBlockComment),
  typing("matchingBrace", "actions.matchingBrace", "Ctrl+M", "Mod+Shift+M", cursorMatchingBracket),
  typing("blockStart", "actions.blockStart", "Mod+Alt+BracketLeft", "Mod+BracketLeft", blockEdge(-1)),
  typing("blockEnd", "actions.blockEnd", "Mod+Alt+BracketRight", "Mod+BracketRight", blockEdge(1)),
  typing("fold", "actions.fold", "Mod+Minus", "Mod+Minus", foldCode),
  typing("unfold", "actions.unfold", "Mod+Equal", "Mod+Equal", unfoldCode),
  typing("foldAll", "actions.foldAll", "Mod+Shift+Minus", "Mod+Shift+Minus", foldAll),
  typing("unfoldAll", "actions.unfoldAll", "Mod+Shift+Equal", "Mod+Shift+Equal", unfoldAll),
  { id: "goToLine", title: "actions.goToLine", mac: "Mod+L", other: "Mod+G", when: () => get().dialog === null, run: goToLine },
  { id: "nextTab", title: "actions.nextTab", mac: "Mod+Shift+BracketRight", other: "Alt+ArrowRight", run: turnTab(1) },
  { id: "previousTab", title: "actions.previousTab", mac: "Mod+Shift+BracketLeft", other: "Alt+ArrowLeft", run: turnTab(-1) },
  { id: "back", title: "actions.back", mac: "Mod+BracketLeft", other: "Mod+Alt+ArrowLeft", run: () => go(-1) },
  { id: "forward", title: "actions.forward", mac: "Mod+BracketRight", other: "Mod+Alt+ArrowRight", run: () => go(1) },
  { id: "save", title: "actions.save", mac: "Mod+S", other: "Mod+S", run: save },
  {
    id: "close", title: "actions.closeTab", mac: "Mod+W", other: "Mod+F4",
    run: () => {
      const { active, tool } = get();
      if (tool) return closeTool(tool);
      if (active) return close(active);
    },
  },
  { id: "build", title: "actions.build", mac: "Mod+F9", other: "Mod+F9", run: build },
  { id: "run", title: "actions.run", mac: "Ctrl+R", other: "Shift+F10", run: () => runSelected() },
  { id: "debug", title: "title.debug", mac: "Ctrl+D", other: "Shift+F9", run: () => runSelected(true) },
  { id: "runHere", title: "actions.runHere", mac: "Ctrl+Shift+R", other: "Mod+Shift+F10", run: inCode((tab, view, offset) => runHere(tab, view, offset, false)) },
  { id: "debugHere", title: "actions.debugHere", mac: "Ctrl+Shift+D", run: inCode((tab, view, offset) => runHere(tab, view, offset, true)) },
  { id: "test", title: "actions.test", mac: "Mod+Shift+T", other: "Mod+Shift+T", run: inFile(goToTest) },
  { id: "stop", title: "actions.stop", mac: "Mod+F2", other: "Mod+F2", run: stop },
  { id: "mapperPreview", title: "mapper.preview", mac: "Mod+Enter", other: "Mod+Enter", when: () => inEditor() && previewable(), run: previewMapper },
  { id: "runSql", title: "sql.run", mac: "Mod+Enter", other: "Mod+Enter", when: () => inEditor() && isSql(activeTab()), run: sql("here") },
  { id: "runAllSql", title: "sql.runAll", run: sql("all") },
  { id: "explainSql", title: "sql.explain", run: sql("explain") },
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
  { id: "rollback", title: "git.rollback", mac: "Mod+Alt+Z", other: "Mod+Alt+Z", when: () => !inGrid(), run: rollBack },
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
  { id: "terminal", title: "actions.terminal", mac: "Alt+F12", other: "Alt+F12", run: () => focusTerminal("shortcut") },
  { id: "terminalCompanion", title: "companion.terminal", run: terminalCompanion },
  { id: "services", title: "panel.services", run: toggleBottom("services") },
  { id: "hierarchy", title: "actions.toggleHierarchy", mac: "Mod+8", other: "Alt+8", run: toggleBottom("hierarchy") },
  { id: "gitPanel", title: "actions.toggleGit", mac: "Mod+9", other: "Alt+9", run: toggleBottom("git") },
  { id: "spring", title: "tools.spring", when: () => enabled("spring"), run: () => openTool("spring") },
  { id: "httpClient", title: "spring.http", when: () => enabled("spring"), run: () => openSpring({ page: "http" }) },
  { id: "springHere", title: "spring.here", when: () => enabled("spring") && inEditor(), run: inCode(showSpringHere) },
  { id: "graph", title: "tools.graph", mac: "Mod+Alt+Shift+U", other: "Mod+Alt+Shift+U", when: () => enabled("graph"), run: () => openTool("graph") },
  { id: "database", title: "tools.database", when: () => enabled("database"), run: toggleRight("database") },
  { id: "deployment", title: "tools.deployment", when: () => enabled("deployment"), run: () => openTool("deployment") },
  { id: "activity", title: "tools.activity", when: () => enabled("activity"), run: toggleRight("activity") },
  { id: "codex", title: "activity.startCodex", when: () => enabled("activity") && !useActivity.getState().current, run: () => startActivity("codex") },
  { id: "claude", title: "activity.startClaude", when: () => enabled("activity") && !useActivity.getState().current, run: () => startActivity("claude") },
  { id: "shareLocation", title: "activity.share", when: () => {
    const state = useActivity.getState().current;
    return !!(state?.running && state.terminal && currentLocation());
  }, run: () => shareLocation() },
  { id: "plugins", title: "plugins.title", run: () => set({ dialog: { kind: "settings", section: "plugins" } }) },
  { id: "packages", title: "packages.title", mac: "Mod+Semicolon", other: "Mod+Alt+Shift+S", run: () => set({ dialog: { kind: "packages" } }) },
  { id: "maven", title: "actions.toggleMaven", run: toggleRight("maven") },
  { id: "break", title: "waiting.break", run: () => set({ dialog: { kind: "break" } }) },
  { id: "settings", title: "actions.settings", mac: "Mod+Comma", other: "Mod+Alt+S", run: () => set({ dialog: { kind: "settings" } }) },
];

setStandardKeys(actions);

const pickerActions = new Set(["search", "runAnything", "actions", "class", "file", "symbol"]);
const companionDialogs = new Set([...pickerActions, "recent", "structure", "settings", "plugins", "packages"]);

export function perform(action: Action): void {
  // Find Action also offers commands targeting hidden IDE panels. Don't run
  // those behind the companion, or switch layouts merely to open a picker.
  if (compactMode(useCompanion.getState().mode) && !companionDialogs.has(action.id) &&
      !["terminal", "terminalCompanion", "runPanel", "run", "stop"].includes(action.id)) {
    void inWorkbench(action.run).catch(report);
    return;
  }
  Promise.resolve(action.run()).catch(report);
}

/** Listens for shortcuts before the editor or a terminal sees them. */
export function startShortcuts(): void {
  const taps = new DoubleModifier();
  watchModifiers(taps);
  // Build once per keymap, not once per keystroke. Several editor actions
  // can share a binding and need their focus conditions checked at dispatch.
  const bindings = new Map<string, Action[]>();
  let keymap: Record<string, string> | undefined;
  const handle = (e: KeyboardEvent) => {
    const mode = useCompanion.getState().mode;
    const { project, dialog, settings } = get();
    if (!project || e.defaultPrevented || inputMethodKey(e) || (dialog && dialog.kind !== "search")) {
      taps.reset();
      return;
    }
    const target = e.target instanceof Element ? e.target : undefined;
    const terminal = target?.closest(".terminal-panel");
    const desktop = mode === "side" || mode === "local";
    if (desktop && !dialog) {
      const menu = document.querySelector(".menu");
      if (e.type === "keydown" && e.key === "Escape" && !e.repeat && !target?.closest(".sc-console") && !menu) {
        taps.reset();
        e.preventDefault();
        void layout("wide");
        return;
      }
      // A mirrored tab has its own project window. Never search or execute
      // against the primary project on its behalf. The narrow strip also
      // leaves double taps alone unless the user is actually typing in it.
      if (menu || (mode === "side" && !terminal) || document.querySelector(".companion[data-mirrored]")) {
        taps.reset();
        return;
      }
    }
    const double = taps.read(e);
    if (!double && (e.type === "keyup" || /^(Control|Meta|Shift|Alt)/.test(e.code))) return;
    if (settings.keymap !== keymap) {
      bindings.clear();
      keymap = settings.keymap;
      for (const action of actions) {
        for (const key of keysOf(action.id)) {
          const group = bindings.get(key);
          if (group) group.push(action);
          else bindings.set(key, [action]);
        }
      }
    }
    const pressed = double ?? combination(e);
    const action = bindings.get(pressed)?.find((a) => a.when?.() ?? true);
    if (!action) return;
    // Keep the program console's existing Ctrl shortcuts on Windows.
    if (!terminal && !isMac && target?.closest(".console") && e.ctrlKey && !e.shiftKey && !/F\d+$/.test(e.code)) return;
    if (desktop && !companionDialogs.has(action.id)) return;
    if (!dialog && (terminal || mode === "terminal") && !terminalShortcut(action.id, pressed)) return;
    if (dialog && !pickerActions.has(action.id)) return;
    if (e.repeat && ["terminal", "terminalCompanion", "search", "runAnything"].includes(action.id)) return;
    e.preventDefault();
    e.stopPropagation();
    perform(action);
  };
  window.addEventListener("keydown", handle, true);
  window.addEventListener("keyup", handle, true);
}
