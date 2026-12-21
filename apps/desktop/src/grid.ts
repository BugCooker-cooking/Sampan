// What one can do with a table of rows, apart from how it looks: choose cells,
// change them, sort, and take rows along to other programs.

import type { Cell } from "./bindings/Cell";
import type { ColumnValue } from "./bindings/ColumnValue";
import type { RowEdit } from "./bindings/RowEdit";
import type { RowField } from "./bindings/RowField";
import type { Sense } from "./bindings/Sense";

// ---- values --------------------------------------------------------------------

/** The text in a cell, `null` for none. `undefined` if it has not come as a whole. */
export function wholeText(cell: Cell): string | null | undefined {
  return cell === null || typeof cell === "string" ? cell : undefined;
}

/** Whether only the beginning of a value has come. */
export const isCutCell = (cell: Cell | undefined): boolean =>
  cell !== null && typeof cell === "object" && ("text" in cell || ("hex" in cell && cell.size * 2 > cell.hex.length));

const SHOWN = 300;

/** What a cell shows, on one line. */
export function shownText(cell: Cell): string {
  if (cell === null) return "NULL";
  if (typeof cell === "string") return oneLine(cell);
  if ("text" in cell) return `${oneLine(cell.text)}…`;
  if ("error" in cell) return oneLine(cell.error);
  return cell.size === 0 ? "0x" : `0x${cell.hex.slice(0, 48)}${cell.hex.length > 48 || cell.size * 2 > cell.hex.length ? "…" : ""}`;
}

const oneLine = (text: string) => (text.length > SHOWN ? `${text.slice(0, SHOWN)}…` : text).replace(/\r\n?|\n/g, "↵").replace(/\t/g, "⇥");

// ---- changes --------------------------------------------------------------------

/** A row that has been read counts from 0. New ones count from -1 downwards. */
export type RowId = number;
type Values = ReadonlyMap<number, string | null>;

/** What was changed and is not in the database yet. */
export interface Changes {
  cells: ReadonlyMap<RowId, Values>;
  deleted: ReadonlySet<RowId>;
  added: readonly RowId[];
}

export const noChanges: Changes = { cells: new Map(), deleted: new Set(), added: [] };

/** How many rows are changed. */
export const countChanges = ({ cells, deleted, added }: Changes): number =>
  added.length + deleted.size + [...cells.keys()].filter((row) => row >= 0 && !deleted.has(row)).length;

export interface CellEdit {
  row: RowId;
  column: number;
  value: string | null;
}

/** What is in a cell now. */
export function valueAt(rows: readonly Cell[][], { cells }: Changes, row: RowId, column: number): Cell | undefined {
  const changed = cells.get(row);
  if (changed?.has(column)) return changed.get(column);
  return rows[row]?.[column];
}

/** Puts values in. One that is as it was before is no change. */
export function setCells(rows: readonly Cell[][], changes: Changes, edits: readonly CellEdit[]): Changes {
  const cells = new Map(changes.cells);
  for (const { row, column, value } of edits) {
    const values = new Map(cells.get(row));
    const before = rows[row]?.[column];
    if (row >= 0 && before !== undefined && wholeText(before) === value) values.delete(column);
    else values.set(column, value);
    if (values.size > 0) cells.set(row, values);
    else cells.delete(row);
  }
  return { ...changes, cells };
}

/** Adds a row, with the values of another one if there are some. */
export function addRow(changes: Changes, values: Values = new Map()): Changes {
  const row = Math.min(0, ...changes.added) - 1;
  return { ...changes, added: [...changes.added, row], cells: values.size > 0 ? new Map(changes.cells).set(row, values) : changes.cells };
}

/** New rows vanish at once, others once the changes are sent. */
export function deleteRows(changes: Changes, rows: readonly RowId[]): Changes {
  const gone = new Set(rows.filter((row) => row < 0));
  const cells = new Map([...changes.cells].filter(([row]) => !gone.has(row)));
  return { cells, deleted: new Set([...changes.deleted, ...rows.filter((row) => row >= 0)]), added: changes.added.filter((row) => !gone.has(row)) };
}

/** Makes rows as they were before. */
export function restoreRows(changes: Changes, rows: readonly RowId[]): Changes {
  const which = new Set(rows);
  return {
    cells: new Map([...changes.cells].filter(([row]) => !which.has(row))),
    deleted: new Set([...changes.deleted].filter((row) => !which.has(row))),
    added: changes.added.filter((row) => !which.has(row)),
  };
}

