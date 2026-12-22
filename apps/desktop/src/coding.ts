// Code that the IDE writes: quick fixes, generated members, extracted and
// inlined code, formatting. The host works out the edits; here they go into
// the editor like typing, so that the undo key takes them back.

import { isolateHistory } from "@codemirror/commands";
import { EditorSelection, type Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { CodeAction } from "./bindings/CodeAction";
import type { CodeChange } from "./bindings/CodeChange";
import type { Extracted } from "./bindings/Extracted";
import type { Generated } from "./bindings/Generated";
import type { Selection } from "./bindings/Selection";
import type { Surrounding } from "./bindings/Surrounding";
import { activeTab, editor, open, saveAll } from "./editor/documents";
import { holdKeys } from "./editor/hold";
import { emphasize } from "./editor/emphasis";
import { call } from "./host/api";
import { extensionOf } from "./host/platform";
import { t } from "./i18n";
import { optionsFor } from "./components/Members";
import { applyEdits } from "./patch";
import { findUnused, startRename, startRevision } from "./refactoring";
import { isSql, kindOf } from "./sqlRuns";
import { ask, get, type Pick, projectId, set, type Tab, toast } from "./state";

type Act = (tab: Tab, view: EditorView) => Promise<void>;

/** Only Java files of the project are understood well enough. */
const isCode = (tab: Tab) => !tab.readOnly && !tab.libraryType && extensionOf(tab.path) === "java" && (!tab.comparison || tab.comparison.right.kind === "file");

/** Code the host can change: the file in the editor and the selection in it. */
function selectionOf(tab: Tab, view: EditorView): Selection & { project: number } {
  const { from, to } = view.state.selection.main;
  return { project: projectId(), path: tab.path, text: view.state.doc.toString(), from, to };
}

/** Says why there is nothing to do instead of doing nothing. */
const onlyCode = (act: Act): Act => async (tab, view) => {
  if (!isCode(tab)) return toast(t(tab.readOnly || tab.libraryType ? "code.readOnly" : "code.onlyJava"));
  // What is typed meanwhile goes into the changed code.
  await holdKeys(() => act(tab, view));
};

/** Where a list beside the cursor goes. */
function below(view: EditorView): { x: number; y: number } {
  const at = view.coordsAtPos(view.state.selection.main.head);
  return at ? { x: at.left, y: at.bottom + 3 } : { x: innerWidth / 2 - 200, y: innerHeight / 4 };
}

function pick(view: EditorView, items: Pick[], more: { title?: string; base?: { path: string; text: string }; onClose?: () => void } = {}): void {
  set({ dialog: { kind: "pick", ...below(view), items, ...more } });
}

// ---- applying ----------------------------------------------------------------

function dispatch(view: EditorView, change: CodeChange): void {
  const { length } = view.state.doc;
  // The edits were made for this text. Ends beyond it mean it has changed.
  if (change.edits.some((edit) => edit.to > length || edit.from > edit.to)) throw new Error(t("code.changed"));
  const after = length + change.edits.reduce((sum, edit) => sum + edit.text.length - (edit.to - edit.from), 0);
  const marks = change.select.filter(([from, to]) => from <= to && to <= after);
  // New code far away comes to the middle; close by, the view moves as little as it can.
  const first = marks[0]?.[0];
  const isNear = (at: number) => view.visibleRanges.some((range) => at >= range.from && at <= range.to);
  const target = change.edits.find((edit) => edit.text.includes("\n"))?.from ?? change.edits[0]?.from ?? 0;
  view.dispatch({
    changes: change.edits.map((edit) => ({ from: edit.from, to: edit.to, insert: edit.text })),
    selection: marks.length > 0 ? EditorSelection.create(marks.map(([from, to]) => EditorSelection.range(from, to))) : undefined,
    effects: first === undefined ? [] : EditorView.scrollIntoView(first, { y: isNear(target) ? "nearest" : "center", yMargin: 80 }),
    userEvent: "input.code",
    annotations: isolateHistory.of("full"),
  });
  view.focus();
}

/**
 * Puts a change into the editor. `before` is the text it was made for; if
 * that is gone, nothing happens. Changes to other files open them first.
 */
export async function applyChange(change: CodeChange, tab: Tab, view: EditorView, before?: Text): Promise<void> {
  if (before && view.state.doc !== before) return toast(t("code.changed"), true);
  if (!change.path || change.path === tab.path) return dispatch(view, change);
  if (change.creates) {
    const text = applyEdits("", change.edits);
    await call("fs.create", { project: projectId(), path: change.path, what: "file", text });
    set((s) => ({ filesVersion: s.filesVersion + 1 }));
    await open({ path: change.path, libraryType: null });
    const opened = editor();
    const [mark] = change.select;
    if (opened && mark) opened.dispatch({ selection: EditorSelection.range(mark[0], mark[1]), scrollIntoView: true });
    return;
  }
  await open({ path: change.path, libraryType: null });
  const opened = editor();
  const now = activeTab();
  if (opened && now?.path === change.path) dispatch(opened, change);
}

// ---- quick fixes and other actions -------------------------------------------

export const actionTitle = (action: CodeAction) => t(`code.${action.kind}`, { what: action.what });

/** ⌥⏎: what can be done here, mistakes that can be put right first. */
export const showActions: Act = onlyCode(async (tab, view) => {
  // Fixes that change other files read them from the disk.
  await saveAll();
  const doc = view.state.doc;
  const actions = await call("java.actions", selectionOf(tab, view));
  if (view.state.doc !== doc) return;
  if (actions.length === 0) return toast(t("code.nothing"));
  offer(tab, view, actions, doc);
});

/** Shows actions that are known already, for the light bulb. */
export function offer(tab: Tab, view: EditorView, actions: CodeAction[], doc: Text): void {
  const items = actions.map((action, i): Pick => ({
    label: actionTitle(action),
    icon: action.isFix ? "fix" : "idea",
    separated: i > 0 && !action.isFix && actions[i - 1]?.isFix,
    change: action.change,
    run: () => applyChange(action.change, tab, view, doc),
  }));
  pick(view, items, { base: { path: tab.path, text: doc.toString() } });
}

// ---- formatting ----------------------------------------------------------------

/** Puts a change of the whole text in, and leaves the line with the cursor where it is on the screen. */
async function inPlace(change: CodeChange, tab: Tab, view: EditorView, before: Text): Promise<void> {
  const { scrollDOM } = view;
  const line = view.lineBlockAt(view.state.selection.main.head);
  // Text is a little lower than the top of its line, and that is what the editor scrolls to.
  const top = view.coordsAtPos(line.from, 1)?.top ?? view.documentTop + line.top;
  const offset = top - scrollDOM.getBoundingClientRect().top;
  const changes = view.state.doc === before ? view.state.changes(change.edits.map(({ from, to, text }) => ({ from, to, insert: text }))) : null;
  await applyChange(change, tab, view, before);
  if (!changes || offset < 0 || offset > scrollDOM.clientHeight) return;
  // A long line may have become several short ones. All of them are in sight, if there is room.
  const start = changes.mapPos(line.from, 1);
  const { head } = view.state.selection.main;
  const room = scrollDOM.clientHeight - (view.lineBlockAt(head).bottom - view.lineBlockAt(start).top);
  scrollDOM.scrollLeft = 0;
  view.dispatch({
    effects: room < 0 ? EditorView.scrollIntoView(head) : EditorView.scrollIntoView(EditorSelection.range(start, head), { y: "start", yMargin: Math.min(offset, room) }),
  });
}

const reformatJava: Act = onlyCode(async (tab, view) => {
  const doc = view.state.doc;
  const change = await call("java.format", selectionOf(tab, view));
  if (change.edits.length === 0) return toast(t("format.nothing"));
  await inPlace(change, tab, view, doc);
});

const reformatSql: Act = async (tab, view) => {
  if (tab.readOnly) return toast(t("code.readOnly"));
  await holdKeys(async () => {
    const { doc, selection: { main: { from, to } } } = view.state;
    const edits = await call("database.format", { project: projectId(), text: doc.toString(), kind: kindOf(tab.path), from, to });
    if (edits.length === 0) return toast(t("format.nothing"));
    await inPlace({ path: null, creates: false, edits, select: [] }, tab, view, doc);
  });
};

/** ⌥⌘L: the whole file, or the lines or statements of the selection. */
export const reformat: Act = (tab, view) => (isSql(tab) ? reformatSql : reformatJava)(tab, view);

const importsOf = (text: string) => new Set(text.split("\n").filter((line) => /^import\s/.test(line)).map((line) => line.trim()));

/** ⌃⌥O: removes what is not used and puts the rest in order. */
export const optimizeImports: Act = onlyCode(async (tab, view) => {
  const doc = view.state.doc;
  const change = await call("java.imports", selectionOf(tab, view));
  if (change.edits.length === 0) return toast(t("imports.nothing"));
  const [before, after] = [importsOf(doc.toString()), importsOf(applyEdits(doc.toString(), change.edits))];
  const removed = [...before].filter((line) => !after.has(line)).length;
  await applyChange(change, tab, view, doc);
  toast(removed > 0 ? t("imports.removed", { count: removed }) : t("imports.done"));
});

// ---- generating ----------------------------------------------------------------

const BY_FIELDS: Generated[] = ["constructor", "getters", "setters", "accessors", "equals", "toString"];

/** ⌘N: constructors, accessors and other methods for the class at the cursor. `only` skips the menu. */
export const generate = (only?: Generated): Act =>
  onlyCode(async (tab, view) => {
    const members = await call("java.members", selectionOf(tab, view));
    if (!members) return toast(t("generate.noClass"));
    const write = async (what: Generated) => {
      // Without fields, a constructor needs no questions.
      const isPlain = what === "constructor" && optionsFor(what, members).length === 0;
      const chosen = isPlain ? [] : await ask<string[]>((done) => ({ kind: "members", what, members, done }));
      if (!chosen) return;
      const doc = view.state.doc;
      const change = await call("java.generate", { ...selectionOf(tab, view), what, chosen });
      await applyChange(change, tab, view, doc);
    };
    if (only) {
      if (members.can.includes(only)) return write(only);
      return toast(t(only === "implement" ? "generate.nothingToImplement" : "generate.nothingToOverride"));
    }
    if (members.can.length === 0) return toast(t("generate.nothing"));
    pick(view, members.can.map((what, i) => ({
      label: t(`generate.${what}`),
      action: what === "override" || what === "implement" ? what : undefined,
      icon: "code",
      separated: i > 0 && !BY_FIELDS.includes(what) && BY_FIELDS.includes(members.can[i - 1] as Generated),
      run: () => write(what),
    })), { title: t("generate.title") });
  });

// ---- extracting, inlining and surrounding ----------------------------------

/** Asks what is needed until the host has a change: which expression, and whether all equal ones. */
async function extractFrom(tab: Tab, view: EditorView, what: Extracted, range: { from: number; to: number }, all: boolean | null, doc: Text): Promise<void> {
  if (view.state.doc !== doc) return toast(t("code.changed"), true);
  const found = await call("java.extract", { ...selectionOf(tab, view), from: range.from, to: range.to, what, all });
  if (view.state.doc !== doc) return;
  if (found.change) return applyChange(found.change, tab, view, doc);
  const clear = () => emphasize(view, null);
  if (found.expressions.length > 0) {
    const items = found.expressions.map((expression): Pick => ({
      label: expression.text.length > 90 ? `${expression.text.slice(0, 88)}…` : expression.text,
      code: true,
      onChoose: () => emphasize(view, expression),
      run: () => extractFrom(tab, view, what, expression, all, doc),
    }));
    return pick(view, items, { title: t("extract.expressions"), onClose: clear });
  }
  const places = found.occurrences;
  if (places.length > 1) {
    const once = (everywhere: boolean) => () => extractFrom(tab, view, what, range, everywhere, doc);
    // The one here is the one around the cursor or the selection.
    const here = places.find((place) => place.from <= range.from && range.to <= place.to) ?? places[0];
    const items: Pick[] = [
      { label: t("extract.all", { count: places.length }), onChoose: () => emphasize(view, places), run: once(true) },
      { label: t("extract.one"), onChoose: () => emphasize(view, here ?? null), run: once(false) },
    ];
    return pick(view, items, { title: t("extract.occurrences", { count: places.length }), onClose: clear });
  }
  toast(t("error.noExpression"));
}

/** ⌥⌘V, ⌥⌘C, ⌥⌘F and ⌥⌘M. */
export const extract = (what: Extracted): Act =>
  onlyCode(async (tab, view) => {
    const { from, to } = view.state.selection.main;
    await extractFrom(tab, view, what, { from, to }, null, view.state.doc);
  });

/** ⌥⌘N: the value or body takes the place of the name. */
export const inline: Act = onlyCode(async (tab, view) => {
  const doc = view.state.doc;
  const change = await call("java.inline", selectionOf(tab, view));
  await applyChange(change, tab, view, doc);
});

const SURROUNDINGS: Surrounding[] = ["if", "ifElse", "while", "tryCatch", "tryFinally", "synchronized"];

/** ⌥⌘T: puts the selected statements, or the one at the cursor, into a block. */
export const surround: Act = onlyCode(async (tab, view) => {
  const doc = view.state.doc;
  const go = (how: Surrounding) => async () => {
    const change = await call("java.surround", { ...selectionOf(tab, view), with: how });
    await applyChange(change, tab, view, doc);
  };
  pick(view, SURROUNDINGS.map((how) => ({ label: t(`surround.${how}`), icon: "code", run: go(how) })), { title: t("surround.title") });
});

/** ⌃T: all refactorings in one list. */
export const refactorThis: Act = onlyCode(async (tab, view) => {
  const at = view.state.selection.main.head;
  const items: Pick[] = [
    { label: t("actions.rename"), action: "rename", run: () => startRename(tab, view, at) },
    { label: t("actions.changeSignature"), action: "changeSignature", run: () => startRevision("signature")(tab, view) },
    { label: t("actions.moveClass"), action: "moveClass", run: () => startRevision("move")(tab, view) },
    { label: t("actions.safeDelete"), action: "safeDelete", run: () => startRevision("delete")(tab, view) },
    { label: t("actions.extractVariable"), action: "extractVariable", separated: true, run: () => extract("variable")(tab, view) },
    { label: t("actions.extractConstant"), action: "extractConstant", run: () => extract("constant")(tab, view) },
    { label: t("actions.extractField"), action: "extractField", run: () => extract("field")(tab, view) },
    { label: t("actions.extractMethod"), action: "extractMethod", run: () => extract("method")(tab, view) },
    { label: t("actions.inline"), action: "inline", separated: true, run: () => inline(tab, view) },
    { label: t("actions.surround"), action: "surround", run: () => surround(tab, view) },
    { label: t("revise.unusedFile"), separated: true, run: () => findUnused(tab.path) },
    { label: t("actions.unused"), action: "unused", run: () => findUnused(null) },
  ];
  pick(view, items.map((item) => ({ ...item, icon: "refactor" })), { title: t("actions.refactorThis") });
});

/** Whether the cursor is in the editor, where these keys are for the code. */
export const inEditor = () => get().dialog === null && editor()?.hasFocus === true;
