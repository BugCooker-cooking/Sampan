// Open files: loading, saving, switching and the way back.

import { diff } from "@codemirror/merge";
import { foldEffect, foldedRanges, forceParsing } from "@codemirror/language";
import { Annotation, EditorSelection, EditorState, type ChangeDesc, type Extension, type Text, Transaction, type StateEffect } from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";
import { opposite, removeTab, reorder, restoreGroups, selectTab, type Pane, type Split } from "./panes";
import type { ReviewHunk } from "../bindings/ReviewHunk";
import type { ActivityRoute } from "../bindings/ActivityRoute";
import type { Done } from "../bindings/Done";
import type { Location } from "../bindings/Location";
import type { Span } from "../bindings/Span";
import type { TextFile } from "../bindings/TextFile";
import { call, HostFailure, inDesktopApp } from "../host/api";
import { baseName, extensionOf } from "../host/platform";
import { t } from "../i18n";
import { changeTab, type Comparison, get, projectId, report, set, type Tab, type TablePlace, toast, useStore } from "../state";
import { breakpointLines } from "./debug";
import { escapeTyped, writesEscapes } from "./escapes";
import { languageFor } from "./languages";
import { extensionsFor, followCursor, withHistoryOf } from "./setup";

const SAVE_DELAY = 900;
const MAX_HISTORY = 60;

interface MergeProposal {
  source: Text;
  disk: TextFile;
  combined: string;
}

interface SnapshotTexts {
  before: string;
  after: string;
  routes?: ActivityRoute[];
  hunks?: ReviewHunk[];
  merge?: MergeProposal;
}

interface Kept {
  state: EditorState;
  /** CodeMirror shares the unchanged parts with the current document. */
  base?: Text;
  diskVersion?: string;
  /** Never overwrite a newer revision than the one just compared. */
  comparedVersion?: string;
  merge?: MergeProposal;
  /** The read-only left side of a snapshot. Kept out of tab IDs and history. */
  original?: string;
  routes?: ActivityRoute[];
  hunks?: ReviewHunk[];
  scroll?: StateEffect<unknown>;
  position?: [number, number];
  language: Extension;
  /** Not a text, or too long. There is only something to say about it. */
  unreadable?: boolean;
  /** A `.properties` file that writes characters beyond ASCII as `\uXXXX`. */
  escapes?: boolean;
}

const writtenEscaped = (path: string, text: string) => extensionOf(path) === "properties" && writesEscapes(text);

const states = new Map<string, Kept>();
const saving = new Map<string, Promise<void>>();
const reading = new Map<string, symbol>();
const timers = new Map<string, ReturnType<typeof setTimeout>>();

/** The editor of the window. It shows a different state for every file. */
let main: EditorView | null = null;
/** The editor that shows the active tab: that one, or one of a comparison. */
let view: EditorView | null = null;
let shown: string | null = null;
let side: { id: string; view: EditorView } | null = null;
const liveView = (id: string) => id === shown ? view : id === side?.id ? side.view : get().split?.first === id ? main : null;
/** Whether an editor that comes a moment later should get the focus. */
let eager = false;

export interface Place {
  path: string;
  libraryType: string | null;
  span?: Span;
}

export const libraryId = (archive: string, type: string) => `library:${archive}!${type}`;

export function attach(editor: EditorView): void {
  [main, shown] = [editor, null];
  const { active } = get();
  if (active) show(active);
}

/** Tables, comparisons and consoles have their own surface rather than a text pane. */
export const canSplit = (tab: Tab) => !tab.table && !tab.comparison && !tab.bundle && !tab.libraryType && !/\.sql$/i.test(tab.path);
const eligible = (id: string) => get().tabs.some(tab => tab.id === id && canSplit(tab));

// Only the view location is pane-specific. Never cache a second, potentially
// stale copy of a hidden document. Changes map the hidden cursor as well.
interface PanePlace { selection: EditorSelection; scroll?: StateEffect<unknown>; position?: [number, number] }
const hidden: Record<Pane, Map<string, PanePlace>> = { first: new Map(), second: new Map() };
function mapHidden(id: string, changes: ChangeDesc) {
  for (const group of [hidden.first, hidden.second]) {
    const place = group.get(id);
    if (place) group.set(id, { selection: place.selection.map(changes), scroll: place.scroll?.map(changes) });
  }
}

function mountFile(target: EditorView, id: string) {
  const entry = states.get(id);
  if (!entry) return;
  const group = target === main ? hidden.first : hidden.second;
  const place = group.get(id);
  group.delete(id);
  const state = place ? entry.state.update({ selection: place.selection, annotations: Transaction.addToHistory.of(false) }).state : entry.state;
  target.setState(state);
  const { scroll, position } = place ?? entry;
  if (scroll) target.dispatch({ effects: scroll });
  else if (position) restoreScroll(target, position);
  else target.scrollDOM.scrollTo(0, 0);
}

/** Change the two surfaces as one operation. Never reload a view just for a focus change. */
function displaySplit(next: Split, calm = false) {
  const { split, active, recentTabs } = get();
  const id = next[next.focus];
  const was = split?.first ?? (view === main ? shown : null);
  if (active !== id && active) void save(active);
  const leave = (pane: Pane, id: string, live: EditorView) => {
    // Switching to a duplicate also needs the latest text from the still visible peer.
    if (next[pane] === id && (next[opposite(pane)] !== id || split?.[opposite(pane)] === id)) return;
    stashView(id, live);
    if (next[pane] !== id && next.groups[pane].includes(id)) {
      hidden[pane].set(id, { selection: live.state.selection, scroll: live.scrollSnapshot() });
    }
  };
  if (main && was) leave("first", was, main);
  if (side) leave("second", side.id, side.view);
  for (const pane of ["first", "second"] as const) {
    for (const tab of hidden[pane].keys()) if (!next.groups[pane].includes(tab)) hidden[pane].delete(tab);
  }
  if (!split && view !== main) stash();
  const recent = active === id ? recentTabs : [id, ...recentTabs.filter(x => x !== id)];
  set({ tool: null, split: next, active: id, recentTabs: recent });
  if (main && was !== next.first) mountFile(main, next.first);
  if (side && side.id !== next.second) {
    side.id = next.second;
    mountFile(side.view, next.second);
  }
  view = next.focus === "first" ? main : side?.view ?? null;
  shown = view ? id : null;
  if (view) followCursor(view.state);
  if (!calm) focusSoon();
}

