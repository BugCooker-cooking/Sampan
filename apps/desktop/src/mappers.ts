// Where the tables of MyBatis mappers are known from, and which database a
// mapper is for. Nobody has to be connected while writing one.

import { create } from "zustand";
import type { MapperIssue } from "./bindings/MapperIssue";
import type { MapperTables } from "./bindings/MapperTables";
import { connect, refreshDatabases, useDatabase } from "./database";
import { activeTab, editor, textOf } from "./editor/documents";
import { call } from "./host/api";
import { extensionOf } from "./host/platform";
import { t } from "./i18n";
import { projectId, set, type Tab, type TablePlace } from "./state";

interface MapperState {
  /** By the path of the mapper. */
  tables: Record<string, MapperTables>;
  /** Nobody wants to hear again that there are no tables. */
  isQuiet: boolean;
  /** Counts how often the tables were read somewhere. */
  version: number;
}

const fresh: MapperState = { tables: {}, isQuiet: false, version: 0 };
export const useMappers = create<MapperState>()(() => fresh);
export const resetMappers = () => useMappers.setState(fresh, true);
export const mappersMayHaveChanged = () => useMappers.setState((s) => ({ version: s.version + 1 }));
export const tablesOf = (path: string) => useMappers.getState().tables[path];

/** Whether a text has statements for MyBatis: a mapper file, or an interface with annotations. */
export function hasStatements(path: string, text: string): boolean {
  const extension = extensionOf(path);
  return extension === "xml" ? /<mapper[\s>]/.test(text) : extension === "java" && text.includes("org.apache.ibatis.annotations");
}

export function mapperProblem(issue: MapperIssue): string {
  return t(`mapper.issue.${issue.kind}`, { name: issue.name, owner: issue.owner });
}

export function previewable(tab = activeTab()): boolean {
  if (!tab || tab.libraryType || tab.comparison || tab.table || !/\.(java|xml)$/i.test(tab.path)) return false;
  const doc = editor()?.state.doc;
  if (!doc) return false;
  const head = doc.sliceString(0, 64 * 1024);
  // Plain mapper interfaces without annotations can have an XML implementation.
  // Their lookup stays explicit, so opening Java never causes a project-wide scan.
  return hasStatements(tab.path, head) ||
    (tab.path.endsWith("Mapper.java") && /\binterface\s+\w+Mapper\b/.test(head) && !head.includes("org.mapstruct."));
}

export function previewMapper() {
  const tab = activeTab();
  if (!tab || !previewable(tab)) return;
  set({ dialog: { kind: "mapperPreview", id: tab.id, path: tab.path, offset: editor()?.state.selection.main.head ?? 0 } });
}

/** Finds out again where the tables of a mapper are known from. */
export async function readMapper(tab: Tab): Promise<void> {
  const { id, path } = tab;
  if (tab.libraryType || tab.comparison || tab.table || !/\.(xml|java)$/i.test(path)) return;
  const text = textOf(id);
  if (text === undefined || !hasStatements(path, text)) {
    if (tablesOf(path)) useMappers.setState((s) => {
      const tables = { ...s.tables };
      delete tables[path];
      return { tables };
    });
    return;
  }
  if (!useDatabase.getState().list) await refreshDatabases();
  const project = projectId();
  const found = await call("mapper.tables", { project, path, text });
  if (project !== projectId() || JSON.stringify(found) === JSON.stringify(tablesOf(path))) return;
  useMappers.setState((s) => ({ tables: { ...s.tables, [path]: found } }));
}

/** Takes the tables of a mapper from this database from now on. Without one, Sampan chooses again. */
export async function chooseDatabase(tab: Tab, source: string | null): Promise<void> {
  const { path } = tab;
  if (source !== tablesOf(path)?.source || source === null) {
    await call("database.sendTo", { project: projectId(), path, target: source === null ? null : { source, schema: "" } });
  }
  if (source !== null) await connect(source);
  await readMapper(tab);
}

/** The table that a name in a mapper belongs to, if one can look at its rows. */
export async function rowsAt(tab: Tab, text: string, offset: number): Promise<TablePlace | null> {
  const known = tablesOf(tab.path);
  if (known?.from !== "connection") return null;
  const found = await call("mapper.meaning", { project: projectId(), path: tab.path, libraryType: null, text, offset });
  return found && { source: known.source, schema: found.schema, name: found.table.name };
}
