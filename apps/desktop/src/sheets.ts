// The rows on the screen: those of a table, and what statements have returned.
// Here is what one sees of them, what one has changed, and how that gets into
// the database. `Grid` draws it.

import { create } from "zustand";
import type { Cell } from "./bindings/Cell";
import type { ColumnValue } from "./bindings/ColumnValue";
import type { DatabaseKind } from "./bindings/DatabaseKind";
import type { ExportFormat } from "./bindings/ExportFormat";
import type { ForeignKey } from "./bindings/ForeignKey";
import type { RowField } from "./bindings/RowField";
import type { RowSet } from "./bindings/RowSet";
import type { TableColumn } from "./bindings/TableColumn";
import type { TableDetail } from "./bindings/TableDetail";
import { connect, readTable, sourceOf } from "./database";
import { beforeClose, onClosed, openTable, tableId } from "./editor/documents";
import {
  addRow, applied, at, averageOf, boundsOf, carried, type Changes, countChanges, deleteRows, editsOf, isCutCell, keyOf, noChanges, ordered, pasted, placeOf, type Places, placesIn, readTsv, restoreRows, type RowId, type Selection, setCells,
  type SortBy, sortedBy, sumOf, typedValue, valueAt, wholeText, widthFor, writeTsv,
} from "./grid";
import { call, HostFailure } from "./host/api";
import { explain, type Key, t } from "./i18n";
import { ask, type Pick as Offer, projectId, report, set, type TablePlace, toast } from "./state";

/** What is being typed into a cell. */
export interface Editing {
  text: string;
  /** As it was. Nothing happens if it stays like that. */
  before: string;
  /** It began with a letter, and not with a look at what is there. */
  isTyped: boolean;
}

/** What is read of a table. Everything else is read once, and sorted here. */
export interface How {
  /** What follows `WHERE` for a table, and a text to look for elsewhere. */
  filter: string;
  sort: SortBy[];
  offset: number;
  /** No more rows than these. 0 is all. */
  limit: number;
}

export interface Sheet extends How {
  id: string;
  source: string;
  kind: DatabaseKind;
  /** It is a table, and not what a statement has returned. */
  isTable: boolean;
  /** The file its statement is in, and what names without a schema mean there. */
  console: string;
  home: string;
  /** The table all rows are from, if there is one. */
  place: TablePlace | null;
  detail: TableDetail | null;
  /** Why nothing can be changed. */
  locked: Key | null;
  fields: RowField[];
  /** What each column is for. */
  comments: string[];
  rows: Cell[][];
  /** There are more rows than these. */
  more: boolean;
  /** The statement that the rows are from. */
  sql: string;
  micros: number;
  /** The rows as they are shown, one after the other. */
  order: RowId[];
  total: number | null;
  isReading: boolean;
  isSending: boolean;
  isCounting: boolean;
  trouble: string | null;
  changes: Changes;
  past: Changes[];
  future: Changes[];
  selection: Selection;
  editing: Editing | null;
  widths: number[];
  /** Somebody has chosen them, so they stay. */
  isSized: boolean;
}

/** How far an export has come. */
export const useExported = create<{ task: number; rows: number }>()(() => ({ task: 0, rows: 0 }));

export const useSheets = create<Record<string, Sheet>>()(() => ({}));
export const sheetOf = (id: string): Sheet | undefined => useSheets.getState()[id];

export function changeSheet(id: string, change: Partial<Sheet> | ((sheet: Sheet) => Partial<Sheet>)): void {
  useSheets.setState((all) => {
    const sheet = all[id];
    return sheet ? { [id]: { ...sheet, ...(typeof change === "function" ? change(sheet) : change) } } : all;
  });
}

export function dropSheets(ids: readonly string[]): void {
  useSheets.setState((all) => Object.fromEntries(Object.entries(all).filter(([id]) => !ids.includes(id))), true);
  ids.forEach((id) => asked.delete(id));
}

export function resetSheets(): void {
  useSheets.setState({}, true);
  asked.clear();
}

const LIMIT = "grid.limit";
export const limits = [100, 500, 1000, 5000] as const;
export const usualLimit = () => Number(localStorage.getItem(LIMIT)) || 500;

export function newSheet(id: string, what: Partial<Sheet> & Pick<Sheet, "source" | "isTable">): Sheet {
  const sheet: Sheet = {
    id, kind: sourceOf(what.source)?.kind ?? "other", console: "", home: "", place: null, detail: null, locked: null, fields: [], comments: [], rows: [], more: false, sql: "", micros: 0,
    filter: "", sort: [], offset: 0, limit: usualLimit(), order: [], total: null, isReading: false, isSending: false, isCounting: false, trouble: null,
    changes: noChanges, past: [], future: [], selection: at(0, 0), editing: null, widths: [], isSized: false, ...what,
  };
  useSheets.setState({ [id]: sheet });
  return sheet;
}