export function splitTab(second: string, axis: Split["axis"], duplicate = false) {
  if (!eligible(second)) return;
  const { tabs, recentTabs, split } = get();
  if (split) {
    const pane = split.groups[split.focus].includes(second) ? split.focus : opposite(split.focus);
    displaySplit({ ...selectTab(split, second, opposite(pane)), axis });
    return;
  }
  const ids = tabs.map(tab => tab.id);
  const first = duplicate ? second : [...recentTabs, ...ids].find(id => id !== second && eligible(id)) ?? second;
  if (first !== second) keepTab(first);
  keepTab(second);
  displaySplit({ first, second, axis, focus: "second", groups: { first: ids.filter(id => first === second || id !== second), second: [second] } });
}

export function resumeSplit(saved: Split, locations: SavedTab[]) {
  const { tabs, active } = get();
  if (!eligible(saved.first) || !eligible(saved.second)) return;
  const next = restoreGroups(saved, tabs.map(tab => tab.id), active);
  if (!next || next[next.focus] !== active) return;
  // Both panes may have been reading different parts of the same document.
  if (next.first === next.second) {
    const tab = tabs.find(t => t.id === next.second)!;
    const saved = locations.find(t => t.path === tab.path && t.version === tab.version)?.peer;
    const doc = docOf(tab.id);
    if (doc && saved && [saved.anchor, saved.head].every(p => Number.isSafeInteger(p) && p >= 0 && p <= doc.length)) {
      const position = Array.isArray(saved.scroll) && saved.scroll.length === 2 && saved.scroll.every(Number.isFinite) ? saved.scroll : undefined;
      hidden.second.set(tab.id, { selection: EditorSelection.single(saved.anchor, saved.head), position });
    }
  }
  displaySplit(next, true);
}

export function transferTab(id: string, from: Pane, to: Pane, copy = false, before?: string) {
  const { split, tabs } = get();
  if (!split) {
    if (!tabs.some(tab => tab.id === id)) return;
    const order = reorder(tabs.map(tab => tab.id), id, before);
    set({ tabs: order.map(key => tabs.find(tab => tab.id === key)!) });
    return;
  }
  if (!split.groups[from].includes(id) || !eligible(id)) return;
  keepTab(id);
  let next = split;
  if (from !== to && !copy) {
    const removed = removeTab(split, id, from, eligible);
    if (!removed) {
      unsplit(true, from);
      transferTab(id, from, to, false, before);
      activate(id);
      return;
    }
    next = removed;
  }
  const group = reorder(next.groups[to], id, before);
  displaySplit({ ...next, focus: to, [to]: id, groups: { ...next.groups, [to]: group } });
}

export function unsplit(calm = false, keep?: Pane) {
  const { split, tabs } = get();
  if (!split) return;
  const focus = keep ?? split.focus;
  const active = split[focus];
  // The retained pane wins for selection, folds, scroll and undo when both show one file.
  if (focus === "first" && side) stashView(side.id, side.view);
  if (main) stashView(split.first, main);
  if (focus === "second" && side) stashView(side.id, side.view);
  const ids = [...new Set([...split.groups.first, ...split.groups.second, ...tabs.map(t => t.id)])];
  const ordered = ids.flatMap(id => tabs.filter(t => t.id === id));
  hidden.first.clear();
  hidden.second.clear();
  [view, shown, side] = [null, null, null];
  set({ split: null, tabs: ordered });
  activate(active, calm);
}

export function attachSide(other: EditorView) {
  const split = get().split;
  if (!split) return () => {};
  side = { id: split.second, view: other };
  mountFile(other, split.second);
  if (split.focus === "second") {
    [view, shown] = [other, split.second];
    followCursor(other.state);
  }
  return () => {
    if (side?.view !== other) return;
    stashView(side.id, other);
    if (view === other) [view, shown] = [null, null];
    side = null;
  };
}

// Mirrors carry only the change set. CodeMirror maps the peer's own selection,
// folds, and undo history; no second save, cursor jump or feedback transaction.
const mirrored = Annotation.define<boolean>();
export function syncViews(id: string, update: ViewUpdate) {
  if (update.transactions.some(tr => tr.annotation(mirrored))) return;
  mapHidden(id, update.changes);
  if (main && side?.id === id && get().split?.first === id) {
    const peer = update.view === main ? side.view : update.view === side.view ? main : null;
    peer?.dispatch({ changes: update.changes, filter: false,
      annotations: [mirrored.of(true), Transaction.remote.of(true), Transaction.addToHistory.of(false)] });
  }
  if (!update.transactions.every(isFromDisk)) changed(id);
}

export const detach = () => {
  const { split } = get();
  if (main && split) stashView(split.first, main);
  else stash();
  [main, view, shown] = [null, null, null];
};

/** A comparison has an editor of its own for the file on its right side. */
export function lend(id: string, editor: EditorView): () => void {
  stash();
  [view, shown] = [editor, id];
  followCursor(editor.state);
  if (eager) focusSoon();
  eager = false;
  return () => {
    if (view !== editor) return;
    stash();
    [view, shown] = [null, null];
  };
}

/** What a tab has shown last, to show it again. */
export const kept = (id: string): Kept | undefined => states.get(id);

export const editor = () => (!get().tool && shown === get().active ? view : null);

/** Restore the control that opened the first dialog, even across picker changes. */
let returnFocus: HTMLElement | null = null;
useStore.subscribe((now, before) => {
  if (!now.dialog || before.dialog) return;
  const focused = document.activeElement;
  returnFocus = focused instanceof HTMLElement && focused.closest(".grid, .terminal-panel, .companion") ? focused : null;
});

