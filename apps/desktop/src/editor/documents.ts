// Open files: loading, saving, switching and the way back.

import { diff } from "@codemirror/merge";
import { forceParsing } from "@codemirror/language";
import { EditorSelection, EditorState, type Extension, type Text, Transaction, type StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { Done } from "../bindings/Done";
import type { Location } from "../bindings/Location";
import type { Span } from "../bindings/Span";
import type { TextFile } from "../bindings/TextFile";
import { call, HostFailure } from "../host/api";
import { baseName, extensionOf } from "../host/platform";
import { changeTab, type Comparison, get, projectId, report, set, type Tab } from "../state";
import { breakpointLines } from "./debug";
import { escapeTyped, writesEscapes } from "./escapes";
import { languageFor } from "./languages";
import { extensionsFor, withHistoryOf } from "./setup";

const SAVE_DELAY = 900;
const MAX_HISTORY = 60;

interface Kept {
  state: EditorState;
  scroll?: StateEffect<unknown>;
  language: Extension;
  /** Not a text, or too long. There is only something to say about it. */
  unreadable?: boolean;
  /** A `.properties` file that writes characters beyond ASCII as `\uXXXX`. */
  escapes?: boolean;
}

const writtenEscaped = (path: string, text: string) => extensionOf(path) === "properties" && writesEscapes(text);

const states = new Map<string, Kept>();
const saving = new Map<string, Promise<void>>();
const timers = new Map<string, ReturnType<typeof setTimeout>>();

/** The editor of the window. It shows a different state for every file. */
let main: EditorView | null = null;
/** The editor that shows the active tab: that one, or one of a comparison. */
let view: EditorView | null = null;
let shown: string | null = null;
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

export const detach = () => {
  stash();
  [main, view, shown] = [null, null, null];
};

/** A comparison has an editor of its own for the file on its right side. */
export function lend(id: string, editor: EditorView): () => void {
  stash();
  [view, shown] = [editor, id];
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

export const editor = () => (shown === get().active ? view : null);

/** Waits for the next frame: until then the editor may still be hidden. */
function focusSoon(gently = false): void {
  requestAnimationFrame(() => {
    const focused = document.activeElement;
    if (gently && focused && focused !== document.body) return;
    // Meanwhile someone may have started to type in the editor's search field.
    if (view && !get().dialog && !view.dom.contains(focused)) view.focus();
  });
}

/** Closes the dialog and goes on typing where one left off. */
export function closeDialog(): void {
  // Keys pressed right after belong to the editor, not to the page in between.
  const focused = document.activeElement;
  if (view && focused?.closest(".overlay, .popover") && !view.dom.contains(focused)) view.focus();
  set({ dialog: null });
  focusSoon(true);
}

export function activeTab(): Tab | undefined {
  const { tabs, active } = get();
  return tabs.find((tab) => tab.id === active);
}

/** The text of a tab as it is now, saved or not. */
export const docOf = (id: string): Text | undefined => (id === shown ? view?.state : states.get(id)?.state)?.doc;
export const textOf = (id: string): string | undefined => docOf(id)?.toString();

function stash(): void {
  const known = shown && states.get(shown);
  if (!view || !shown || !known) return;
  states.set(shown, { ...known, state: view.state, scroll: view === main ? view.scrollSnapshot() : undefined });
}

function show(id: string, calm = false): void {
  const next = states.get(id);
  if (!next || shown === id) return;
  stash();
  [view, shown] = [null, null];
  const tab = get().tabs.find((other) => other.id === id);
  if (tab?.comparison) {
    eager = !calm;
    return;
  }
  if (tab?.bundle) return;
  if (!main) return;
  [view, shown] = [main, id];
  main.setState(next.state);
  if (next.scroll) main.dispatch({ effects: next.scroll });
  if (!calm) focusSoon();
}

export function activate(id: string, calm = false): void {
  if (get().active !== id) {
    const left = get().active;
    if (left) void save(left);
    set((s) => ({ active: id, recentTabs: [id, ...s.recentTabs.filter((x) => x !== id)] }));
  }
  show(id, calm);
}

// ---- opening -----------------------------------------------------------

interface Manner {
  /** Whether one can go back from here. */
  remember?: boolean;
  /** Leaves the focus where it is, and scrolls no further than needed. */
  calm?: boolean;
}

/** Nested library types, and the file they are in. */
const containing = new Map<string, string>();

export async function open(place: Place, { remember = true, calm = false }: Manner = {}): Promise<void> {
  if (remember) pushHistory();
  const wanted = place.libraryType ? libraryId(place.path, place.libraryType) : place.path;
  let id = containing.get(wanted) ?? wanted;
  if (!get().tabs.some((tab) => tab.id === id)) {
    const loaded = await load(place);
    id = loaded.tab.id;
    if (id !== wanted) containing.set(wanted, id);
    // The same file may have been opened twice in quick succession.
    if (!get().tabs.some((other) => other.id === id)) {
      states.set(id, loaded.kept);
      set((s) => ({ tabs: insertAfterActive(s.tabs, s.active, loaded.tab) }));
    }
  }
  activate(id, calm);
  if (place.span) reveal(place.span, calm);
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
  return { tab, kept: { state, language, unreadable: text === null, escapes: writtenEscaped(tab.path, text ?? "") } };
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

// ---- comparing -----------------------------------------------------------

const comparisonId = ({ repo, left, right }: Comparison) => `compare:${JSON.stringify([repo, left, right])}`;

let comparing = 0;

/** Shows two versions of a file. The next ones take their place, unless they are kept. */
export async function compare(comparison: Comparison, path: string, { calm = false, keep = false } = {}): Promise<void> {
  const id = comparisonId(comparison);
  const request = ++comparing;
  if (!get().tabs.some((tab) => tab.id === id)) {
    const loaded = await loadComparison(id, comparison, path, !keep);
    const old = keep ? undefined : get().tabs.find((tab) => tab.preview);
    if (old) await save(old.id);
    // Someone who goes through a list quickly only wants to see the last one.
    if (request !== comparing || get().tabs.some((tab) => tab.id === id)) return;
    states.set(id, loaded.kept);
    set((s) => ({ tabs: old ? s.tabs.map((tab) => (tab.id === old.id ? loaded.tab : tab)) : insertAfterActive(s.tabs, s.active, loaded.tab) }));
    if (old) {
      if (shown === old.id) [view, shown] = [null, null];
      states.delete(old.id);
      set((s) => ({ recentTabs: s.recentTabs.filter((other) => other !== old.id) }));
    }
  }
  activate(id, calm);
}

async function loadComparison(id: string, comparison: Comparison, path: string, preview: boolean): Promise<Loaded> {
  const language = await languageFor(path, null);
  const { repo, right } = comparison;
  const tab: Tab = { ...noFile, id, path, libraryType: null, title: baseName(path), noSource: false, dirty: false, trouble: null, comparison, preview };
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
const isOnDisk = (tab: Tab) => !tab.libraryType && (!tab.comparison || tab.comparison.right.kind === "file");

/** Pixels of context that stay around the place where a program has stopped. */
const CONTEXT = 110;
/** Characters after a place that are on the screen with it. */
const AROUND = 4000;

export function reveal(span: Span, calm = false): void {
  if (!view) return;
  const { doc } = view.state;
  const line = doc.line(Math.min(span.line + 1, doc.lines));
  const column = calm ? line.text.search(/\S|$/) : span.column;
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

export async function close(id: string): Promise<void> {
  await save(id);
  // A file that could not be saved stays open; closing it would lose work.
  if (get().tabs.find((tab) => tab.id === id)?.dirty) return;
  forget(id);
}

function forget(id: string): void {
  clearTimeout(timers.get(id));
  timers.delete(id);
  const { tabs, active, recentTabs } = get();
  const rest = tabs.filter((tab) => tab.id !== id);
  const recent = recentTabs.filter((other) => other !== id);
  if (shown === id) [view, shown] = [null, null];
  states.delete(id);
  const next = active === id ? (recent.find((other) => rest.some((tab) => tab.id === other)) ?? rest.at(-1)?.id ?? null) : active;
  set({ tabs: rest, recentTabs: recent, active: next });
  if (next) show(next);
}

export function closeAll(): void {
  timers.forEach(clearTimeout);
  timers.clear();
  states.clear();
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

export async function save(id: string, force = false): Promise<void> {
  clearTimeout(timers.get(id));
  await saving.get(id);
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab || tab.readOnly || (!tab.dirty && !force) || (tab.trouble && !force)) return;
  const job = write(tab, force).finally(() => saving.delete(id));
  saving.set(id, job);
  await job;
}

async function write(tab: Tab, force: boolean): Promise<void> {
  const state = tab.id === shown ? view?.state : states.get(tab.id)?.state;
  const typed = state?.doc.toString() ?? "";
  // Not while a word is being put together, which a change would break.
  const escape = states.get(tab.id)?.escapes && !(tab.id === shown && view?.composing);
  const text = escape ? escapeTyped(typed) : typed;
  try {
    const expected = force ? null : tab.version;
    const breakpoints = state ? breakpointLines(state) : null;
    const { path, encoding, lineEnds } = tab;
    const version = await call("fs.write", { project: projectId(), path, text, encoding, lineEnds, expected, breakpoints });
    if (text !== typed && textOf(tab.id) === typed) replaceText(tab.id, text, false);
    changeTab(tab.id, { version, trouble: null, dirty: textOf(tab.id) !== text });
    // The same file can be open in a comparison too.
    for (const other of get().tabs) if (other.id !== tab.id && other.path === tab.path && isOnDisk(other)) void refresh(other.id);
    if (extensionOf(tab.path) === "java") savedListeners.forEach((listener) => listener(tab.path));
  } catch (e) {
    if (e instanceof HostFailure && e.code === "conflict") changeTab(tab.id, { trouble: "conflict" });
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
    await refreshAll(done.files, true);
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
  await saving.get(id);
  const tab = get().tabs.find((other) => other.id === id);
  if (!tab) return;
  try {
    const file = await call("fs.read", { project: projectId(), path: tab.path });
    const now = get().tabs.find((other) => other.id === id);
    if (!now || file.version === now.version) return;
    if (file.text === textOf(id)) changeTab(id, { ...factsOf(file), dirty: false, trouble: null });
    else if (now.dirty) changeTab(id, { trouble: "conflict" });
    else take(id, file, apart);
  } catch (e) {
    if (e instanceof HostFailure && e.code === "notFound") changeTab(id, { trouble: "deleted", dirty: true });
    else report(e);
  }
}

/**
 * Replaces only what differs, so the cursor and the undo history survive. A
 * change `apart` is undone in another way, and is no part of that history.
 */
function take(id: string, file: TextFile, apart = false): void {
  replaceText(id, file.text, !apart);
  const entry = states.get(id);
  if (entry) states.set(id, { ...entry, escapes: writtenEscaped(file.path, file.text) });
  changeTab(id, { ...factsOf(file), dirty: false, trouble: null });
}

/** Replaces only what differs, as if the file had been changed on disk. */
function replaceText(id: string, text: string, remember: boolean): void {
  const entry = states.get(id);
  const state = id === shown && view ? view.state : entry?.state;
  if (!state) return;
  const changes = diff(state.doc.toString(), text, { scanLimit: 400, timeout: 60 }).map(({ fromA, toA, fromB, toB }) => ({ from: fromA, to: toA, insert: text.slice(fromB, toB) }));
  const change = { changes, annotations: [fromDisk, Transaction.userEvent.of("reload"), Transaction.addToHistory.of(remember)] };
  if (id === shown && view) view.dispatch(change);
  else if (entry) states.set(id, { ...entry, state: state.update(change).state });
}

/** Shows the resource bundle of a file in place of its text, or the text again. */
export async function showBundle(id: string, on: boolean): Promise<void> {
  if (on) await save(id);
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
  const file = await call("fs.read", { project: projectId(), path: tab.path });
  take(id, file);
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
