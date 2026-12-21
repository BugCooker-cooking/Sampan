// Where the tables of MyBatis mappers are known from, and which database a
// mapper is for. Nobody has to be connected while writing one.

import { create } from "zustand";
import type { MapperTables } from "./bindings/MapperTables";
import { connect, refreshDatabases, useDatabase } from "./database";
import { textOf } from "./editor/documents";
import { call } from "./host/api";
import { extensionOf } from "./host/platform";
import { projectId, type Tab, type TablePlace } from "./state";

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

/** Finds out again where the tables of a mapper are known from. */
export async function readMapper(tab: Tab): Promise<void> {
  const { id, path } = tab;
  if (tab.libraryType || tab.comparison || tab.table || !/\.(xml|java)$/i.test(path)) return;
  const text = textOf(id);
  if (text === undefined || !hasStatements(path, text)) return;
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