// A source link can still be resolving, or waiting for the editor to become
// visible, when the user resumes work in the terminal.
let terminalInput = 0;
export function resumeTerminalInput() {
  terminalInput++;
}

export function pendingSourceLink() {
  const input = terminalInput;
  const project = get().project?.id;
  return () => input === terminalInput && project === get().project?.id;
}

/** Waits for the next frame: until then the editor may still be hidden. */
function focusSoon(gently = false): void {
  const input = terminalInput;
  requestAnimationFrame(() => {
    if (input !== terminalInput) return;
    const focused = document.activeElement;
    if (gently && focused && focused !== document.body) return;
    if (gently && returnFocus?.isConnected && !get().dialog) return returnFocus.focus({ preventScroll: true });
    // Meanwhile someone may have started to type in the editor's search field.
    if (view && !get().tool && !get().dialog && !view.dom.contains(focused)) {
      // CodeMirror's focus handler may restore the *previous* file's nonzero
      // offset when a newly mounted tab is at the top of the same surface.
      const scroller = view.scrollDOM;
      const { scrollLeft, scrollTop } = scroller;
      view.focus();
      if (scroller.scrollTop !== scrollTop || scroller.scrollLeft !== scrollLeft) scroller.scrollTo(scrollLeft, scrollTop);
    }
  });
}

/** Closes the dialog and goes on typing where one left off. */
export function closeDialog(): void {
  // Keys pressed right after belong to the editor, not to the page in between.
  const focused = document.activeElement;
  // Disabling a submit button while the host writes can move focus to
  // <body>. Restore it synchronously so even the first keystroke is handled.
  if (!focused || focused === document.body || (focused.closest(".overlay, .popover") && !view?.dom.contains(focused))) {
    if (returnFocus?.isConnected) returnFocus.focus({ preventScroll: true });
    else if (!get().tool) view?.focus();
  }
  set({ dialog: null });
  focusSoon(true);
}

export function activeTab(): Tab | undefined {
  const { tabs, active } = get();
  return tabs.find((tab) => tab.id === active);
}

/** The text of a tab as it is now, saved or not. */
export const docOf = (id: string): Text | undefined => (liveView(id)?.state ?? states.get(id)?.state)?.doc;
export const textOf = (id: string): string | undefined => docOf(id)?.toString();

/** Changes what is shown beside the text of a tab, whether one sees it now or not. */
export function tell(id: string, ...effects: StateEffect<unknown>[]): void {
  const entry = states.get(id);
  const live = liveView(id);
  if (live) {
    live.dispatch({ effects });
    if (main && side?.id === id && get().split?.first === id) (live === main ? side.view : main).dispatch({ effects });
  }
  else if (entry) states.set(id, { ...entry, state: entry.state.update({ effects }).state });
}

function stashView(id: string, live: EditorView) {
  const known = states.get(id);
  if (!known) return;
  states.set(id, { ...known, state: live.state, scroll: live === main || live === side?.view ? live.scrollSnapshot() : undefined, position: [live.scrollDOM.scrollTop, live.scrollDOM.scrollLeft] });
}

function stash(): void {
  if (view && shown) stashView(shown, view);
}

function show(id: string, calm = false): void {
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab || shown === id) return;
  stash();
  const next = states.get(id);
  if (!next && !tab.table) return;
  [view, shown] = [null, null];
  if (tab?.comparison) {
    eager = !calm;
    return;
  }
  if (tab?.bundle || !next || !main) return;
  [view, shown] = [main, id];
  mountFile(main, id);
  followCursor(main.state);
  if (!calm) focusSoon();
}

export function activate(id: string, calm = false, pane?: Pane): void {
  const split = get().split;
  if (split) {
    if (eligible(id)) {
      displaySplit(selectTab(split, id, pane), calm);
      return;
    }
    unsplit(true);
  }
  if (get().tool) set({ tool: null });
  if (get().active !== id) {
    const left = get().active;
    if (left) void save(left);
    set((s) => ({ active: id, recentTabs: [id, ...s.recentTabs.filter((x) => x !== id)] }));
  }
  show(id, calm);
}

function restoreScroll(editor: EditorView, [top, left]: [number, number]) {
  const doc = editor.state.doc;
  editor.requestMeasure({
    read: () => editor.state.doc === doc,
    write: (ok) => { if (ok) editor.scrollDOM.scrollTo(left, top); },
  });
}

interface SavedTab {
  path: string;
  version: string;
  anchor: number;
  head: number;
  scroll: [number, number];
  folds: [number, number][];
  peer?: { anchor: number; head: number; scroll: [number, number] };
}

export function rememberTab(tab: Tab): SavedTab | null {
  const entry = states.get(tab.id);
  if (!entry || tab.libraryType || tab.comparison || tab.table || tab.preview || tab.trouble || tab.dirty || entry.unreadable) return null;
  const other = side?.id === tab.id && get().split?.first === tab.id ? side.view : null;
  const live = other ? main : liveView(tab.id);
  const state = live?.state ?? entry.state;
  const { anchor, head } = state.selection.main;
  const folds: SavedTab["folds"] = [];
  foldedRanges(state).between(0, state.doc.length, (from, to) => { if (folds.length < 128) folds.push([from, to]); });
  const scroll: SavedTab["scroll"] = live ? [live.scrollDOM.scrollTop, live.scrollDOM.scrollLeft] : entry.position ?? [0, 0];
  const saved: SavedTab = { path: tab.path, version: tab.version, anchor, head, scroll, folds };
  if (other) {
    const { anchor, head } = other.state.selection.main;
    saved.peer = { anchor, head, scroll: [other.scrollDOM.scrollTop, other.scrollDOM.scrollLeft] };
  }
  return saved;
}