// ---- what is in it ----------------------------------------------------------------

/** The column of the table that a column of the rows is. */
export function columnOf({ detail, fields, isTable }: Sheet, index: number): TableColumn | undefined {
  const field = fields[index];
  // A result can have columns that only look like one of the table.
  if (!field || !detail || (!isTable && !field.table)) return undefined;
  return detail.table.columns.find((column) => column.name === field.name);
}

const orderOf = (sheet: Sheet): RowId[] => {
  const { isTable, rows, fields, sort, filter, changes } = sheet;
  return [...(isTable ? rows.keys() : ordered(rows, fields, sort, filter)), ...changes.added];
};

/** Keeps the chosen cells where they are, as far as there are any. */
function within({ anchor, head }: Selection, rows: number, columns: number): Selection {
  const fit = (value: number, count: number) => Math.max(0, Math.min(count - 1, value));
  return { anchor: { row: fit(anchor.row, rows), column: fit(anchor.column, columns) }, head: { row: fit(head.row, rows), column: fit(head.column, columns) } };
}

const reordered = (sheet: Sheet, change: Partial<Sheet>): Partial<Sheet> => {
  const next = { ...sheet, ...change };
  const order = orderOf(next);
  return { ...change, order, selection: within(next.selection, order.length, next.fields.length) };
};

const widthsFor = (set: Pick<RowSet, "fields" | "rows">, comments: readonly string[]) =>
  set.fields.map((field, i) => widthFor(field.label, comments[i] ?? "", set.rows.slice(0, 60).map((row) => row[i] ?? null)));

/** Columns grow with what is in them, and do not shrink again. Those somebody has set stay. */
const widened = ({ isSized, widths }: Sheet, set: Pick<RowSet, "fields" | "rows">, comments: readonly string[]) =>
  isSized ? widths : widthsFor(set, comments).map((width, i) => Math.max(width, widths[i] ?? 0));

export const hasSameColumns = ({ fields }: Sheet, others: readonly RowField[]): boolean =>
  fields.length > 0 && fields.length === others.length && others.every((field, i) => field.label === fields[i]?.label);

/** Puts rows in the place of others. What was changed in the meantime goes along with its row, and so does what is being typed. */
function replaced(sheet: Sheet, change: Partial<Sheet> & Pick<Sheet, "rows">, places: Places, sent?: Changes): Partial<Sheet> {
  const { editing, selection, order } = sheet;
  const changes = carried(sheet.rows, sheet.changes, change.rows, places, sent);
  const next = reordered(sheet, { ...change, changes, past: countChanges(changes) > 0 ? [noChanges] : [], future: [], editing: null });
  const row = editing ? placeOf(places, order[selection.head.row] ?? 0) : undefined;
  const index = row === undefined ? -1 : (next.order?.indexOf(row) ?? -1);
  return index < 0 ? next : { ...next, editing, selection: at(index, selection.head.column) };
}

/** Puts in what was read. Says so if that leaves no place for something that was changed in the meantime. */
export function fillSheet(id: string, set: RowSet, rest: Partial<Sheet>): void {
  const sheet = sheetOf(id);
  if (!sheet) return;
  const { changes, editing, order, selection } = sheet;
  const next = { ...sheet, ...rest };
  const change = { ...rest, fields: set.fields, rows: set.rows, more: set.more };
  const isSame = hasSameColumns(sheet, set.fields);
  const touched = new Set(changes.cells.keys());
  const typedIn = order[selection.head.row];
  if (editing && typedIn !== undefined) touched.add(typedIn);
  const places: Places = touched.size + changes.deleted.size > 0 ? placesIn(sheet.rows, set.rows, sheet.fields, next.detail?.identity ?? []) : new Map();
  changeSheet(id, isSame ? replaced(next, { ...change, widths: widened(sheet, set, next.comments) }, places) : reordered(next, {
    ...change, changes: noChanges, past: [], future: [], editing: null, widths: widthsFor(set, next.comments), selection: at(0, 0), isSized: false, sort: next.isTable ? next.sort : [],
  }));
  const lost = [...touched].filter((row) => !isSame || placeOf(places, row) === undefined).length;
  if (lost > 0) toast(t("grid.lost", { count: lost }), true);
}

