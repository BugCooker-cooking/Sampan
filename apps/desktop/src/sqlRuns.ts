// Runs the statements of a file: which database they go to, what has come of
// them, and the changes that nobody has committed yet. The rows themselves are
// in `sheets.ts`.

import { create } from "zustand";
import type { Text } from "@codemirror/state";
import type { Console } from "./bindings/Console";
import type { DatabaseKind } from "./bindings/DatabaseKind";
import type { FileTarget } from "./bindings/FileTarget";
import type { RowField } from "./bindings/RowField";
import type { SqlDanger } from "./bindings/SqlDanger";
import type { SqlRequest } from "./bindings/SqlRequest";
import type { SqlRun } from "./bindings/SqlRun";
import type { SqlStatement } from "./bindings/SqlStatement";
import { beforeDisconnect, connect, consoleOf, readSchemas, readTable, refreshDatabases, renameConsole, sourceOf, useDatabase } from "./database";
import { beforeClose, onClosed, tell } from "./editor/documents";
import { began, cancelled, ended } from "./editor/sqlMarks";
import { call } from "./host/api";
import { extensionOf } from "./host/platform";
import { explain, type Key, t } from "./i18n";
import { changeSheet, commentSheet, dropSheets, fillSheet, hasSameColumns, isTouched, lockOf, newSheet, onReadAgain, settled, sheetOf } from "./sheets";
import { ask, type Pick as Offer, projectId, report, set, type Tab, type TablePlace, toast } from "./state";
import { statementAt } from "./statements";
import { enabled } from "./tools";

/** One line of what has happened. */
export interface LogEntry {
  id: number;
  at: Date;
  state: "running" | "good" | "bad" | "note";
  sql: string;
  /** What has come of it. */
  text: string;
  /** What the database had to say besides. */
  notes: string[];
  micros: number | null;
  /** The rows it has led to. */
  result: string | null;
}

export interface Result {
  /** The id of its sheet. */
  id: string;
  title: string;
  /** It stays when other statements are run. */
  isPinned: boolean;
}

/** What belongs to one file. */
export interface Runs {
  isOpen: boolean;
  /** `log`, or the id of a result. */
  shown: string;
  results: Result[];
  log: LogEntry[];
  running: { index: number; count: number; since: number; isStopping: boolean } | null;
  /** Changes only count once they are committed. */
  isManual: boolean;
  /** There are some that are not. */
  hasChanges: boolean;
}

interface SqlState {
  /** Where the statements of a file go. `null` is nowhere yet. */
  targets: Record<string, FileTarget | null>;
  runs: Record<string, Runs>;
}

const none: Runs = { isOpen: false, shown: "log", results: [], log: [], running: null, isManual: false, hasChanges: false };
const MOST_ENTRIES = 300;
/** So many rows come at first. */
const FIRST_ROWS = 500;

export const useSql = create<SqlState>()(() => ({ targets: {}, runs: {} }));
export const runsOf = (path: string, s: SqlState = useSql.getState()): Runs => s.runs[path] ?? none;
export const resetSql = () => {
  useSql.setState({ targets: {}, runs: {} }, true);
  requests.clear();
};

export function changeRuns(path: string, change: Partial<Runs> | ((runs: Runs) => Partial<Runs>)): void {
  useSql.setState((s) => {
    const now = runsOf(path, s);
    return { runs: { ...s.runs, [path]: { ...now, ...(typeof change === "function" ? change(now) : change) } } };
  });
}

/** Whether a tab shows statements that can be run. */
export const isSql = (tab: Tab | undefined): boolean =>
  tab !== undefined && extensionOf(tab.path) === "sql" && !tab.comparison && !tab.libraryType && enabled("database");

// ---- where they go --------------------------------------------------------------

/** Where the statements of a file go, as far as that is known. */
export const targetOf = (path: string, s: SqlState = useSql.getState()): FileTarget | null => s.targets[path] ?? consoleOf(path)?.target ?? null;