/** Restore tabs in one update. A real user action during loading takes precedence. */
export async function resumeTabs(project: number, tabs: SavedTab[], active: string | null, recent: string[]) {
  const first = tabs.find((tab) => tab.path === active);
  const paths = (first ? [first, ...tabs.filter((tab) => tab !== first)] : tabs).map((tab) => tab.path);
  const files = await call("project.resume", { project, paths });
  if (projectId() !== project || get().tabs.length) return;
  const loaded = await Promise.all(files.map(async (file) => {
    const tab = { ...factsOf(file), id: file.path, path: file.path, title: baseName(file.path), dirty: false, noSource: false, trouble: null, comparison: null, preview: false, libraryType: null };
    const prepared = prepare(tab, file.text, await languageFor(file.path, null));
    const saved = tabs.find((s) => s.path === file.path)!;
    const entry = prepared.kept;
    const end = entry.state.doc.length;
    const clamp = (p: number) => Number.isSafeInteger(p) ? Math.max(0, Math.min(p, end)) : 0;
    const same = saved.version === file.version;
    const folds = same && Array.isArray(saved.folds) ? saved.folds.slice(0, 128).flatMap((range) => {
      if (!Array.isArray(range)) return [];
      const from = clamp(range[0]), to = clamp(range[1]);
      return to > from ? [foldEffect.of({ from, to })] : [];
    }) : [];
    entry.state = entry.state.update({ selection: { anchor: clamp(saved.anchor), head: clamp(saved.head) }, effects: folds }).state;
    if (Array.isArray(saved.scroll) && saved.scroll.length === 2 && saved.scroll.every(Number.isFinite)) entry.position = saved.scroll;
    return prepared;
  }));
  if (project !== projectId() || get().tabs.length || !loaded.length) return;
  for (const { tab, kept } of loaded) states.set(tab.id, kept);
  const order = tabs.map((s) => s.path);
  const sorted = loaded.map((l) => l.tab).sort((a, b) => order.indexOf(a.path) - order.indexOf(b.path));
  set({ tabs: sorted, recentTabs: recent.filter((id) => states.has(id)) });
  activate(loaded[0]!.tab.id, true);
}

// ---- opening -----------------------------------------------------------

interface Manner {
  /** Open here even when the same document is already in the other tab group. */
  pane?: Pane;
  /** Whether one can go back from here. */
  remember?: boolean;
  /** Leaves the focus where it is, and scrolls no further than needed. */
  calm?: boolean;
  /** A newer request, or a person resuming work, can cancel the jump. */
  wanted?: () => boolean;
  /** An automatically requested file. Typing or pinning keeps it open. */
  preview?: boolean;
}

/** Nested library types, and the file they are in. */
const containing = new Map<string, string>();

export async function open(place: Place, { remember = true, calm = false, wanted, preview = false, pane }: Manner = {}): Promise<void> {
  if (remember) pushHistory();
  const project = projectId();
  const key = place.libraryType ? libraryId(place.path, place.libraryType) : place.path;
  let id = containing.get(key) ?? key;
  if (!get().tabs.some((tab) => tab.id === id)) {
    const loaded = await load(place);
    if (project !== projectId() || (wanted && !wanted())) return;
    id = loaded.tab.id;
    if (id !== key) containing.set(key, id);
    // The same file may have been opened twice in quick succession.
    if (!get().tabs.some((other) => other.id === id)) {
      // A SQL session may have a transaction to settle before closing.
      if (preview && !place.libraryType && extensionOf(place.path) !== "sql") loaded.tab.preview = true;
      states.set(id, loaded.kept);
      set((s) => ({ tabs: insertAfterActive(s.tabs, s.active, loaded.tab) }));
    }
  }
  if (wanted && !wanted()) return;
  activate(id, calm, pane);
  if (preview) retireFollowed(id);
  else if (get().tabs.some((tab) => tab.id === id && tab.preview)) keepTab(id);
  if (place.span) reveal(place.span, calm, !!wanted);
}

const insertAfterActive = (tabs: Tab[], active: string | null, tab: Tab) => {
  const at = tabs.findIndex((other) => other.id === active) + 1;
  return at === 0 ? [...tabs, tab] : [...tabs.slice(0, at), tab, ...tabs.slice(at)];
};

interface Loaded {
  tab: Tab;
  kept: Kept;
}

function prepare(tab: Tab, text: string | null, language: Extension): Loaded {
  const state = EditorState.create({ doc: text ?? "", extensions: extensionsFor(tab, text ?? "", language) });
  const base = tab.readOnly ? undefined : state.doc;
  return { tab, kept: { state, base, language, unreadable: text === null, escapes: writtenEscaped(tab.path, text ?? "") } };
}

/** What a tab knows about the file it shows. */
const factsOf = ({ readOnly, encoding, lineEnds, version }: TextFile) => ({ readOnly, encoding, lineEnds, version });
const noFile = { readOnly: true, encoding: "UTF-8", lineEnds: "lf", version: "" } as const;

async function load({ path, libraryType }: Place): Promise<Loaded> {
  const common = { path, dirty: false, noSource: false, trouble: null, comparison: null, preview: false };
  const language = await languageFor(path, libraryType);
  if (libraryType) {
    const { name, text, isSource } = await call("library.read", { project: projectId(), archive: path, type: libraryType });
    const title = `${name.split(".").pop()}.java`;
    const tab = { ...common, ...noFile, id: libraryId(path, name), libraryType: name, title, noSource: !isSource };
    return prepare(tab, text, language);
  }
  const file = await call("fs.read", { project: projectId(), path });
  const tab = { ...common, ...factsOf(file), id: path, libraryType, title: baseName(path) };
  return prepare(tab, file.text, language);
}

export const tableId = ({ source, schema, name }: TablePlace) => `table:${JSON.stringify([source, schema, name])}`;

/** Shows the rows of a table, which are no file. */
export function openTable(place: TablePlace): void {
  const id = tableId(place);
  if (!get().tabs.some((tab) => tab.id === id)) {
    const tab: Tab = { ...noFile, id, path: "", libraryType: null, title: place.name, noSource: false, dirty: false, trouble: null, comparison: null, preview: false, table: place };
    set((s) => ({ tabs: insertAfterActive(s.tabs, s.active, tab) }));
  }
  activate(id);
}

