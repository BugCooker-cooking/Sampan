// What one can do with databases, tables and consoles, for every menu that
// shows them.

import type { Console } from "./bindings/Console";
import type { DatabaseSource } from "./bindings/DatabaseSource";
import type { Template } from "./bindings/Template";
import { consoleOf, connect, deleteConsole, disconnect, openConsole, openSource, readTables, refreshSource, removeSource, sourceOf, useDatabase } from "./database";
import { activeTab, editor, open } from "./editor/documents";
import { call } from "./host/api";
import { t } from "./i18n";
import { showTable } from "./sheets";
import { renameSql } from "./sqlRuns";
import { type MenuItem, projectId, report, set, type TablePlace, toast } from "./state";

const act = (job: () => Promise<unknown>) => () => void job().catch(report);
const copy = (text: string) => () => void navigator.clipboard.writeText(text);

/** Shows the rows of a table. */
export function openRows(place: TablePlace): void {
  showTable(place);
}

/** Puts a statement at the end of the console of a database, and the cursor behind it. */
export async function writeInConsole(source: string, schema: string, text: string): Promise<void> {
  const now = activeTab();
  const target = now && consoleOf(now.path)?.target;
  // The one that is open will do if it is for the same database.
  if (target?.source !== source) await openConsole(source, schema);
  const view = editor();
  if (!view) return;
  const { doc } = view.state;
  const before = doc.length === 0 ? "" : doc.lineAt(doc.length).text.trim() === "" ? "\n" : "\n\n";
  const insert = `${before}${text};\n`;
  view.dispatch({
    changes: { from: doc.length, insert }, selection: { anchor: doc.length + before.length + text.length },
    userEvent: "input.paste", scrollIntoView: true,
  });
  view.focus();
}

async function writeStatement({ source, schema, name }: TablePlace, what: Template): Promise<void> {
  if (!(await connect(source))) return;
  const tab = activeTab();
  const target = tab && consoleOf(tab.path)?.target;
  const home = target?.source === source ? target.schema : "";
  const text = await call("database.template", { project: projectId(), source, schema, table: name, home, what });
  await writeInConsole(source, schema, text);
}

export const queryTable = (place: TablePlace) => writeStatement(place, "all");

export async function showDefinition({ source, schema, name }: TablePlace): Promise<void> {
  if (!(await connect(source))) return;
  const text = await call("database.definition", { project: projectId(), source, schema, table: name });
  set({ dialog: { kind: "text", title: name, text, language: "sql", database: sourceOf(source)?.kind } });
}

export function databaseMenu(source: DatabaseSource): MenuItem[] {
  const { id, connection, origin } = source;
  const edit = () => set({ dialog: { kind: "source", source: sourceOf(id) ?? source } });
  const remove = () => set({
    dialog: { kind: "confirm", title: t(origin ? (source.isChanged ? "database.restoreConfirm" : "database.hideConfirm") : "database.removeConfirm", { name: source.name }), done: act(() => removeSource(source)) },
  });
  return [
    { label: t("database.console"), run: act(() => openConsole(id)) },
    { label: t("database.newConsole"), run: act(() => openConsole(id, "", "")) },
    connection ? { label: t("database.disconnect"), separated: true, run: act(() => disconnect(id)) } : { label: t("database.connect"), separated: true, run: act(() => openSource(id)) },
    { label: t("tree.refresh"), disabled: !connection, run: act(() => refreshSource(id)) },
    { label: t("database.chooseSchemas"), disabled: !connection || !useDatabase.getState().inside[id]?.schemas.some((s) => s.name), run: () => set({ dialog: { kind: "schemas", source } }) },
    { label: t("database.edit"), separated: true, run: edit },
    ...(origin ? [{ label: t("database.showConfiguration"), run: act(() => open({ path: origin.path, libraryType: null, span: { line: origin.line, column: 0, endColumn: 0 } })) }] : []),
    { label: t("database.copyAddress"), run: copy(source.url) },
    { label: t(origin ? (source.isChanged ? "database.restore" : "database.hide") : "database.remove"), run: remove },
  ];
}

export function schemaMenu(source: DatabaseSource, schema: string): MenuItem[] {
  return [
    { label: t("database.newConsole"), run: act(() => openConsole(source.id, schema, "")) },
    { label: t("tree.refresh"), run: act(() => readTables(source.id, schema, true)) },
    { label: t("database.chooseSchemas"), run: () => set({ dialog: { kind: "schemas", source } }) },
    { label: t("database.copyName"), separated: true, run: copy(schema) },
  ];
}

export function tableMenu(place: TablePlace): MenuItem[] {
  const write = (what: Template) => act(() => writeStatement(place, what));
  return [
    { label: t("database.rows"), run: () => openRows(place) },
    { label: t("database.definition"), run: act(() => showDefinition(place)) },
    { label: t("database.query"), separated: true, run: write("all") },
    ...(["select", "insert", "update", "delete"] as const).map((what) => ({ label: t("database.write", { word: what.toUpperCase() }), run: write(what) })),
    { label: t("database.entity"), separated: true, run: () => set({ dialog: { kind: "entity", place } }) },
    { label: t("database.copyName"), separated: true, run: copy(place.name) },
  ];
}

export function consoleMenu(console: Console): MenuItem[] {
  const rename = () => set({ dialog: { kind: "prompt", title: t("tree.rename"), value: console.name, done: (name) => void renameSql(console, name).catch(report) } });
  const remove = () => set({ dialog: { kind: "confirm", title: t("tree.deleteConfirm", { name: console.name }), done: act(async () => { await deleteConsole(console); toast(t("database.consoleDeleted", { name: console.name })); }) } });
  return [
    { label: t("database.open"), run: act(() => open({ path: console.path, libraryType: null })) },
    { label: t("tree.rename"), separated: true, run: rename },
    { label: t("tree.delete"), run: remove },
  ];
}
