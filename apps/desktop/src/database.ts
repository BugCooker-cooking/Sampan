// The databases of the project, as far as the interface knows them. What is in
// one is only asked for once somebody looks, and then kept until it changes.

import { create } from "zustand";
import type { Console } from "./bindings/Console";
import type { DatabaseKind } from "./bindings/DatabaseKind";
import type { DatabaseList } from "./bindings/DatabaseList";
import type { DatabaseSource } from "./bindings/DatabaseSource";
import type { DatabaseTable } from "./bindings/DatabaseTable";
import type { SchemaInfo } from "./bindings/SchemaInfo";
import type { SourceDraft } from "./bindings/SourceDraft";
import type { TableDetail } from "./bindings/TableDetail";
import { close, open, renamed } from "./editor/documents";
import { call, HostFailure } from "./host/api";
import { explain, type Key, t } from "./i18n";
import { ask, get, projectId, report, set, type TablePlace, toast } from "./state";

/** What is known of a database that one is connected to. */
export interface Inside {
  schemas: SchemaInfo[];
  /** By schema, without their columns. */
  tables: Record<string, DatabaseTable[]>;
  /** See `tableKey`. */
  details: Record<string, TableDetail>;
}

interface DatabaseState {
  list: DatabaseList | null;
  consoles: Console[];
  /** Those that one is being connected to. */
  connecting: readonly string[];
  /** Why that went wrong the last time. */
  troubles: Record<string, string>;
  inside: Record<string, Inside>;
  /** The schemas and tables that are being read, see `schemaKey` and `tableKey`. */
  reading: readonly string[];
  /** The rows of the tree that are open, and the one that is chosen. */
  expanded: ReadonlySet<string>;
  selected: string | null;
}

const fresh: DatabaseState = {
  list: null,
  consoles: [],
  connecting: [],
  troubles: {},
  inside: {},
  reading: [],
  expanded: new Set(["consoles"]),
  selected: null,
};

export const useDatabase = create<DatabaseState>()(() => fresh);
const now = useDatabase.getState;
const change = useDatabase.setState;

const BETWEEN = "\u0001";
export const sourceKey = (source: string) => `source${BETWEEN}${source}`;
export const schemaKey = (source: string, schema: string) => `schema${BETWEEN}${source}${BETWEEN}${schema}`;
export const tableKey = ({ source, schema, name }: TablePlace) => `table${BETWEEN}${source}${BETWEEN}${schema}${BETWEEN}${name}`;

export const sourceOf = (id: string, s: DatabaseState = now()): DatabaseSource | undefined => s.list?.sources.find((x) => x.id === id);
export const detailOf = (place: TablePlace, s: DatabaseState = now()): TableDetail | undefined => s.inside[place.source]?.details[tableKey(place)];

const without = <T>(all: Record<string, T>, id: string): Record<string, T> => {
  const { [id]: _gone, ...rest } = all;
  return rest;
};

export const resetDatabases = () => change(fresh, true);

// ---- names -------------------------------------------------------------------

export const kinds: readonly DatabaseKind[] = [
  "mysql", "postgres", "oracle", "sqlServer", "dameng", "kingbase", "oceanBase", "openGauss", "mariadb", "sqlite", "h2", "clickHouse", "db2", "hsqldb", "derby", "other",
];

const products: Partial<Record<DatabaseKind, string>> = {
  mysql: "MySQL", mariadb: "MariaDB", postgres: "PostgreSQL", oracle: "Oracle", sqlServer: "SQL Server", sqlite: "SQLite", h2: "H2",
  openGauss: "openGauss", oceanBase: "OceanBase", clickHouse: "ClickHouse", db2: "Db2", hsqldb: "HSQLDB", derby: "Derby",
};

/** What people call a product. */
export const productOf = (kind: DatabaseKind) => products[kind] ?? t(`database.kind.${kind}` as Key);

/** Databases that are a file, if no host is named. */
export const isFile = (kind: DatabaseKind) => kind === "sqlite" || kind === "h2" || kind === "hsqldb" || kind === "derby";

/** The colours one can give to a database, so that nobody mistakes it for another. */
export const colours = ["red", "orange", "yellow", "green", "blue", "purple"] as const;

// ---- which ones there are ------------------------------------------------------

let asked = 0;

/** Asks for the databases and consoles of the project. */
export async function refreshDatabases(): Promise<void> {
  const project = projectId();
  if (!project) return;
  const turn = ++asked;
  const [list, consoles] = await Promise.all([call("database.list", { project }), call("database.consoles", { project })]);
  if (turn !== asked || project !== projectId()) return;
  const isOpen = (id: string) => list.sources.some((s) => s.id === id && s.connection);
  change((s) => ({ list, consoles, inside: Object.fromEntries(Object.entries(s.inside).filter(([id]) => isOpen(id))) }));
  // The connections outlive the window, which may have been loaded again.
  for (const { id, connection } of list.sources) if (connection && !now().inside[id]) void readSchemas(id).catch(report);
}