// ---- comparing -----------------------------------------------------------

const comparisonId = ({ repo, left, right, snapshot }: Comparison, path: string) => `compare:${JSON.stringify([repo, left, right, snapshot, path])}`;

let comparing = 0;

/** Shows two versions of a file. The next ones take their place, unless they are kept. */
export async function compare(comparison: Comparison, path: string, { calm = false, keep = false, texts, wanted }: Manner & {
  keep?: boolean; texts?: SnapshotTexts;
} = {}): Promise<void> {
  const id = comparisonId(comparison, path);
  const project = projectId();
  const request = ++comparing;
  if (!get().tabs.some((tab) => tab.id === id)) {
    const loaded = await loadComparison(id, comparison, path, !keep, texts);
    if (project !== projectId() || (wanted && !wanted())) return;
    const old = keep ? undefined : get().tabs.find((tab) => tab.preview && tab.comparison && tab.comparison.snapshot?.kind === comparison.snapshot?.kind);
    if (old?.dirty) await save(old.id);
    // Someone who goes through a list quickly only wants to see the last one.
    if (project !== projectId() || request !== comparing || (wanted && !wanted()) || get().tabs.some((tab) => tab.id === id)) return;
    if (old && !get().tabs.some((tab) => tab.id === old.id && tab.preview && !tab.dirty)) return;
    states.set(id, loaded.kept);
    set((s) => ({ tabs: old ? s.tabs.map((tab) => (tab.id === old.id ? loaded.tab : tab)) : insertAfterActive(s.tabs, s.active, loaded.tab) }));
    if (old) {
      if (shown === old.id) [view, shown] = [null, null];
      states.delete(old.id);
      set((s) => ({ recentTabs: s.recentTabs.filter((other) => other !== old.id) }));
    }
  }
  activate(id, calm);
  if (comparison.snapshot?.kind === "activity") retireFollowed(id);
}

/** Keep only one automatic preview. A normal tab and an explicitly pinned
 * snapshot remain open, as do unrelated Git and conflict comparisons. */
function retireFollowed(keep: string) {
  for (const tab of get().tabs) {
    if (tab.id === keep || !tab.preview || tab.dirty || tab.trouble) continue;
    if (!tab.comparison || tab.comparison.snapshot?.kind === "activity") forget(tab.id, true);
  }
}

export function pruneReviews(session: number, paths: ReadonlySet<string> | null) {
  for (const tab of get().tabs) {
    if (!paths && !tab.comparison && tab.preview && !tab.dirty && !tab.trouble) forget(tab.id, true);
    const snapshot = tab.comparison?.snapshot;
    if (snapshot?.kind !== "activity" || snapshot.session !== session) continue;
    if (tab.preview && !paths?.has(tab.path)) forget(tab.id, true);
  }
}

async function loadComparison(id: string, comparison: Comparison, path: string, preview: boolean, texts?: SnapshotTexts): Promise<Loaded> {
  const language = await languageFor(path, null);
  const { repo, right } = comparison;
  const tab: Tab = { ...noFile, id, path, libraryType: null, title: baseName(path), noSource: false, dirty: false, trouble: null, comparison, preview };
  if (texts) {
    const loaded = prepare(tab, texts.after, language);
    loaded.kept.original = texts.before;
    loaded.kept.routes = texts.routes;
    loaded.kept.hunks = texts.hunks;
    loaded.kept.merge = texts.merge;
    return loaded;
  }
  if (right.kind === "nothing") return prepare(tab, "", language);
  if (right.kind === "revision") return prepare(tab, (await call("git.text", { project: projectId(), repo, at: right.at, path: right.path })).text, language);
  try {
    const file = await call("fs.read", { project: projectId(), path });
    return prepare({ ...tab, ...factsOf(file) }, file.text, language);
  } catch (e) {
    if (e instanceof HostFailure && e.code === "invalid") return prepare(tab, null, language);
    throw e;
  }
}

export const keepTab = (id: string) => changeTab(id, { preview: false });

/** Whether a tab shows a file as it is on the disk. */
const isOnDisk = (tab: Tab) => !tab.libraryType && !tab.table && (!tab.comparison || tab.comparison.right.kind === "file");

/** Pixels of context that stay around the place where a program has stopped. */
const CONTEXT = 110;
/** Characters after a place that are on the screen with it. */
const AROUND = 4000;

export function reveal(span: Span, calm = false, exact = false): void {
  if (!view) return;
  const { doc } = view.state;
  const line = doc.line(Math.min(span.line + 1, doc.lines));
  const column = calm && !exact ? line.text.search(/\S|$/) : span.column;
  const at = Math.min(line.from + column, line.to);
  const scroll = calm && isNear(line.from) ? ({ y: "nearest", yMargin: CONTEXT } as const) : ({ y: "center" } as const);
  view.dispatch({ selection: EditorSelection.cursor(at), effects: EditorView.scrollIntoView(at, scroll) });
  // Otherwise the colours come a moment after the text in long files.
  forceParsing(view, Math.min(doc.length, at + AROUND), 40);
  if (!calm) focusSoon();
}

/** Whether a place is on the screen or just outside. */
function isNear(at: number): boolean {
  if (!view) return false;
  const { from, to } = view.viewport;
  return at >= from && at <= to;
}

export const openLocation = (l: Location) => open({ path: l.path, libraryType: l.libraryType, span: l.span });

// ---- closing -----------------------------------------------------------

type Guard = (tab: Tab) => Promise<boolean>;
const guards = new Set<Guard>();
const closeListeners = new Set<(tab: Tab) => void>();
/** Asks before a tab is closed. It stays open if one of them says no. */
export const beforeClose = (guard: Guard) => void guards.add(guard);
export const onClosed = (listener: (tab: Tab) => void) => void closeListeners.add(listener);