/** Takes in what the columns are for, which is known a moment later. */
export function commentSheet(id: string, comments: string[]): void {
  changeSheet(id, (sheet) => ({ comments, widths: widened(sheet, sheet, comments) }));
}

const commentsOf = (detail: TableDetail | null, fields: readonly RowField[]): string[] =>
  fields.map((field) => detail?.table.columns.find((column) => column.name === field.name)?.comment ?? "");

/** Why the rows of a table cannot be changed. */
export function lockOf(source: string, detail: TableDetail | null): Key | null {
  if (sourceOf(source)?.readOnly) return "grid.locked.readOnly";
  if (!detail) return "grid.locked.unknown";
  if (detail.table.kind === "view") return "grid.locked.view";
  if (!detail.isEditable) return "grid.locked.kind";
  return detail.identity.length === 0 ? "grid.locked.noKey" : null;
}

// ---- tables -----------------------------------------------------------------------

/** What is being read of a table. Whatever somebody wants in the meantime is wanted on top of it. */
const asked = new Map<string, How>();
type Wish = Partial<How> | ((now: How) => Partial<How>);

/** Makes sure that a table has been read. */
export function prepareTable(place: TablePlace, filter = ""): void {
  const id = tableId(place);
  if (sheetOf(id)) return;
  newSheet(id, { source: place.source, isTable: true, place, filter });
  void readRows(id).catch(report);
}

/** Shows the rows of a table, perhaps only some of them. */
export function showTable(place: TablePlace, filter?: string): void {
  const isNew = !sheetOf(tableId(place));
  prepareTable(place, filter);
  openTable(place);
  if (!isNew && filter !== undefined) void readRows(tableId(place), { filter, offset: 0, sort: [] }).catch(report);
}

/** Reads the rows of a table, perhaps others than before. */
export async function readRows(id: string, wish: Wish = {}): Promise<void> {
  if (await settled(id)) await fetchRows(id, wish);
}

async function fetchRows(id: string, wish: Wish = {}): Promise<void> {
  const sheet = sheetOf(id);
  if (!sheet?.place) return;
  const { place } = sheet;
  const now = asked.get(id) ?? sheet;
  const next: How = { filter: now.filter, sort: now.sort, offset: now.offset, limit: now.limit, ...(typeof wish === "function" ? wish(now) : wish) };
  asked.set(id, next);
  changeSheet(id, { isReading: true, trouble: null });
  try {
    if (!(await connect(place.source))) return changeSheet(id, { isReading: false, trouble: t("grid.notConnected") });
    const sort = next.sort.map(({ column, descending }) => ({ column: sheet.fields[column]?.name ?? "", descending }));
    const [detail, found] = await Promise.all([
      readTable(place).catch(() => sheet.detail),
      call("database.rows", { project: projectId(), source: place.source, schema: place.schema, table: place.name, filter: next.filter, sort, offset: next.offset, limit: next.limit }),
    ]);
    if (asked.get(id) !== next) return;
    const { set, sql, micros } = found;
    // The last page tells how many rows there are.
    const isEnd = !set.more && (set.rows.length > 0 || next.offset === 0);
    const total = isEnd ? next.offset + set.rows.length : next.filter === sheet.filter ? sheet.total : null;
    fillSheet(id, set, { ...next, kind: sourceOf(place.source)?.kind ?? sheet.kind, detail, comments: commentsOf(detail, set.fields), locked: lockOf(place.source, detail), sql, micros, total, isReading: false });
  } catch (e) {
    if (asked.get(id) === next) changeSheet(id, { isReading: false, trouble: explain(e) });
  } finally {
    if (asked.get(id) === next) asked.delete(id);
  }
}

type Again = (id: string) => Promise<unknown>;
let runAgain: Again = async () => {};
/** Says how the rows of a statement are read again. What was changed in them is not asked about. */
export const onReadAgain = (again: Again) => void (runAgain = again);

const fetchAgain = (id: string): Promise<unknown> => (sheetOf(id)?.isTable ? fetchRows(id) : runAgain(id));

/** Reads the same rows again. */
export async function readAgain(id: string): Promise<void> {
  if (await settled(id)) await fetchAgain(id);
}

export function sortSheet(id: string, next: (now: SortBy[]) => SortBy[]): void {
  if (sheetOf(id)?.isTable) void readRows(id, ({ sort }) => ({ sort: next(sort), offset: 0 })).catch(report);
  else changeSheet(id, (sheet) => reordered(sheet, { sort: next(sheet.sort) }));
}

export const sortByColumn = (id: string, column: number, adds: boolean) => sortSheet(id, (now) => sortedBy(now, column, adds));