/** Finds out where the statements of a file went the last time. */
export async function readTarget(path: string): Promise<void> {
  if (path in useSql.getState().targets) return;
  if (!useDatabase.getState().list) await refreshDatabases();
  const target = await call("database.target", { project: projectId(), path });
  useSql.setState((s) => (path in s.targets ? s : { targets: { ...s.targets, [path]: target.source ? target : null } }));
}

/** The language of a file: that of its database, or of the only ones there are. */
export function kindOf(path: string): DatabaseKind {
  const target = targetOf(path);
  const source = target && sourceOf(target.source);
  if (source) return source.kind;
  const [first, ...others] = useDatabase.getState().list?.sources ?? [];
  return first && others.every((other) => other.kind === first.kind) ? first.kind : "other";
}

const keepTarget = async (path: string, target: FileTarget) => {
  useSql.setState((s) => ({ targets: { ...s.targets, [path]: target } }));
  await call("database.sendTo", { project: projectId(), path, target });
  // The panel shows it with the console.
  if (consoleOf(path)) await refreshDatabases();
};

/** Sends the statements of a file somewhere else from now on. Says whether that has worked. */
export async function setTarget(path: string, target: FileTarget): Promise<boolean> {
  const before = targetOf(path);
  if (before?.source === target.source && before.schema === target.schema) return true;
  if (before && before.source !== target.source) {
    if (runsOf(path).running || !(await settleChanges(path))) return false;
    await letGo(path, before.source);
  }
  await keepTarget(path, target);
  return true;
}

/** Offers the databases of the project. Resolves to whether there is one now. */
export async function pickTarget(path: string, x: number, y: number): Promise<boolean> {
  if (!useDatabase.getState().list) await refreshDatabases();
  const sources = useDatabase.getState().list?.sources ?? [];
  const now = targetOf(path);
  return new Promise((resolve) => {
    let isChosen = false;
    const items: Offer[] = sources.map((source) => ({
      label: source.name, detail: source.product + (source.id === now?.source ? "  ✓" : ""),
      run: () => {
        isChosen = true;
        return setTarget(path, { source: source.id, schema: source.id === now?.source ? now.schema : "" }).then(async (ok) => {
          resolve(ok);
          if (ok && sourceOf(source.id)?.connection && !useDatabase.getState().inside[source.id]) await readSchemas(source.id);
        });
      },
    }));
    items.push({ label: t("database.add"), separated: items.length > 0, run: () => set({ dialog: { kind: "source", source: null } }) });
    set({ dialog: { kind: "pick", x, y, title: t("sql.pickSource"), items, onClose: () => queueMicrotask(() => isChosen || resolve(false)) } });
  });
}

/** Offers the schemas of the database that a file belongs to. */
export async function pickSchema(path: string, x: number, y: number): Promise<void> {
  const target = targetOf(path);
  if (!target || !(await connect(target.source))) return;
  const schemas = (useDatabase.getState().inside[target.source]?.schemas ?? []).filter((schema) => schema.name);
  const now = target.schema || schemas.find((schema) => schema.isHome)?.name;
  // Those in the tree are the ones that matter.
  const sorted = [...schemas.filter((s) => s.isShown), ...schemas.filter((s) => !s.isShown)];
  const firstHidden = sorted.findIndex((s) => !s.isShown);
  const items = sorted.map((schema, i): Offer => ({
    label: schema.name, detail: schema.name === now ? "✓" : "", separated: i > 0 && i === firstHidden,
    run: () => setTarget(path, { source: target.source, schema: schema.name }),
  }));
  if (items.length > 0) set({ dialog: { kind: "pick", x, y, title: t("sql.pickSchema"), items } });
}

// ---- running ---------------------------------------------------------------------