/** Looks again if anybody has looked before. */
export const databasesMayHaveChanged = (): void => {
  if (now().list) void refreshDatabases().catch(() => {});
};

export const draftOf = (source: DatabaseSource): SourceDraft => ({
  id: source.id, name: source.name, url: source.url, user: source.user, password: null, keepPassword: source.password === "kept",
  driver: source.driver, jars: source.jars, readOnly: source.readOnly, color: source.color, properties: source.properties,
});

// ---- connecting ----------------------------------------------------------------

const attempts = new Map<string, Promise<boolean>>();

/** Connects to a database and asks for what is missing. Says whether it has worked. */
export function connect(id: string): Promise<boolean> {
  if (sourceOf(id)?.connection) return Promise.resolve(true);
  const attempt = attempts.get(id) ?? tryToConnect(id).finally(() => attempts.delete(id));
  attempts.set(id, attempt);
  return attempt;
}

async function tryToConnect(id: string): Promise<boolean> {
  let typed: { password: string; keep: boolean } | null = null;
  change((s) => ({ troubles: without(s.troubles, id) }));
  for (;;) {
    change((s) => ({ connecting: [...s.connecting, id] }));
    let failure: unknown;
    try {
      await call("database.connect", { project: projectId(), source: id, ...typed });
      await refreshDatabases();
      await readSchemas(id);
      return true;
    } catch (e) {
      failure = e;
    } finally {
      change((s) => ({ connecting: s.connecting.filter((other) => other !== id) }));
    }
    const source = sourceOf(id);
    const code = failure instanceof HostFailure ? failure.code : null;
    if (source && code === "needsPassword") {
      const trouble = failure instanceof Error ? failure.message : "";
      typed = await ask<{ password: string; keep: boolean }>((done) => ({ kind: "password", source, trouble, done }));
      if (typed) continue;
      return false;
    }
    if (source && code === "noDriver") {
      if (await getDriver(source)) continue;
      return false;
    }
    const trouble = explain(failure);
    change((s) => ({ troubles: { ...s.troubles, [id]: trouble } }));
    // The panel shows it next to the database.
    if (get().right !== "database") toast(trouble, true);
    return false;
  }
}

/** Offers what can be done without a driver. Says whether there is one now. */
async function getDriver(source: DatabaseSource): Promise<boolean> {
  const product = productOf(source.kind);
  const { download } = await call("database.driver", { project: projectId(), draft: draftOf(source) });
  const choice = await ask<string>((done) => ({
    kind: "choice",
    title: t("database.noDriver", { product }),
    text: t(download ? "database.noDriverDownload" : "database.noDriverPick", { artifact: download ?? "", product }),
    choices: [{ id: "pick", label: t("database.pickJar") }, ...(download ? [{ id: "download", label: t("database.download"), look: "primary" as const }] : [])],
    done,
  }));
  if (choice === "pick") set({ dialog: { kind: "source", source, trouble: t("database.noDriver", { product }) } });
  if (choice !== "download") return false;
  await downloadDriver(source.kind);
  return true;
}

export async function downloadDriver(kind: DatabaseKind): Promise<void> {
  try {
    await call("database.download", { project: projectId(), kind });
  } finally {
    set({ download: null });
  }
}

type Leaving = (source: string) => Promise<boolean>;
const leaving = new Set<Leaving>();
/** Asks before a connection is closed. It stays open if one of them says no. */
export const beforeDisconnect = (guard: Leaving) => void leaving.add(guard);

const mayLeave = async (id: string) => {
  for (const guard of leaving) if (!(await guard(id))) return false;
  return true;
};

export async function disconnect(id: string): Promise<boolean> {
  if (!(await mayLeave(id))) return false;
  await call("database.disconnect", { project: projectId(), source: id });
  fold(id);
  await refreshDatabases();
  return true;
}

/** Closes everything in the tree that belongs to a database. */
function fold(id: string): void {
  change((s) => ({ expanded: new Set([...s.expanded].filter((key) => key.split(BETWEEN)[1] !== id)), troubles: without(s.troubles, id) }));
}

/** Stores a database that was changed or is new, and returns its id. */
export async function saveSource(draft: SourceDraft): Promise<string | null> {
  if (draft.id && sourceOf(draft.id)?.connection && !(await mayLeave(draft.id))) return null;
  const id = await call("database.save", { project: projectId(), draft });
  change((s) => ({ troubles: without(s.troubles, id) }));
  await refreshDatabases();
  return id;
}

/** Removes a database that was added by hand. Others go back to the configuration, or are hidden. */
export async function removeSource(source: DatabaseSource): Promise<void> {
  if (source.connection && !(await disconnect(source.id))) return;
  await call("database.remove", { project: projectId(), source: source.id });
  fold(source.id);
  await refreshDatabases();
}

export async function showHidden(): Promise<void> {
  await call("database.showHidden", { project: projectId() });
  await refreshDatabases();
}

// ---- what is in them -------------------------------------------------------------