/** Whether something in it is not in the database yet. */
export const isTouched = (id: string): boolean => {
  const sheet = sheetOf(id);
  return sheet !== undefined && (sheet.editing !== null || countChanges(sheet.changes) > 0);
};

/** Shows only some of the rows. */
export function filterSheet(id: string, filter: string): void {
  const sheet = sheetOf(id);
  if (!sheet) return;
  if (sheet.isTable) void readRows(id, { filter: filter.trim(), offset: 0 }).catch(report);
  else changeSheet(id, (s) => reordered(s, { filter, editing: null }));
}

export function limitSheet(id: string, limit: number): void {
  if (limit > 0) localStorage.setItem(LIMIT, String(limit));
  void readRows(id, { limit, offset: 0 }).catch(report);
}

/** What has to be read for all rows, and not only those that are shown. */
export const wholeOf = ({ source, place, home, isTable, filter, sort, fields }: Sheet) => ({
  source, schema: isTable ? (place?.schema ?? "") : home, table: place?.name ?? "", filter: isTable ? filter : "", offset: 0, limit: 0,
  sort: isTable ? sort.map(({ column, descending }) => ({ column: fields[column]?.name ?? "", descending })) : [],
});

/** Counts all rows, also those that are not shown. */
export async function countRows(id: string): Promise<void> {
  const sheet = sheetOf(id);
  if (!sheet || sheet.isCounting) return;
  const { filter, isTable, sql } = sheet;
  changeSheet(id, { isCounting: true });
  try {
    const request = { project: projectId(), ...wholeOf(sheet) };
    const total = await call("database.count", isTable ? request : { ...request, query: sql });
    changeSheet(id, (now) => (now.filter === filter && now.sql === sql ? { total } : {}));
  } finally {
    changeSheet(id, { isCounting: false });
  }
}

// ---- changes ------------------------------------------------------------------------

/** Takes a step that can be undone. */
function step(id: string, next: (changes: Changes, sheet: Sheet) => Changes): void {
  changeSheet(id, (sheet) => {
    const changes = next(sheet.changes, sheet);
    return changes === sheet.changes ? {} : reordered(sheet, { changes, past: [...sheet.past.slice(-99), sheet.changes], future: [] });
  });
}

export const undo = (id: string) =>
  changeSheet(id, (sheet) => {
    const changes = sheet.past.at(-1);
    return changes ? reordered(sheet, { changes, past: sheet.past.slice(0, -1), future: [sheet.changes, ...sheet.future] }) : {};
  });

export const redo = (id: string) =>
  changeSheet(id, (sheet) => {
    const [changes, ...future] = sheet.future;
    return changes ? reordered(sheet, { changes, past: [...sheet.past, sheet.changes], future }) : {};
  });

/** Why the values of a column cannot be changed. */
export function whyNot(sheet: Sheet, index: number): Key | null {
  if (sheet.locked) return sheet.locked;
  const column = columnOf(sheet, index);
  return !column ? "grid.locked.expression" : column.computed ? "grid.locked.computed" : null;
}

interface Typed {
  /** Where it is shown, and not where it was read. */
  row: number;
  column: number;
  value: string | null;
}

/** Puts values into cells, as far as that is possible. Says why not, if none can be changed. */
export function write(id: string, cells: readonly Typed[]): void {
  const sheet = sheetOf(id);
  if (!sheet) return;
  let why: Key | null = null;
  const edits = cells.flatMap(({ row, column, value }) => {
    const reason = whyNot(sheet, column) ?? (sheet.fields[column]?.sense === "binary" && value !== null ? "grid.locked.binary" : null);
    if (reason) why = reason;
    const target = sheet.order[row];
    return reason || target === undefined || sheet.changes.deleted.has(target) ? [] : [{ row: target, column, value }];
  });
  if (edits.length === 0) return why ? toast(t(why)) : undefined;
  step(id, (changes) => setCells(sheet.rows, changes, edits));
}

/** The chosen cells, row by row. */
export function chosenCells({ selection }: Sheet): { row: number; column: number }[] {
  const { top, bottom, left, right } = boundsOf(selection);
  const cells = [];
  for (let row = top; row <= bottom; row++) for (let column = left; column <= right; column++) cells.push({ row, column });
  return cells;
}

export const chosenRows = ({ selection, order }: Sheet): RowId[] => {
  const { top, bottom } = boundsOf(selection);
  return order.slice(top, bottom + 1);
};