/** What tells a row from all others, or `null` if that has not been read as a whole. */
export function keyOf(fields: readonly RowField[], row: readonly Cell[], identity: readonly string[]): ColumnValue[] | null {
  const key: ColumnValue[] = [];
  for (const column of identity) {
    const cell = row[fields.findIndex((field) => field.name === column)];
    const value = cell === undefined ? undefined : wholeText(cell);
    if (value === undefined) return null;
    key.push({ column, value });
  }
  return key.length > 0 ? key : null;
}

/** The changes as the host wants them. Rows go first, so that others can take their place. */
export function editsOf(rows: readonly Cell[][], fields: readonly RowField[], identity: readonly string[], { cells, deleted, added }: Changes): RowEdit[] | null {
  const values = (row: RowId): ColumnValue[] =>
    [...(cells.get(row) ?? [])].sort(([a], [b]) => a - b).map(([column, value]) => ({ column: fields[column]?.name ?? "", value }));
  const edits: RowEdit[] = [];
  const inOrder = (all: Iterable<RowId>) => [...all].sort((a, b) => a - b);
  for (const row of inOrder(deleted)) {
    const key = keyOf(fields, rows[row] ?? [], identity);
    if (!key) return null;
    edits.push({ kind: "delete", key });
  }
  for (const row of inOrder(cells.keys())) {
    if (row < 0 || deleted.has(row)) continue;
    const key = keyOf(fields, rows[row] ?? [], identity);
    if (!key) return null;
    edits.push({ kind: "update", key, values: values(row) });
  }
  for (const row of added) edits.push({ kind: "insert", values: values(row) });
  return edits;
}

/** Where each row is among others. */
export type Places = ReadonlyMap<RowId, RowId>;

/** The rows as they are once the changes are in the database. */
export function applied(rows: readonly Cell[][], { cells, deleted, added }: Changes, columns: number): { rows: Cell[][]; places: Places } {
  const places = new Map<RowId, RowId>();
  const next: Cell[][] = [];
  for (const id of [...rows.keys(), ...added]) {
    if (deleted.has(id)) continue;
    places.set(id, next.length);
    const row = rows[id] ?? Array.from({ length: columns }, (): Cell => null);
    const values = cells.get(id);
    next.push(values ? row.map((cell, i) => (values.has(i) ? (values.get(i) ?? null) : cell)) : row);
  }
  return { rows: next, places };
}

/** Where rows are among those that were read later. One knows them by their keys. */
export function placesIn(rows: readonly Cell[][], later: readonly Cell[][], fields: readonly RowField[], identity: readonly string[]): Places {
  const nameOf = (row: readonly Cell[]): string | null => {
    const key = keyOf(fields, row, identity);
    return key && JSON.stringify(key);
  };
  const found = new Map(later.map((row, i) => [nameOf(row), i] as const));
  found.delete(null);
  const places = new Map<RowId, RowId>();
  rows.forEach((row, i) => {
    const place = found.get(nameOf(row));
    if (place !== undefined) places.set(i, place);
  });
  return places;
}

/** A row that is not in the database yet stays what it is. */
export const placeOf = (places: Places, row: RowId): RowId | undefined => places.get(row) ?? (row < 0 ? row : undefined);

/** The same changes for rows that have come later. What is in them already is no change any more. `sent` are those changes that led to them. */
export function carried(rows: readonly Cell[][], changes: Changes, later: readonly Cell[][], places: Places, sent: Changes = noChanges): Changes {
  const edits = [...sent.cells, ...changes.cells].flatMap(([row, values]) => {
    const place = placeOf(places, row);
    return place === undefined ? [] : [...values.keys()].flatMap((column) => {
      const cell = valueAt(rows, changes, row, column);
      const value = cell === undefined ? undefined : wholeText(cell);
      return value === undefined ? [] : [{ row: place, column, value }];
    });
  });
  const deleted = new Set([...changes.deleted].flatMap((row) => placeOf(places, row) ?? []));
  return setCells(later, { cells: new Map(), deleted, added: changes.added.filter((row) => !places.has(row)) }, edits);
}

/** What is typed, as a value. Nothing means that there is none, where a text cannot be. */
export const typedValue = (text: string, sense: Sense, nullable: boolean): string | null => (text === "" && nullable && sense !== "text" ? null : text);

/** The words that `enum('a','b')` allows. */
export function choicesOf(typeName: string, sense: Sense): string[] {
  if (sense === "flag") return /^bool/i.test(typeName) ? ["true", "false"] : ["1", "0"];
  const list = /^enum\s*\((.*)\)$/is.exec(typeName)?.[1];
  return list ? [...list.matchAll(/'((?:[^']|'')*)'/g)].map((m) => (m[1] ?? "").replace(/''/g, "'")) : [];
}

// ---- choosing --------------------------------------------------------------------

/** A place in the table as it is shown. */
export interface Spot {
  row: number;
  column: number;
}