/** Asks for all tabs at once, before the project or the window goes. */
export async function mayCloseAll(): Promise<boolean> {
  const unsaved = get().tabs.find((tab) => tab.dirty);
  if (unsaved) {
    activate(unsaved.id);
    toast(t("editor.cannotClose", { name: unsaved.title }), true);
    return false;
  }
  for (const tab of get().tabs) for (const mayClose of guards) if (!(await mayClose(tab))) return false;
  return true;
}

/** Says whether it was closed. */
export async function close(id: string, pane?: Pane): Promise<boolean> {
  const split = get().split;
  if (split && split.groups.first.includes(id) && split.groups.second.includes(id)) {
    const group = pane ?? split.focus;
    const next = removeTab(split, id, group, eligible);
    if (next) displaySplit(next);
    else unsplit(false, opposite(group));
    return true;
  }
  await save(id);
  const tab = get().tabs.find((other) => other.id === id);
  // A file that could not be saved stays open; closing it would lose work.
  if (!tab || tab.dirty) return false;
  for (const mayClose of guards) if (!(await mayClose(tab))) return false;
  forget(id);
  return true;
}

function forget(id: string, calm = false): void {
  const split = get().split;
  if (split) {
    let next: Split | null = split;
    for (const pane of ["first", "second"] as const) {
      next = removeTab(next, id, pane, eligible);
      if (!next) { unsplit(true, opposite(pane)); break; }
    }
    if (next && next !== split) displaySplit(next, calm);
  }
  reading.delete(id);
  clearTimeout(timers.get(id));
  timers.delete(id);
  const { tabs, active, recentTabs } = get();
  const gone = tabs.find((tab) => tab.id === id);
  const rest = tabs.filter((tab) => tab.id !== id);
  const recent = recentTabs.filter((other) => other !== id);
  if (shown === id) [view, shown] = [null, null];
  states.delete(id);
  const next = active === id ? (recent.find((other) => rest.some((tab) => tab.id === other)) ?? rest.at(-1)?.id ?? null) : active;
  const syntax = get().syntax;
  const remaining = id in syntax ? { ...syntax } : syntax;
  if (remaining !== syntax) delete remaining[id];
  set({ tabs: rest, recentTabs: recent, active: next, syntax: remaining });
  if (next && !get().split) show(next, calm);
  if (gone) closeListeners.forEach((listener) => listener(gone));
}

export function closeAll(): void {
  side = null;
  comparing++;
  timers.forEach(clearTimeout);
  timers.clear();
  reading.clear();
  states.clear();
  hidden.first.clear();
  hidden.second.clear();
  containing.clear();
  history.length = 0;
  position = 0;
  [view, shown] = [null, null];
}

// ---- saving --------------------------------------------------------------

/** Called after every change. Files are saved by themselves, as in IDEA. */
export function changed(id: string): void {
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab || tab.readOnly) return;
  if (!tab.dirty) changeTab(id, { dirty: true, preview: false });
  clearTimeout(timers.get(id));
  timers.set(id, setTimeout(() => void save(id), SAVE_DELAY));
}

export const saveAll = () => Promise.all(get().tabs.filter((tab) => tab.dirty).map((tab) => save(tab.id)));

/** An agent or a build must see the same sources the user is editing. */
export async function saveBeforeLaunch(project: number): Promise<boolean> {
  await saveAll();
  if (project !== projectId()) return false;
  const unsaved = get().tabs.find((tab) => tab.dirty);
  if (!unsaved) return true;
  toast(t("editor.cannotClose", { name: unsaved.title }), true, {
    label: t("git.openFile"),
    run: () => {
      if (project === projectId() && get().tabs.some((tab) => tab.id === unsaved.id)) activate(unsaved.id);
    },
  });
  return false;
}

export async function save(id: string, force = false): Promise<void> {
  clearTimeout(timers.get(id));
  while (saving.has(id)) await saving.get(id);
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab || tab.readOnly || (!tab.dirty && !force) || (tab.trouble && !force)) return;
  const job = write(tab, force).finally(() => saving.delete(id));
  saving.set(id, job);
  await job;
}

async function write(tab: Tab, force: boolean): Promise<void> {
  const project = projectId();
  reading.delete(tab.id);
  const state = liveView(tab.id)?.state ?? states.get(tab.id)?.state;
  if (!state) return;
  const typed = state.doc.toString();
  // Not while a word is being put together, which a change would break.
  const escape = states.get(tab.id)?.escapes && !liveView(tab.id)?.composing;
  const text = escape ? escapeTyped(typed) : typed;
  try {
    const createOnly = force && tab.trouble === "deleted";
    const known = kept(tab.id);
    const expected = force && !createOnly ? (known?.comparedVersion ?? known?.diskVersion ?? tab.version) : tab.version;
    const breakpoints = breakpointLines(state);
    const { path, encoding, lineEnds } = tab;
    const version = await call("fs.write", { project, path, text, encoding, lineEnds, expected, createOnly, breakpoints });
    if (projectId() !== project) return;
    if (text !== typed && textOf(tab.id) === typed) replaceText(tab.id, text, false);
    const entry = kept(tab.id);
    if (entry) {
      entry.base = text === typed ? state.doc : EditorState.create({ doc: text }).doc;
      entry.diskVersion = undefined;
      entry.comparedVersion = undefined;
    }
    changeTab(tab.id, { version, trouble: null, dirty: textOf(tab.id) !== text });
    // The same file can be open in a comparison too.
    for (const other of get().tabs) if (other.id !== tab.id && other.path === tab.path && isOnDisk(other)) void refresh(other.id);
    if (extensionOf(tab.path) === "java") savedListeners.forEach((listener) => listener(tab.path));
  } catch (e) {
    if (projectId() !== project) return;
    if (e instanceof HostFailure && e.code === "conflict") {
      changeTab(tab.id, { trouble: "conflict" });
      // The write check can get here before the watcher. Remember exactly
      // which disk version a subsequent "Keep Mine" would replace.
      void refresh(tab.id);
      if (force) toast(t("editor.changedAgain"), true);
    }
    else if (e instanceof HostFailure && e.code === "notFound") changeTab(tab.id, { trouble: "deleted" });
    else report(e);
  }
}