/** What is in a cell that is shown. */
export function cellAt({ order, rows, changes }: Sheet, row: number, column: number): Cell | undefined {
  const id = order[row];
  return id === undefined ? undefined : valueAt(rows, changes, id, column);
}

/** Empties the chosen cells: nothing where there can be nothing, and otherwise an empty text. */
export function clearCells(id: string): void {
  const sheet = sheetOf(id);
  if (!sheet) return;
  write(id, chosenCells(sheet).map((cell) => ({ ...cell, value: columnOf(sheet, cell.column)?.nullable === false ? "" : null })));
}

export function setNull(id: string): void {
  const sheet = sheetOf(id);
  if (!sheet) return;
  const cells = chosenCells(sheet);
  const isNeeded = cells.every(({ column }) => columnOf(sheet, column)?.nullable === false);
  if (isNeeded && !sheet.locked) return toast(t("grid.notNull"));
  write(id, cells.filter(({ column }) => columnOf(sheet, column)?.nullable !== false).map((cell) => ({ ...cell, value: null })));
}

function mayAdd(sheet: Sheet | undefined): sheet is Sheet {
  if (sheet?.locked) toast(t(sheet.locked));
  return sheet !== undefined && !sheet.locked && sheet.fields.length > 0;
}

const goToEnd = (id: string) => changeSheet(id, ({ order, selection }) => ({ selection: at(order.length - 1, selection.head.column) }));

export function insertRow(id: string): void {
  if (!mayAdd(sheetOf(id))) return;
  step(id, (changes) => addRow(changes));
  // Where one begins to type: at the first column that does not fill itself.
  changeSheet(id, (sheet) => {
    const first = sheet.fields.findIndex((_, i) => {
      const column = columnOf(sheet, i);
      return column && !column.counts && !column.computed;
    });
    return { selection: at(sheet.order.length - 1, Math.max(0, first)) };
  });
}

/** Adds rows with the values of the chosen ones, except for what the database fills in. */
export function cloneRows(id: string): void {
  const sheet = sheetOf(id);
  if (!mayAdd(sheet)) return;
  let missing = 0;
  step(id, (changes) =>
    chosenRows(sheet).reduce((now, row) => {
      const values = new Map<number, string | null>();
      sheet.fields.forEach((_, i) => {
        const [column, cell] = [columnOf(sheet, i), valueAt(sheet.rows, sheet.changes, row, i)];
        const value = cell === undefined ? undefined : wholeText(cell);
        if (!column || column.counts || column.computed) return;
        if (value !== undefined) values.set(i, value);
        else if (cell !== undefined) missing++;
      });
      return addRow(now, values);
    }, changes),
  );
  if (missing > 0) toast(t("grid.clonedCut", { count: missing }));
  goToEnd(id);
}

export function removeRows(id: string): void {
  const sheet = sheetOf(id);
  if (mayAdd(sheet)) step(id, (changes) => deleteRows(changes, chosenRows(sheet)));
}

/** Makes the chosen rows as they were. */
export function restore(id: string): void {
  const sheet = sheetOf(id);
  if (sheet) step(id, (changes) => restoreRows(changes, chosenRows(sheet)));
}

export const restoreAll = (id: string) => step(id, (changes) => (countChanges(changes) === 0 ? changes : noChanges));

function editsFor({ rows, fields, detail, changes }: Sheet) {
  return editsOf(rows, fields, detail?.identity ?? [], changes);
}

/** Waits until a sheet is through with something. */
async function quiet(id: string, ...busy: ("isReading" | "isSending")[]): Promise<void> {
  while (busy.some((what) => sheetOf(id)?.[what])) {
    await new Promise<void>((done) => {
      const stop = useSheets.subscribe(() => {
        stop();
        done();
      });
    });
  }
}

/** Sends the changes to the database, all of them or none. Says whether that has worked. */
export async function submit(id: string, readsAgain = true): Promise<boolean> {
  commitEditing(id);
  // Other rows must not come in the middle of it, and nothing is sent twice.
  await quiet(id, "isReading", "isSending");
  const sheet = sheetOf(id);
  if (!sheet?.place) return false;
  const { changes: sent } = sheet;
  const count = countChanges(sent);
  if (count === 0) return true;
  const edits = editsFor(sheet);
  if (!edits) {
    toast(t("grid.cutKey"), true);
    return false;
  }
  const { source, schema, name } = sheet.place;
  changeSheet(id, { isSending: true, trouble: null });
  try {
    await call("database.edit", { project: projectId(), source, schema, table: name, edits, preview: false });
  } catch (e) {
    changeSheet(id, { isSending: false, trouble: explain(e) });
    return false;
  }
  changeSheet(id, (now) => {
    const { rows, places } = applied(now.rows, sent, now.fields.length);
    return { ...replaced(now, { rows }, places, sent), isSending: false, total: now.total === null ? null : now.total + sent.added.length - sent.deleted.size };
  });
  toast(t("grid.sent", { count }), false, null, "grid.sent");
  // One goes on typing while the database fills in what it knows better.
  if (readsAgain) await fetchAgain(id);
  return true;
}