/** All cells between two corners. `head` is the one that moves, and where one types. */
export interface Selection {
  anchor: Spot;
  head: Spot;
}

export const at = (row: number, column: number): Selection => ({ anchor: { row, column }, head: { row, column } });

export const boundsOf = ({ anchor, head }: Selection) => ({
  top: Math.min(anchor.row, head.row),
  bottom: Math.max(anchor.row, head.row),
  left: Math.min(anchor.column, head.column),
  right: Math.max(anchor.column, head.column),
});

const clamp = (value: number, count: number) => Math.max(0, Math.min(count - 1, value));

/** Moves the cell one is in, or only the corner if the choice grows. */
export function moved(selection: Selection, rows: number, columns: number, size: { rows: number; columns: number }, grows: boolean): Selection {
  const head = { row: clamp(selection.head.row + rows, size.rows), column: clamp(selection.head.column + columns, size.columns) };
  return { anchor: grows ? selection.anchor : head, head };
}

/** To the next cell as one reads, on to the next row at its end. */
export function stepped(selection: Selection, by: 1 | -1, size: { rows: number; columns: number }): Selection {
  const index = clamp(selection.head.row * size.columns + selection.head.column + by, size.rows * size.columns);
  return at(Math.floor(index / size.columns), index % size.columns);
}

// ---- the order --------------------------------------------------------------------

export interface SortBy {
  column: number;
  descending: boolean;
}

const isWhole = /^[+-]?\d+$/;

function compareNumbers(a: string, b: string): number {
  const difference = Number(a) - Number(b);
  if (Number.isNaN(difference)) return a.localeCompare(b);
  // Long numbers look the same once they are rounded.
  if (difference === 0 && a !== b && isWhole.test(a) && isWhole.test(b)) return BigInt(a) < BigInt(b) ? -1 : BigInt(a) > BigInt(b) ? 1 : 0;
  return difference;
}

const sortable = (cell: Cell | undefined): string | null => {
  if (cell === null || cell === undefined) return null;
  if (typeof cell === "string") return cell;
  return "text" in cell ? cell.text : "hex" in cell ? cell.hex : cell.error;
};

/** The rows with a text in them, in an order. Nothing comes first, as in most databases. */
export function ordered(rows: readonly Cell[][], fields: readonly RowField[], sort: readonly SortBy[], filter = ""): RowId[] {
  const looked = filter.trim().toLowerCase();
  const all: RowId[] = [];
  rows.forEach((row, i) => {
    if (!looked || row.some((cell) => cell !== null && shownWhole(cell).toLowerCase().includes(looked))) all.push(i);
  });
  if (sort.length === 0) return all;
  const compare = (a: RowId, b: RowId) => {
    for (const { column, descending } of sort) {
      const [x, y] = [sortable(rows[a]?.[column]), sortable(rows[b]?.[column])];
      const found = x === null || y === null ? Number(x !== null) - Number(y !== null) : fields[column]?.sense === "number" ? compareNumbers(x, y) : x.localeCompare(y);
      if (found !== 0) return descending ? -found : found;
    }
    return a - b;
  };
  return all.sort(compare);
}

const shownWhole = (cell: Cell) => (typeof cell === "string" ? cell : shownText(cell));

/** The order after a click on a column: up, down, and as it was. `adds` keeps the others. */
export function sortedBy<T extends number | string>(sort: readonly { column: T; descending: boolean }[], column: T, adds: boolean): { column: T; descending: boolean }[] {
  const now = sort.find((s) => s.column === column);
  const next = !now ? [{ column, descending: false }] : now.descending ? [] : [{ column, descending: true }];
  if (!adds) return next;
  return now ? sort.flatMap((s) => (s === now ? next : [s])) : [...sort, ...next];
}

// ---- the clipboard -----------------------------------------------------------------