const savedListeners = new Set<(path: string) => void>();
export const onSaved = (listener: (path: string) => void) => void savedListeners.add(listener);

// ---- changes made by others ----------------------------------------------

/** Set while the host changes many files at once. */
let rewriting: Promise<void> | null = null;
export const isRewriting = () => rewriting !== null;

/** Has the host change many files, some of which may be open. */
export async function rewrite(job: () => Promise<Done>): Promise<Done> {
  await saveAll();
  let finish = () => {};
  rewriting = new Promise((resolve) => (finish = resolve));
  try {
    const done = await job();
    for (const [from, to] of done.moves) await renamed(from, to);
    // A grouped undo or a safe delete can remove open files. Close clean tabs
    // before queued file notifications arrive. Keep edits typed during the job.
    const removed = new Set(done.removed);
    if (removed.size > 0) {
      for (const tab of get().tabs) {
        if (!isOnDisk(tab) || !removed.has(tab.path)) continue;
        if (tab.dirty || saving.has(tab.id)) changeTab(tab.id, { trouble: "deleted" });
        else forget(tab.id, true);
      }
    }
    await refreshAll(done.files.filter((path) => !removed.has(path)), true);
    return done;
  } finally {
    rewriting = null;
    finish();
  }
}

export async function changedOnDisk(paths: string[]): Promise<void> {
  // Until then, a file with another name looks as if it was deleted.
  await rewriting;
  await refreshAll(paths);
  diskListeners.forEach((listener) => listener(paths));
}

const diskListeners = new Set<(paths: string[]) => void>();
/** Hears of files and folders that others have changed. Returns how to stop. */
export function onDiskChange(listener: (paths: string[]) => void): () => void {
  diskListeners.add(listener);
  return () => void diskListeners.delete(listener);
}

async function refreshAll(paths: string[], apart = false): Promise<void> {
  const touched = get().tabs.filter((tab) => isOnDisk(tab) && paths.some((p) => tab.path === p || tab.path.startsWith(`${p}/`) || tab.path.startsWith(`${p}\\`)));
  await Promise.all(touched.map((tab) => refresh(tab.id, apart)));
}

async function refresh(id: string, apart = false): Promise<void> {
  while (saving.has(id)) await saving.get(id);
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab) return;
  const token = Symbol();
  reading.set(id, token);
  try {
    const file = await call("fs.read", { project: projectId(), path: tab.path });
    if (reading.get(id) !== token) return;
    const now = get().tabs.find((other) => other.id === id);
    if (!now || (file.version === now.version && !now.trouble)) return;
    if (now.dirty && file.text !== textOf(id)) {
      const entry = kept(id);
      if (entry) entry.diskVersion = file.version;
      if (file.version === now.version) {
        if (entry) entry.comparedVersion = undefined;
        changeTab(id, { trouble: null });
        changed(id);
      } else changeTab(id, { trouble: "conflict" });
    } else take(id, file, apart);
  } catch (e) {
    if (reading.get(id) !== token) return;
    if (e instanceof HostFailure && e.code === "notFound") changeTab(id, { trouble: "deleted" });
    else report(e);
  } finally {
    if (reading.get(id) === token) reading.delete(id);
  }
}

/**
 * Replaces only what differs, so the cursor and the undo history survive. A
 * change `apart` is undone in another way, and is no part of that history.
 */
function take(id: string, file: TextFile, apart = false): void {
  const changed = file.text !== textOf(id);
  if (changed) replaceText(id, file.text, !apart);
  const entry = states.get(id);
  if (entry) states.set(id, { ...entry, base: docOf(id), diskVersion: undefined, comparedVersion: undefined, escapes: writtenEscaped(file.path, file.text) });
  // An inactive tab has no live view to recompute its entry points yet.
  changeTab(id, { ...factsOf(file), dirty: false, trouble: null, ...(changed && { runTargets: undefined }) });
}

/** Replaces only what differs, as if the file had been changed on disk. */
function replaceText(id: string, text: string, remember: boolean): void {
  const entry = states.get(id);
  const live = liveView(id);
  const state = live?.state ?? entry?.state;
  if (!state) return;
  const changes = diff(state.doc.toString(), text, { scanLimit: 400, timeout: 60 }).map(({ fromA, toA, fromB, toB }) => ({ from: fromA, to: toA, insert: text.slice(fromB, toB) }));
  const change = { changes, annotations: [fromDisk, Transaction.userEvent.of("reload"), Transaction.addToHistory.of(remember)] };
  if (live) live.dispatch(change);
  else if (entry) {
    const tr = state.update(change);
    mapHidden(id, tr.changes);
    states.set(id, { ...entry, state: tr.state, scroll: entry.scroll?.map(tr.changes) });
  }
}

/** Shows the resource bundle of a file in place of its text, or the text again. */
export async function showBundle(id: string, on: boolean): Promise<void> {
  if (on) { unsplit(true); await save(id); }
  changeTab(id, { bundle: on });
  if (get().active !== id) return;
  if (on) {
    stash();
    [view, shown] = [null, null];
  } else {
    show(id);
  }
}

/** Takes in files the host has changed. */
export async function reloadFiles(paths: string[]): Promise<void> {
  await refreshAll(paths, true);
}

const fromDisk = Transaction.remote.of(true);
export const isFromDisk = (tr: Transaction) => tr.annotation(Transaction.remote) === true;

export async function useTheirs(id: string): Promise<void> {
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab) return;
  if (tab.trouble === "deleted") return forget(id);
  const before = docOf(id);
  const file = await call("fs.read", { project: projectId(), path: tab.path });
  if (!before || before !== docOf(id)) return;
  reading.delete(id);
  take(id, file);
}

let review = 0;