/** How the rows of a result were asked for. */
interface Origin {
  path: string;
  request: SqlRequest;
  /** It can return rows several times over. */
  answer: number;
  isRepeatable: boolean;
}

const requests = new Map<string, Origin>();
/** What was typed for the open places of statements. */
const known = new Map<string, string>();
let lastRun = 0;

export const canRepeat = (result: string) => requests.get(result)?.isRepeatable === true;

/** What an editor has to offer: its text, and where one is in it. */
export interface Source {
  doc: Text;
  selection: { from: number; to: number; head: number };
}

export type Wanted = "here" | "all" | "explain" | readonly { from: number; to: number }[];

async function chosenOf({ doc, selection }: Source, kind: DatabaseKind, wanted: Wanted): Promise<SqlStatement[]> {
  const read = (text: string) => call("database.statements", { project: projectId(), text, kind });
  const { from, to, head } = selection;
  // What is selected is run as it is, even if it is only a part of something.
  if ((wanted === "here" || wanted === "explain") && from < to) {
    const all = (await read(doc.sliceString(from, to))).map((s) => ({ ...s, from: s.from + from, to: s.to + from }));
    return wanted === "explain" ? all.slice(0, 1) : all;
  }
  const all = await read(doc.toString());
  if (wanted === "all") return all;
  if (typeof wanted !== "string") return all.filter((s) => wanted.some((w) => w.from <= s.from && s.from <= w.to));
  const found = statementAt(all, doc, head);
  return found ? [found] : [];
}

const warnings: Record<SqlDanger, Key> = { updatesAll: "sql.updatesAll", deletesAll: "sql.deletesAll", empties: "sql.empties", drops: "sql.drops" };

/** Asks once for everything that cannot be taken back easily. */
async function confirmDangers(doc: Text, chosen: readonly SqlStatement[]): Promise<boolean> {
  const dangerous = chosen.filter((s) => s.danger);
  const [first] = dangerous;
  if (!first?.danger) return true;
  const isOne = dangerous.length === 1;
  const answer = await ask<string>((done) => ({
    kind: "choice", done,
    title: isOne && first.danger ? t(warnings[first.danger], { name: first.target }) : t("sql.dangers", { count: dangerous.length }),
    text: isOne ? undefined : t("sql.dangersText"),
    details: dangerous.map((s) => `${doc.sliceString(s.from, Math.min(s.to, s.from + 2000))};`).join("\n\n"),
    choices: [{ id: "run", label: t("sql.runAnyway"), look: "danger" }],
  }));
  return answer === "run";
}

/** Asks for what goes into the open places. `null` if one has thought better of it. */
async function askValues(chosen: readonly SqlStatement[]): Promise<Record<string, string> | null> {
  const names = [...new Set(chosen.flatMap((s) => s.parameters))];
  if (names.length === 0) return {};
  const answers = await ask<Record<string, string | boolean>>((done) => ({
    kind: "form", title: t("sql.values"), text: t("sql.valuesText"), accept: t("sql.run"), done,
    fields: names.map((name) => ({ name, label: name, value: known.get(name) ?? "", optional: true })),
  }));
  if (!answers) return null;
  const values = Object.fromEntries(names.map((name) => [name, String(answers[name] ?? "")]));
  for (const [name, value] of Object.entries(values)) known.set(name, value);
  return values;
}