const quoted = (text: string) => (/["\t\r\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text);

/** Rows as spreadsheets understand them. */
export const writeTsv = (rows: readonly (readonly (string | null)[])[]): string => rows.map((row) => row.map((text) => quoted(text ?? "")).join("\t")).join("\n");

/** The rows in a text from a spreadsheet, or from here. */
export function readTsv(text: string): string[][] {
  const rows: string[][] = [[]];
  let value = "";
  let i = 0;
  const end = () => {
    rows.at(-1)?.push(value);
    value = "";
  };
  while (i < text.length) {
    const c = text[i];
    if (c === '"' && value === "" && closes(text, i)) {
      i++;
      while (i < text.length && !(text[i] === '"' && text[i + 1] !== '"')) {
        if (text[i] === '"') i++;
        value += text[i++];
      }
      i++;
    } else if (c === "\t") {
      end();
      i++;
    } else if (c === "\n" || c === "\r") {
      end();
      i += c === "\r" && text[i + 1] === "\n" ? 2 : 1;
      // The last line may end like all others.
      if (i < text.length) rows.push([]);
      else return rows;
    } else {
      value += c;
      i++;
    }
  }
  end();
  return rows;
}

/** Whether the quotes that open here are closed before the next value. */
function closes(text: string, from: number): boolean {
  for (let i = from + 1; i < text.length; i++) {
    if (text[i] !== '"') continue;
    if (text[i + 1] === '"') i++;
    else return i + 1 === text.length || /[\t\r\n]/.test(text[i + 1] ?? "");
  }
  return false;
}

/** Where pasted values go: one value into every chosen cell, more of them from the first on. */
export function pasted(values: readonly (readonly string[])[], selection: Selection, columns: number): { row: number; column: number; text: string }[] {
  const { top, bottom, left, right } = boundsOf(selection);
  const [height, width] = [values.length, Math.max(...values.map((row) => row.length))];
  // A choice that is a multiple of it is filled with it, as spreadsheets do.
  const fills = (bottom - top + 1) % height === 0 && (right - left + 1) % width === 0;
  const [rows, across] = fills ? [bottom - top + 1, right - left + 1] : [height, width];
  const out: { row: number; column: number; text: string }[] = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < across && left + c < columns; c++) {
      const text = values[r % height]?.[c % width];
      if (text !== undefined) out.push({ row: top + r, column: left + c, text });
    }
  }
  return out;
}

// ---- adding up ---------------------------------------------------------------------

const decimal = /^([+-]?)(\d*)(?:\.(\d*))?$/;

/** Adds numbers up as they are written, so that 0.1 and 0.2 make 0.3. `null` if one of them is none. */
export function sumOf(values: readonly string[]): string | null {
  const parts = values.map((value) => decimal.exec(value.trim()));
  if (parts.length === 0 || parts.some((part) => !part || !(part[2] || part[3]))) return null;
  const digits = Math.max(...parts.map((part) => part?.[3]?.length ?? 0));
  let sum = 0n;
  for (const part of parts) {
    const value = BigInt((part?.[2] ?? "") + (part?.[3] ?? "").padEnd(digits, "0") || "0");
    sum += part?.[1] === "-" ? -value : value;
  }
  return scaled(sum, digits);
}

/** The average with two more digits than there are, but no zeros that say nothing. */
export function averageOf(values: readonly string[]): string | null {
  const sum = sumOf(values);
  if (sum === null) return null;
  const digits = (sum.split(".")[1]?.length ?? 0) + 2;
  const whole = BigInt(sum.replace(".", "")) * 100n;
  const count = BigInt(values.length);
  const half = whole < 0n ? -count / 2n : count / 2n;
  return scaled((whole + half) / count, digits).replace(/\.?0+$/, "");
}

function scaled(value: bigint, digits: number): string {
  const text = String(value < 0n ? -value : value).padStart(digits + 1, "0");
  const sign = value < 0n ? "-" : "";
  return digits === 0 ? sign + text : `${sign}${text.slice(0, -digits)}.${text.slice(-digits)}`;
}

// ---- the width ---------------------------------------------------------------------

/** One for a letter, and two for a Chinese one. */
export function unitsOf(text: string): number {
  let units = 0;
  for (const c of text) units += (c.codePointAt(0) ?? 0) > 0x2e7f ? 2 : 1;
  return units;
}

const LETTER = 7.5;
const PADDING = 22;
const SEEN = 60;
export const NARROWEST = 48;
const WIDEST = 320;

/** How wide a column should be for its name, what it is for, and the first of its values. */
export function widthFor(name: string, comment: string, values: readonly Cell[], widest = WIDEST): number {
  const header = Math.max(unitsOf(name) * 7.4 + 24, Math.min(unitsOf(comment), 26) * 6.2);
  const longest = Math.max(0, ...values.slice(0, SEEN).map((cell) => Math.min(unitsOf(shownText(cell)), 200)));
  return Math.round(Math.min(widest, Math.max(NARROWEST, header + PADDING, longest * LETTER + PADDING)));
}

/** Where each column begins, and the end of the last one. */
export function edgesOf(widths: readonly number[]): number[] {
  const edges = [0];
  for (const width of widths) edges.push((edges.at(-1) ?? 0) + width);
  return edges;
}

/** The columns that can be seen between two places. */
export function columnsBetween(edges: readonly number[], from: number, to: number): [number, number] {
  let first = edges.findIndex((edge, i) => i > 0 && edge > from) - 1;
  if (first < 0) first = 0;
  let last = first;
  while (last < edges.length - 1 && (edges[last] ?? 0) < to) last++;
  return [first, last];
}