/** Compare the two texts before picking a side. Neither buffer is modified. */
export async function compareConflict(tab: Tab): Promise<void> {
  const project = projectId();
  const source = docOf(tab.id);
  const base = kept(tab.id)?.base;
  if (!source) return;
  const file = await call("fs.read", { project, path: tab.path });
  const after = source.toString();
  const combined = base && await proposedMerge(base, after, file.text);
  const valid = () => project === projectId() && get().active === tab.id && source === docOf(tab.id) && activeTab()?.trouble === "conflict";
  if (!valid()) return;
  const entry = kept(tab.id);
  if (entry) entry.comparedVersion = file.version;
  const merge = combined != null && combined !== after && combined !== file.text ? { source, disk: file, combined } : undefined;
  await compare({
    repo: "", left: { kind: "snapshot", label: t("editor.disk") }, right: { kind: "snapshot", label: t("editor.mine") },
    snapshot: { kind: "conflict", source: tab.id, revision: ++review, merging: false },
  }, tab.path, { texts: { before: file.text, after, merge }, wanted: valid });
}

// The server transport has a 2 MiB JSON request limit. A comparison remains
// useful even when the three inputs together would exceed it.
async function proposedMerge(base: Text, mine: string, disk: string) {
  if (Math.max(base.length, mine.length, disk.length) > 1024 * 1024) return;
  const params = { base: base.toString(), mine, disk };
  if (!inDesktopApp && new TextEncoder().encode(JSON.stringify(params)).length > 2 * 1024 * 1024 - 128) return;
  return call("fs.merge", params);
}

/** Preview a three-way merge first. Applying rechecks both inputs. */
export async function mergeConflict(tab: Tab): Promise<void> {
  const snapshot = tab.comparison?.snapshot;
  const merge = kept(tab.id)?.merge;
  if (snapshot?.kind !== "conflict" || !merge) return;
  const { source, disk, combined } = merge;
  const id = snapshot.source;
  const valid = () => get().active === tab.id && source === docOf(id) && get().tabs.some((t) => t.id === id && t.trouble === "conflict");
  if (!valid()) return toast(t("editor.changedAgain"), true);
  if (!snapshot.merging) {
    return compare({
      repo: "", left: { kind: "snapshot", label: t("editor.disk") }, right: { kind: "snapshot", label: t("editor.merged") },
      snapshot: { ...snapshot, merging: true },
    }, tab.path, { texts: { before: disk.text, after: combined, merge }, wanted: valid });
  }
  const current = await call("fs.read", { project: projectId(), path: tab.path });
  if (!valid() || current.version !== disk.version || current.readOnly) return toast(t("editor.changedAgain"), true);
  reading.delete(id);
  replaceText(id, combined, true);
  const entry = kept(id);
  if (entry) entry.base = EditorState.create({ doc: disk.text }).doc;
  changeTab(id, { ...factsOf(disk), dirty: true, trouble: null });
  activate(id);
  await save(id);
}

/** Writes a file in another way from now on. The text stays the same. */
export async function convert(id: string, how: Partial<Pick<Tab, "encoding" | "lineEnds">>): Promise<void> {
  await save(id);
  changeTab(id, { ...how, dirty: true });
  await save(id);
}

/** Files have other names now. What is open stays open, with all that can be undone. */
export async function renamed(from: string, to: string): Promise<void> {
  const isInside = (path: string) => path === from || path.startsWith(`${from}/`) || path.startsWith(`${from}\\`);
  const moved = (path: string) => (isInside(path) ? to + path.slice(from.length) : path);
  const split = get().split;
  if (split && [...split.groups.first, ...split.groups.second].some(isInside)) unsplit(true);
  for (const place of history) if (!place.libraryType) place.path = moved(place.path);
  for (const old of get().tabs.filter((tab) => !tab.libraryType && isInside(tab.path))) {
    if (old.comparison) {
      forget(old.id);
      continue;
    }
    const path = moved(old.path);
    const language = await languageFor(path, null);
    if (shown === old.id) stash();
    const entry = states.get(old.id);
    const tab = get().tabs.find((other) => other.id === old.id);
    if (!entry || !tab) continue;
    const next: Tab = { ...tab, id: path, path, title: baseName(path) };
    const { doc, selection } = entry.state;
    const extensions = [extensionsFor(next, doc.toString(), language), withHistoryOf(entry.state)];
    states.delete(old.id);
    states.set(path, { ...entry, language, state: EditorState.create({ doc, selection, extensions }) });
    const other = (id: string) => (id === old.id ? path : id);
    set((s) => ({
      tabs: s.tabs.filter((x) => x.id !== path).map((x) => (x.id === old.id ? next : x)),
      recentTabs: s.recentTabs.map(other),
      active: s.active && other(s.active),
    }));
    if (shown === old.id) {
      [view, shown] = [null, null];
      show(path, true);
    }
    clearTimeout(timers.get(old.id));
    timers.delete(old.id);
    if (tab.dirty) changed(path);
  }
}

// ---- back and forward ------------------------------------------------------

const history: Place[] = [];
let position = 0;

function here(): Place | null {
  const tab = activeTab();
  if (!tab || !view || tab.comparison) return null;
  const head = view.state.selection.main.head;
  const line = view.state.doc.lineAt(head);
  return { path: tab.path, libraryType: tab.libraryType, span: { line: line.number - 1, column: head - line.from, endColumn: head - line.from } };
}

const samePlace = (a?: Place | null, b?: Place | null) => a?.path === b?.path && a?.libraryType === b?.libraryType && a?.span?.line === b?.span?.line;

function pushHistory(): void {
  const place = here();
  if (!place || samePlace(history[position - 1], place)) return;
  history.splice(position);
  history.push(place);
  if (history.length > MAX_HISTORY) history.shift();
  position = history.length;
}

export async function go(direction: -1 | 1): Promise<void> {
  if (direction === -1 && position === history.length) {
    const place = here();
    if (place && !samePlace(history[position - 1], place)) history.push(place);
    else position--;
  }
  const next = position + direction;
  const target = history[next];
  if (!target) return;
  position = next;
  await open(target, { remember: false });
}