/** Runs statements of a file: those that are selected, the one at the cursor, or others. */
export async function runSql(tab: Tab, from: Source, wanted: Wanted, pickAt?: { x: number; y: number }): Promise<void> {
  const { path } = tab;
  if (runsOf(path).running) return toast(t("sql.busy"));
  await readTarget(path);
  if (!targetOf(path)) {
    const bar = document.querySelector(".sql-target")?.getBoundingClientRect();
    const place = pickAt ?? { x: bar?.left ?? innerWidth / 2, y: bar?.bottom ?? 120 };
    if (!(await pickTarget(path, place.x, place.y))) return;
  }
  const target = targetOf(path);
  if (!target || !(await connect(target.source))) return;
  const { doc } = from;
  const chosen = await chosenOf(from, kindOf(path), wanted);
  if (chosen.length === 0) return toast(t(wanted === "all" ? "sql.noStatements" : "sql.nothingHere"));
  const explains = wanted === "explain";
  if (!explains && !(await confirmDangers(doc, chosen))) return;
  const values = await askValues(chosen);
  if (!values) return;
  // What was changed in a result that goes now would be lost.
  const old = runsOf(path).results.filter((result) => !result.isPinned);
  for (const { id } of old) if (!(await settled(id))) return;
  if (runsOf(path).running) return;
  await runAll(tab, target, doc, chosen, values, explains);
}

async function runAll(tab: Tab, target: FileTarget, doc: Text, chosen: readonly SqlStatement[], values: Record<string, string>, explains: boolean): Promise<void> {
  const { path } = tab;
  // They stay until there is something to put in their place.
  let old = runsOf(path).results.filter((result) => !result.isPinned).map((result) => result.id);
  let schema = target.schema;
  let shown: string | null = null;
  let isBroken = false;
  for (const [index, statement] of chosen.entries()) {
    const sql = doc.sliceString(statement.from, statement.to);
    const id = ++lastRun;
    const since = Date.now();
    changeRuns(path, { running: { index, count: chosen.length, since, isStopping: false } });
    note(path, { id, state: "running", sql });
    tell(tab.id, began.of({ id, from: statement.from, to: statement.to }));
    const request: SqlRequest = { source: target.source, console: path, schema, sql, values, rows: FIRST_ROWS, explain: explains };
    const started = performance.now();
    let run: SqlRun;
    try {
      run = await call("database.execute", { project: projectId(), ...request });
    } catch (e) {
      // Not the database had something against it, but the way there.
      const trouble = explain(e);
      amend(path, id, { state: "bad", text: trouble, micros: Math.round((performance.now() - started) * 1000) });
      tell(tab.id, ended.of({ id, look: "failed", trouble }));
      isBroken = true;
      break;
    }
    changeRuns(path, { isManual: run.isManual, hasChanges: run.hasChanges });
    if (run.error) {
      const { message, code, state, isCancelled, at } = run.error;
      const number = [code ? String(code) : "", state].filter(Boolean).join(" / ");
      amend(path, id, { state: "bad", text: isCancelled ? t("sql.stopped") : message, notes: !isCancelled && number ? [t("sql.errorCode", { code: number })] : [], micros: Math.round((performance.now() - started) * 1000) });
      tell(tab.id, isCancelled ? cancelled.of({ id }) : ended.of({ id, look: "failed", trouble: message, at }));
      isBroken = true;
      const left = chosen.length - index - 1;
      if (left > 0) note(path, { id: ++lastRun, state: "note", sql: "", text: t("sql.notRun", { count: left }) });
      break;
    }
    tell(tab.id, ended.of({ id, look: "passed" }));
    const results = takeRows(path, request, run, statement, old);
    if (results.length > 0) old = [];
    amend(path, id, { state: "good", text: outcomeOf(run, statement), notes: run.outcome?.notes ?? [], micros: run.outcome?.micros ?? null, result: results[0] ?? null });
    shown = results.at(-1) ?? shown;
    if (statement.deed === "session" && !explains && run.schema && run.schema !== schema) {
      // `USE` goes for what comes after it, here and the next time.
      schema = run.schema;
      await keepTarget(path, { source: target.source, schema }).catch(report);
    }
    if (runsOf(path).running?.isStopping) break;
  }
  changeRuns(path, { running: null, isOpen: true, shown: isBroken || !shown ? "log" : shown });
}