/** Shows the statements for the changes. */
export async function preview(id: string): Promise<void> {
  commitEditing(id);
  const sheet = sheetOf(id);
  const edits = sheet && editsFor(sheet);
  if (!sheet?.place || !edits) return toast(t("grid.cutKey"), true);
  if (edits.length === 0) return;
  const { source, schema, name } = sheet.place;
  const statements = await call("database.edit", { project: projectId(), source, schema, table: name, edits, preview: true });
  const accept = { label: t("grid.submit"), run: () => void submit(id).catch(report) };
  set({ dialog: { kind: "text", title: t("grid.previewTitle", { count: statements.length }), text: statements.map((text) => `${text};`).join("\n"), language: "sql", database: sheet.kind, accept } });
}

/** Asks what to do with changes before they would be lost. Says whether one can go on. */
export async function settled(id: string): Promise<boolean> {
  await quiet(id, "isSending");
  commitEditing(id);
  const sheet = sheetOf(id);
  const count = sheet ? countChanges(sheet.changes) : 0;
  if (!sheet || count === 0) return true;
  const answer = await ask<string>((done) => ({
    kind: "choice", title: t("grid.unsent", { count }), text: t("grid.unsentText", { name: sheet.place?.name ?? "" }), done,
    choices: [{ id: "drop", label: t("grid.drop"), look: "danger" }, { id: "submit", label: t("grid.submit"), look: "primary" }],
  }));
  if (answer === "submit") return submit(id, false);
  if (answer !== "drop") return false;
  changeSheet(id, (s) => reordered(s, { changes: noChanges, past: [], future: [] }));
  return true;
}

/** Called once, when everything has been loaded. */
export function startSheets(): void {
  beforeClose((tab) => (tab.table ? settled(tab.id) : Promise.resolve(true)));
  onClosed((tab) => tab.table && dropSheets([tab.id]));
}

// ---- typing --------------------------------------------------------------------------

/** Begins to change the cell one is in. With a text, that takes the place of what is there. */
export function startEditing(id: string, typed?: string): void {
  const sheet = sheetOf(id);
  if (!sheet || sheet.editing || sheet.order.length === 0) return;
  const { row, column } = sheet.selection.head;
  const why = whyNot(sheet, column) ?? (sheet.fields[column]?.sense === "binary" ? "grid.locked.binary" : null);
  if (why) return toast(t(why));
  const target = sheet.order[row];
  if (target === undefined || sheet.changes.deleted.has(target)) return;
  const cell = cellAt(sheet, row, column);
  const text = cell === undefined ? "" : wholeText(cell);
  // A line is too short for it.
  if (typed === undefined && (text === undefined || (text !== null && /[\r\n]/.test(text)) || (text?.length ?? 0) > 400)) return showValue(id);
  changeSheet(id, { editing: { text: typed ?? text ?? "", before: text ?? "", isTyped: typed !== undefined }, selection: at(row, column) });
}

export const changeEditing = (id: string, text: string) => changeSheet(id, ({ editing }) => (editing ? { editing: { ...editing, text } } : {}));
export const stopEditing = (id: string) => changeSheet(id, { editing: null });

/** Takes over what was typed. */
export function commitEditing(id: string): void {
  const sheet = sheetOf(id);
  if (!sheet?.editing) return;
  const { editing, selection } = sheet;
  changeSheet(id, { editing: null });
  if (editing.text === editing.before && !editing.isTyped) return;
  const { row, column } = selection.head;
  write(id, [{ row, column, value: typedValue(editing.text, sheet.fields[column]?.sense ?? "text", columnOf(sheet, column)?.nullable ?? true) }]);
}

/** Shows the whole value of a cell, with room for long ones. */
export function showValue(id: string): void {
  const sheet = sheetOf(id);
  if (sheet && sheet.order.length > 0) set({ dialog: { kind: "value", sheet: id, ...sheet.selection.head } });
}