async function reading<T>(key: string, job: () => Promise<T>): Promise<T> {
  change((s) => ({ reading: [...s.reading, key] }));
  try {
    return await job();
  } finally {
    change((s) => {
      const at = s.reading.indexOf(key);
      return { reading: s.reading.filter((_, i) => i !== at) };
    });
  }
}

const enter = (id: string, what: (inside: Inside) => Partial<Inside>) =>
  change((s) => {
    const inside = s.inside[id] ?? { schemas: [], tables: {}, details: {} };
    return { inside: { ...s.inside, [id]: { ...inside, ...what(inside) } } };
  });

export async function readSchemas(id: string): Promise<SchemaInfo[]> {
  const schemas = await call("database.schemas", { project: projectId(), source: id });
  enter(id, () => ({ schemas }));
  return schemas;
}

export const readTables = (id: string, schema: string, refresh = false): Promise<void> =>
  reading(schemaKey(id, schema), async () => {
    const tables = await call("database.tables", { project: projectId(), source: id, schema, refresh });
    const belongs = schemaKey(id, schema).replace(/^schema/, "table") + BETWEEN;
    const isThere = new Set(tables.map((table) => belongs + table.name));
    const open = now().expanded;
    enter(id, (inside) => ({
      tables: { ...inside.tables, [schema]: tables },
      // What was known of its tables may be wrong now.
      details: Object.fromEntries(Object.entries(inside.details).filter(([key]) => !key.startsWith(belongs) || (isThere.has(key) && open.has(key)))),
    }));
    for (const table of tables) if (open.has(belongs + table.name)) void readTable({ source: id, schema, name: table.name }).catch(() => {});
  });

/** The tables of all schemas that are in the tree, opened or not. */
export async function readAllTables(): Promise<void> {
  for (const [id, { schemas }] of Object.entries(now().inside))
    for (const { name, isShown } of schemas) {
      const key = schemaKey(id, name);
      if (isShown && !now().inside[id]?.tables[name] && !now().reading.includes(key)) await readTables(id, name);
    }
}

export const readTable = (place: TablePlace): Promise<TableDetail> =>
  reading(tableKey(place), async () => {
    const { source, schema, name } = place;
    const detail = await call("database.table", { project: projectId(), source, schema, table: name });
    enter(source, (inside) => ({ details: { ...inside.details, [tableKey(place)]: detail } }));
    return detail;
  });

/** The host has read the structure of a schema again, after a statement has changed it. */
export function databaseChanged(id: string, schema: string): void {
  const inside = now().inside[id];
  if (!inside) return;
  void readSchemas(id).catch(() => {});
  if (inside.tables[schema]) void readTables(id, schema).catch(() => {});
}

/** Reads everything again that can be seen of a database. */
export async function refreshSource(id: string): Promise<void> {
  const before = Object.keys(now().inside[id]?.tables ?? {});
  for (const schema of before) await readTables(id, schema, true);
  await readSchemas(id);
}

export async function chooseSchemas(id: string, schemas: string[]): Promise<void> {
  await call("database.showSchemas", { project: projectId(), source: id, schemas });
  await readSchemas(id);
}

// ---- the tree ---------------------------------------------------------------------

export const expand = (key: string, on: boolean) =>
  change((s) => {
    const expanded = new Set(s.expanded);
    if (on) expanded.add(key);
    else expanded.delete(key);
    return { expanded };
  });

/** Opens a database in the tree, with the schema one is connected to. */
export async function openSource(id: string): Promise<void> {
  expand(sourceKey(id), true);
  if (!(await connect(id))) return;
  const home = now().inside[id]?.schemas.find((schema) => schema.isShown && (schema.isHome || !schema.name));
  if (home) await openSchema(id, home.name);
}

export async function openSchema(id: string, schema: string): Promise<void> {
  expand(schemaKey(id, schema), true);
  if (!now().inside[id]?.tables[schema]) await readTables(id, schema);
}

// ---- consoles ------------------------------------------------------------------------

/** The console of a file, if it is one. */
export const consoleOf = (path: string, s: DatabaseState = now()): Console | undefined => s.consoles.find((c) => c.path === path);

/** Opens the console of a database, or a new one for a text. */
export async function openConsole(source: string, schema = "", text?: string): Promise<void> {
  const console = await call("database.openConsole", { project: projectId(), source, schema, text });
  change((s) => ({ consoles: s.consoles.some((c) => c.path === console.path) ? s.consoles : [...s.consoles, console] }));
  void refreshDatabases().catch(report);
  await open({ path: console.path, libraryType: null });
}

export async function renameConsole(console: Console, name: string): Promise<void> {
  if (!name.trim() || name.trim() === console.name) return;
  const next = await call("database.renameConsole", { project: projectId(), path: console.path, name });
  change((s) => ({ consoles: s.consoles.map((c) => (c.path === console.path ? next : c)) }));
  await renamed(console.path, next.path);
  await refreshDatabases();
}

export async function deleteConsole({ path }: Console): Promise<void> {
  if (get().tabs.some((tab) => tab.id === path) && !(await close(path))) return;
  await call("database.deleteConsole", { project: projectId(), path });
  await refreshDatabases();
}