function outcomeOf({ outcome }: SqlRun, { deed }: SqlStatement): string {
  const texts = (outcome?.answers ?? []).map((answer) => {
    if (answer.kind === "rows") return t(answer.more ? "sql.gotMore" : "sql.got", { count: answer.rows.length });
    return deed === "change" || answer.count > 0 ? t("sql.changed", { count: answer.count }) : "";
  });
  return texts.filter(Boolean).join(", ") || t("sql.done");
}

/** Shows the rows that a statement has returned, in place of the old ones. */
function takeRows(path: string, request: SqlRequest, run: SqlRun, { deed }: SqlStatement, old: readonly string[]): string[] {
  const ids: string[] = [];
  const before = old.flatMap((id) => sheetOf(id) ?? []);
  for (const [answer, set] of (run.outcome?.answers ?? []).entries()) {
    if (set.kind !== "rows") continue;
    const id = `result:${path}:${++lastRun}`;
    // One that was changed while this was running stays next to it.
    if (ids.length === 0) dropResults(path, old.filter((result) => !isTouched(result)));
    ids.push(id);
    requests.set(id, { path, request, answer, isRepeatable: deed === "query" });
    const place = run.table && { source: request.source, schema: run.table.schema, name: run.table.name };
    // The same columns look as they did.
    const { fields = [], widths = [], isSized = false } = before.find((sheet) => hasSameColumns(sheet, set.fields)) ?? {};
    newSheet(id, { source: request.source, isTable: false, console: path, home: run.schema, place, limit: request.rows, locked: "grid.locked.unknown", fields, widths, isSized });
    fillSheet(id, set, { sql: run.sql, micros: run.outcome?.micros ?? 0, total: set.more ? null : set.rows.length });
    void describeSheet(id, path, request.explain).catch(() => {});
    changeRuns(path, ({ results }) => ({ results: [...results, { id, title: titleFor(results, run, set.fields, request.explain), isPinned: false }] }));
  }
  return ids;
}

function titleFor(results: readonly Result[], run: SqlRun, fields: readonly RowField[], explains: boolean): string {
  const tables = new Set(fields.map((field) => field.table).filter(Boolean));
  const name = explains ? t("sql.plan") : run.table?.name ?? (tables.size === 1 ? [...tables][0] : undefined);
  if (!name) {
    let n = 1;
    while (results.some((result) => result.title === t("sql.result", { number: n }))) n++;
    return t("sql.result", { number: n });
  }
  let title = name;
  for (let n = 2; results.some((result) => result.title === title); n++) title = `${name} ${n}`;
  return title;
}

/** Finds out what the columns of a result are for, and whether its rows can be changed. */
async function describeSheet(id: string, path: string, explains: boolean): Promise<void> {
  const sheet = sheetOf(id);
  if (!sheet || explains) return void changeSheet(id, { locked: "grid.locked.plan" });
  const { source, place, fields, home } = sheet;
  const places = new Map<string, TablePlace>();
  for (const field of fields) if (field.table) places.set(`${field.schema}\n${field.table}`, { source, schema: field.schema || home, name: field.table });
  const details = new Map(await Promise.all([...places].slice(0, 12).map(async ([key, at]) => [key, await readTable(at).catch(() => null)] as const)));
  const columnOf = ({ schema, table, name }: RowField) => details.get(`${schema}\n${table}`)?.table.columns.find((column) => column.name === name);
  const comments = fields.map((field) => columnOf(field)?.comment ?? "");
  const detail = place ? await readTable(place).catch(() => null) : null;
  const missing = detail?.identity.some((key) => !fields.some((field) => field.name === key && field.table)) ?? true;
  const locked = runsOf(path).isManual ? "grid.locked.manual" : !place ? "grid.locked.several" : lockOf(source, detail) ?? (missing ? "grid.locked.keyMissing" : null);
  changeSheet(id, { detail, locked });
  if (comments.some(Boolean)) commentSheet(id, comments);
}