/** A value as a whole, asked for if only its beginning has come. */
export async function wholeValue(id: string, row: number, column: number): Promise<Cell> {
  const sheet = sheetOf(id);
  const cell = sheet && cellAt(sheet, row, column);
  if (!sheet || cell === undefined) return null;
  const isCut = isCutCell(cell);
  const key = keyOf(sheet.fields, sheet.rows[sheet.order[row] ?? -1] ?? [], sheet.detail?.identity ?? []);
  if (!isCut || !sheet.place || !key) return cell;
  const { source, schema, name } = sheet.place;
  return call("database.value", { project: projectId(), source, schema, table: name, column: sheet.fields[column]?.name ?? "", key });
}

// ---- the clipboard --------------------------------------------------------------------

/** What was copied here last. A text alone would not tell nothing from an empty text. */
let copied: { text: string; values: (string | null)[][] } = { text: "", values: [] };

/** The chosen cells as a text for spreadsheets. */
export function copyText(id: string): string {
  const sheet = sheetOf(id);
  if (!sheet) return "";
  const { top, bottom, left, right } = boundsOf(sheet.selection);
  let cut = 0;
  const textOf = (cell: Cell | undefined): string | null => {
    if (cell === undefined || cell === null) return null;
    if (typeof cell === "string") return cell;
    if ("error" in cell) return "";
    if (isCutCell(cell)) cut++;
    return "text" in cell ? cell.text : `0x${cell.hex}`;
  };
  const values: (string | null)[][] = [];
  for (let row = top; row <= bottom; row++) {
    const line = [];
    for (let column = left; column <= right; column++) line.push(textOf(cellAt(sheet, row, column)));
    values.push(line);
  }
  // A single value is wanted as it is.
  const text = top === bottom && left === right ? (values[0]?.[0] ?? "") : writeTsv(values);
  copied = { text, values };
  if (cut > 0) toast(t("grid.copiedCut", { count: cut }));
  return text;
}

/** Copies the chosen cells as code, or in another format. */
export async function copyAs(id: string, format: ExportFormat): Promise<void> {
  const sheet = sheetOf(id);
  if (!sheet) return;
  const { top, bottom, left, right } = boundsOf(sheet.selection);
  const rows: Cell[][] = [];
  for (let row = top; row <= bottom; row++) {
    const line: Cell[] = [];
    for (let column = left; column <= right; column++) line.push(cellAt(sheet, row, column) ?? null);
    rows.push(line);
  }
  const text = await call("database.copy", {
    project: projectId(), kind: sheet.kind, format, withNames: true, target: sheet.place?.name ?? "table_name", fields: sheet.fields.slice(left, right + 1), rows,
  });
  await navigator.clipboard.writeText(text);
  const cut = rows.flat().filter(isCutCell).length;
  toast(cut > 0 ? t("grid.copiedCut", { count: cut }) : t("grid.copied", { count: rows.length }), false, null, "grid.copied");
}

const formatNames: readonly [ExportFormat, string][] = [["insert", "SQL INSERT"], ["tsv", "TSV"], ["csv", "CSV"], ["json", "JSON"], ["markdown", "Markdown"]];

export function pickCopy(id: string, x: number, y: number): void {
  const items = formatNames.map(([format, name]): Offer => ({ label: name, detail: t(`grid.format.${format}` as Key), run: () => copyAs(id, format) }));
  set({ dialog: { kind: "pick", x, y, title: t("grid.copyAs"), items } });
}

/** Puts a text from the clipboard in. Rows that have no place are added. */
export function paste(id: string, text: string): void {
  const sheet = sheetOf(id);
  if (!sheet || !mayAdd(sheet) || !text) return;
  const isOurs = text === copied.text;
  // What one has in one's hand is one value if it goes into one cell from one cell.
  const values: (string | null)[][] = isOurs ? copied.values : readTsv(text);
  const texts = values.map((row) => row.map((value) => value ?? ""));
  const places = pasted(texts, sheet.selection, sheet.fields.length);
  const missing = Math.max(0, ...places.map((place) => place.row + 1)) - sheet.order.length;
  if (missing > 0) step(id, (changes) => Array.from({ length: missing }).reduce<Changes>((now) => addRow(now), changes));
  const { top, left } = boundsOf(sheet.selection);
  const [height, width] = [values.length, Math.max(...values.map((row) => row.length))];
  write(id, places.map(({ row, column, text: typed }) => {
    const isNothing = isOurs && values[(row - top) % height]?.[(column - left) % width] === null;
    const found = columnOf(sheet, column);
    const value = isNothing && found?.nullable !== false ? null : typedValue(typed, sheet.fields[column]?.sense ?? "text", found?.nullable ?? true);
    return { row, column, value };
  }));
  const last = places.at(-1);
  if (last) changeSheet(id, { selection: { anchor: { row: Math.max(top, last.row), column: Math.max(left, last.column) }, head: { row: top, column: left } } });
}