/** Runs the query of a result again, perhaps for more rows. */
async function readResult(id: string, rows?: number): Promise<void> {
  const origin = requests.get(id);
  const sheet = sheetOf(id);
  if (!origin || !sheet || !origin.isRepeatable || sheet.isReading) return;
  const { path, answer } = origin;
  if (runsOf(path).running) return toast(t("sql.busy"));
  const request = { ...origin.request, rows: rows ?? sheet.limit };
  changeSheet(id, { isReading: true, trouble: null });
  changeRuns(path, { running: { index: 0, count: 1, since: Date.now(), isStopping: false } });
  try {
    const run = await call("database.execute", { project: projectId(), ...request });
    const set = run.outcome?.answers[answer];
    if (run.error) changeSheet(id, { trouble: run.error.isCancelled ? null : run.error.message });
    else if (set?.kind === "rows") {
      requests.set(id, { ...origin, request });
      fillSheet(id, set, { limit: request.rows, sql: run.sql, micros: run.outcome?.micros ?? 0, total: set.more ? sheet.total : set.rows.length });
    }
  } catch (e) {
    changeSheet(id, { trouble: explain(e) });
  } finally {
    changeSheet(id, { isReading: false });
    changeRuns(path, { running: null });
  }
}

/** Four times as many each time, because the database begins from the start. */
export async function readMore(id: string): Promise<void> {
  if (await settled(id)) await readResult(id, (sheetOf(id)?.limit ?? FIRST_ROWS) * 4);
}

/** Tells the database to give up on what it is doing for a file. */
export async function stopSql(path: string): Promise<void> {
  const target = targetOf(path);
  if (!target || !runsOf(path).running) return;
  changeRuns(path, ({ running }) => ({ running: running && { ...running, isStopping: true } }));
  await call("database.cancel", { project: projectId(), source: target.source, console: path });
}

// ---- what has happened ---------------------------------------------------------------

const note = (path: string, entry: Pick<LogEntry, "id" | "state" | "sql"> & Partial<LogEntry>) =>
  changeRuns(path, ({ log }) => ({ log: [...log.slice(1 - MOST_ENTRIES), { at: new Date(), text: "", notes: [], micros: null, result: null, ...entry }] }));

const amend = (path: string, id: number, change: Partial<LogEntry>) =>
  changeRuns(path, ({ log }) => ({ log: log.map((entry) => (entry.id === id ? { ...entry, ...change } : entry)) }));

export const clearLog = (path: string) => changeRuns(path, { log: [] });

function dropResults(path: string, ids: readonly string[]): void {
  if (ids.length === 0) return;
  changeRuns(path, ({ results, shown }) => {
    const left = results.filter((result) => !ids.includes(result.id));
    return { results: left, shown: ids.includes(shown) ? left.at(-1)?.id ?? "log" : shown };
  });
  dropSheets(ids);
  ids.forEach((id) => requests.delete(id));
}

export async function closeResult(path: string, id: string): Promise<void> {
  if (await settled(id)) dropResults(path, [id]);
}

export const pinResult = (path: string, id: string) =>
  changeRuns(path, ({ results }) => ({ results: results.map((result) => (result.id === id ? { ...result, isPinned: !result.isPinned } : result)) }));

// ---- changes that are not committed ---------------------------------------------------

async function transaction(path: string, what: "manual" | "commit" | "rollback" | "automatic"): Promise<void> {
  const target = targetOf(path);
  if (!target) return;
  await call("database.transaction", { project: projectId(), source: target.source, console: path, what });
  changeRuns(path, what === "manual" ? { isManual: true, hasChanges: false } : what === "automatic" ? { isManual: false, hasChanges: false } : { hasChanges: false });
}

/** Whether changes wait for a commit from now on. */
export async function setManual(path: string, isManual: boolean): Promise<void> {
  const target = targetOf(path);
  if (!target || !(await connect(target.source)) || runsOf(path).isManual === isManual) return;
  // Turning it off would commit, and nobody may have wanted that.
  if (!isManual && !(await settleChanges(path))) return;
  await transaction(path, isManual ? "manual" : "automatic");
}

export async function endTransaction(path: string, what: "commit" | "rollback"): Promise<void> {
  const started = performance.now();
  await transaction(path, what);
  note(path, { id: ++lastRun, state: "good", sql: what.toUpperCase(), text: t(what === "commit" ? "sql.committed" : "sql.rolledBack"), micros: Math.round((performance.now() - started) * 1000) });
}

/** Asks what to do with changes that nobody has committed. Says whether one can go on. */
async function settleChanges(path: string): Promise<boolean> {
  if (!runsOf(path).hasChanges) return true;
  const name = sourceOf(targetOf(path)?.source ?? "")?.name ?? "";
  const answer = await ask<string>((done) => ({
    kind: "choice", title: t("sql.uncommitted"), text: t("sql.uncommittedText", { name }), done,
    choices: [{ id: "rollback", label: t("sql.rollback"), look: "danger" }, { id: "commit", label: t("sql.commit"), look: "primary" }],
  }));
  if (answer !== "commit" && answer !== "rollback") return false;
  await endTransaction(path, answer);
  return true;
}

/** Ends the connection of a file. */
async function letGo(path: string, source: string): Promise<void> {
  if (sourceOf(source)?.connection) await call("database.release", { project: projectId(), source, console: path });
  changeRuns(path, { isManual: false, hasChanges: false });
}

async function mayLeave(path: string): Promise<boolean> {
  for (const { id } of runsOf(path).results) if (!(await settled(id))) return false;
  return settleChanges(path);
}

/** Gives a console another name. Its connection is named after the file, so it begins a new one. */
export async function renameSql(console: Console, name: string): Promise<void> {
  const { path, target } = console;
  if (runsOf(path).running) return toast(t("sql.busy"));
  if (!(await settleChanges(path))) return;
  await letGo(path, target.source);
  await renameConsole(console, name);
  const next = useDatabase.getState().consoles.find((c) => c.name === name.trim() && c.target.source === target.source)?.path;
  if (!next || next === path) return;
  useSql.setState((s) => {
    const { [path]: runs = none, ...otherRuns } = s.runs;
    const { [path]: sentTo = target, ...otherTargets } = s.targets;
    return { runs: { ...otherRuns, [next]: runs }, targets: { ...otherTargets, [next]: sentTo } };
  });
  for (const { id } of runsOf(next).results) {
    const origin = requests.get(id);
    if (origin) requests.set(id, { ...origin, path: next, request: { ...origin.request, console: next } });
  }
}

/** Called once, when everything has been loaded. */
export function startSql(): void {
  onReadAgain((id) => readResult(id));
  beforeClose((tab) => (isSql(tab) ? mayLeave(tab.path) : Promise.resolve(true)));
  onClosed((tab) => {
    if (!isSql(tab)) return;
    const target = targetOf(tab.path);
    dropResults(tab.path, runsOf(tab.path).results.map((result) => result.id));
    if (target) void letGo(tab.path, target.source).catch(() => {});
    useSql.setState((s) => ({ runs: Object.fromEntries(Object.entries(s.runs).filter(([path]) => path !== tab.path)) }));
  });
  beforeDisconnect(async (source) => {
    for (const path of Object.keys(useSql.getState().runs)) if (targetOf(path)?.source === source && !(await mayLeave(path))) return false;
    return true;
  });
  // With the connection, what was only in it is gone.
  useDatabase.subscribe((now, before) => {
    if (now.list === before.list) return;
    for (const [path, runs] of Object.entries(useSql.getState().runs)) {
      if ((runs.isManual || runs.hasChanges) && !runs.running && !sourceOf(targetOf(path)?.source ?? "")?.connection) changeRuns(path, { isManual: false, hasChanges: false });
    }
  });
}