// ---- what is chosen -----------------------------------------------------------------------

const MOST_ADDED = 200_000;

/** How many values are chosen, and what they add up to. */
export function summaryOf(sheet: Sheet): { count: number; sum: string | null; average: string | null } | null {
  const { top, bottom, left, right } = boundsOf(sheet.selection);
  const count = (bottom - top + 1) * (right - left + 1);
  if (count < 2 || count > MOST_ADDED || sheet.order.length === 0) return null;
  const numbers: string[] = [];
  let isNumeric = true;
  for (let column = left; column <= right; column++) {
    if (sheet.fields[column]?.sense !== "number") isNumeric = false;
    for (let row = top; isNumeric && row <= bottom; row++) {
      const cell = cellAt(sheet, row, column);
      if (typeof cell === "string") numbers.push(cell);
    }
  }
  const sum = isNumeric && numbers.length > 0 ? sumOf(numbers) : null;
  return { count, sum, average: sum === null ? null : averageOf(numbers) };
}

/** Shows only the rows with the same value, or only others. */
export async function filterByCell(id: string, not: boolean): Promise<void> {
  const sheet = sheetOf(id);
  if (!sheet?.place) return;
  const { row, column } = sheet.selection.head;
  const value = wholeText(cellAt(sheet, row, column) ?? null);
  const field = sheet.fields[column];
  if (!field || value === undefined) return toast(t("grid.tooLong"));
  const { source, schema, name } = sheet.place;
  const condition = await call("database.condition", { project: projectId(), source, schema, table: name, values: [{ column: field.name, value }], not });
  // What was there before stays a condition.
  const before = /\bor\b/i.test(sheet.filter) ? `(${sheet.filter})` : sheet.filter;
  await readRows(id, { filter: before ? `${before} AND ${condition}` : condition, offset: 0 });
}

/** The rows of other tables that belong to the one that is chosen. */
export function relatedTo(sheet: Sheet, column?: number): { link: ForeignKey; values: ColumnValue[]; isHere: boolean }[] {
  const { detail, order, rows, selection, fields } = sheet;
  const row = rows[order[selection.head.row] ?? -1];
  if (!detail || !row) return [];
  const valuesOf = (from: readonly string[], to: readonly string[]): ColumnValue[] | null => {
    const values = from.map((name, i) => {
      const cell = row[fields.findIndex((field) => field.name === name)];
      const value = cell === undefined ? undefined : wholeText(cell);
      return typeof value === "string" ? { column: to[i] ?? "", value } : null;
    });
    return values.every((value) => value !== null) ? values : null;
  };
  const name = column === undefined ? undefined : fields[column]?.name;
  const foreign = detail.keys.foreign.filter((link) => name === undefined || link.columns.includes(name)).map((link) => ({ link, values: valuesOf(link.columns, link.to), isHere: true }));
  // In these, the columns are those of the other table.
  const referring = name === undefined ? detail.keys.referring.map((link) => ({ link, values: valuesOf(link.to, link.columns), isHere: false })) : [];
  return [...foreign, ...referring].flatMap(({ link, values, isHere }) => (values ? [{ link, values, isHere }] : []));
}

export async function openRelated(id: string, { link, values }: { link: ForeignKey; values: ColumnValue[] }): Promise<void> {
  const source = sheetOf(id)?.source;
  if (!source) return;
  const filter = await call("database.condition", { project: projectId(), source, schema: link.schema, table: link.table, values, not: false });
  showTable({ source, schema: link.schema, name: link.table }, filter);
}

/** Goes to the rows that belong to this one. If there are several kinds, one can choose. */
export function pickRelated(id: string, x: number, y: number): void {
  const sheet = sheetOf(id);
  const related = sheet ? relatedTo(sheet) : [];
  const [first] = related;
  if (!first) return toast(t("grid.noRelated"));
  if (related.length === 1) return void openRelated(id, first).catch(report);
  const items = related.map((one, i): Offer => ({
    label: one.link.table, detail: `${one.values.map((value) => `${value.column} = ${value.value}`).join(", ")}`,
    separated: i > 0 && !one.isHere && related[i - 1]?.isHere === true, run: () => openRelated(id, one),
  }));
  set({ dialog: { kind: "pick", x, y, title: t("grid.related"), items } });
}

/** Whether a failure only says that somebody has stopped it. */
export const isCancelled = (e: unknown) => e instanceof HostFailure && e.code === "cancelled";
