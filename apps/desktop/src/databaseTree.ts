// The rows of the database panel, made from what is known and what is open.

import type { Console } from "./bindings/Console";
import type { DatabaseList } from "./bindings/DatabaseList";
import type { DatabaseSource } from "./bindings/DatabaseSource";
import type { DatabaseTable } from "./bindings/DatabaseTable";
import type { ForeignKey } from "./bindings/ForeignKey";
import type { SchemaInfo } from "./bindings/SchemaInfo";
import type { TableColumn } from "./bindings/TableColumn";
import type { TableIndex } from "./bindings/TableIndex";
import { type Inside, schemaKey, sourceKey, tableKey } from "./database";
import type { TablePlace } from "./state";

interface Common {
  key: string;
  depth: number;
}

interface Opens extends Common {
  isOpen: boolean;
  /** It is being read now. */
  isBusy: boolean;
}

export type TreeRow =
  | (Opens & { kind: "source"; source: DatabaseSource; shown: number; schemas: number })
  | (Common & { kind: "trouble"; source: DatabaseSource; text: string })
  /** Its data only live inside of a program. */
  | (Common & { kind: "inMemory"; source: DatabaseSource })
  | (Opens & { kind: "schema"; source: DatabaseSource; schema: SchemaInfo; count: number | null })
  | (Opens & { kind: "table"; place: TablePlace; table: DatabaseTable })
  | (Common & { kind: "column"; place: TablePlace; column: TableColumn; leadsTo: ForeignKey | null })
  | (Opens & { kind: "group"; place: TablePlace; group: "indexes" | "foreign"; count: number })
  | (Common & { kind: "index"; place: TablePlace; index: TableIndex })
  | (Common & { kind: "foreign"; place: TablePlace; link: ForeignKey })
  | (Common & { kind: "nothing"; what: "tables" | "schemas" })
  | (Common & { kind: "hidden"; count: number })
  | (Opens & { kind: "consoles"; count: number })
  | (Common & { kind: "console"; console: Console; source: DatabaseSource | null });

export interface Known {
  list: DatabaseList | null;
  consoles: Console[];
  connecting: readonly string[];
  troubles: Record<string, string>;
  inside: Record<string, Inside>;
  reading: readonly string[];
  expanded: ReadonlySet<string>;
}

/** Whether a name or what is said about it has a text in it. */
export const has = (filter: string, ...texts: string[]) => !filter || texts.some((text) => text.toLowerCase().includes(filter.toLowerCase()));

/** While there is a filter, everything with a match in it is open. */
export function treeRows({ list, consoles, connecting, troubles, inside, reading, expanded }: Known, filter = ""): TreeRow[] {
  const out: TreeRow[] = [];
  const isOpen = (key: string) => expanded.has(key);
  const isBusy = (key: string) => reading.includes(key);

  const addTable = (place: TablePlace, table: DatabaseTable, depth: number) => {
    const key = tableKey(place);
    out.push({ kind: "table", key, depth, place, table, isOpen: isOpen(key), isBusy: isBusy(key) });
    const detail = inside[place.source]?.details[key];
    if (!isOpen(key) || !detail) return;
    for (const column of detail.table.columns) {
      const leadsTo = detail.keys.foreign.find((link) => link.columns.includes(column.name)) ?? null;
      out.push({ kind: "column", key: `${key}/c/${column.name}`, depth: depth + 1, place, column, leadsTo });
    }
    const { indexes, foreign } = detail.keys;
    const addGroup = <T,>(group: "indexes" | "foreign", all: T[], row: (item: T, at: Common) => TreeRow) => {
      if (all.length === 0) return;
      const id = `${key}/${group}`;
      out.push({ kind: "group", key: id, depth: depth + 1, place, group, count: all.length, isOpen: isOpen(id), isBusy: false });
      if (isOpen(id)) all.forEach((item, i) => out.push(row(item, { key: `${id}/${i}`, depth: depth + 2 })));
    };
    addGroup("foreign", foreign, (link, at) => ({ ...at, kind: "foreign", place, link }));
    addGroup("indexes", indexes, (index, at) => ({ ...at, kind: "index", place, index }));
  };

  const addSchema = (source: DatabaseSource, schema: SchemaInfo) => {
    const key = schemaKey(source.id, schema.name);
    const tables = inside[source.id]?.tables[schema.name];
    const found = tables?.filter((table) => has(filter, table.name, table.comment));
    // A database without schemas shows its tables at once.
    const isBare = schema.name === "";
    if (filter && !found?.length) return;
    const open = isBare || filter !== "" || isOpen(key);
    if (!isBare) out.push({ kind: "schema", key, depth: 1, source, schema, count: tables?.length ?? null, isOpen: open, isBusy: isBusy(key) });
    if (!open || !found) return;
    const depth = isBare ? 1 : 2;
    // As in other tools, what has rows of its own comes first.
    const order = [...found.filter((table) => table.kind === "table"), ...found.filter((table) => table.kind !== "table")];
    for (const table of order) addTable({ source: source.id, schema: schema.name, name: table.name }, table, depth);
    if (tables?.length === 0) out.push({ kind: "nothing", key: `${key}/none`, depth, what: "tables" });
  };

  for (const source of list?.sources ?? []) {
    const key = sourceKey(source.id);
    const schemas = inside[source.id]?.schemas ?? [];
    const shown = schemas.filter((schema) => schema.isShown);
    const start = out.length;
    const open = isOpen(key) || filter !== "";
    const busy = connecting.includes(source.id) || isBusy(schemaKey(source.id, ""));
    out.push({ kind: "source", key, depth: 0, source, isOpen: open && source.connection !== null, isBusy: busy, shown: shown.length, schemas: schemas.filter((s) => s.name !== "").length });
    const trouble = troubles[source.id];
    if (trouble && !filter) out.push({ kind: "trouble", key: `${key}/trouble`, depth: 1, source, text: trouble });
    if (source.connection && open) {
      if (source.isInMemory && !filter) out.push({ kind: "inMemory", key: `${key}/memory`, depth: 1, source });
      shown.forEach((schema) => addSchema(source, schema));
      if (shown.length === 0 && schemas.length > 0 && !filter) out.push({ kind: "nothing", key: `${key}/none`, depth: 1, what: "schemas" });
    }
    // Only the database itself is left, and it is not what was looked for.
    if (out.length === start + 1 && !has(filter, source.name)) out.pop();
  }
  if (list && list.hidden > 0 && !filter) out.push({ kind: "hidden", key: "hidden", depth: 0, count: list.hidden });

  const files = consoles.filter((c) => has(filter, c.name));
  if (files.length > 0) {
    const open = isOpen("consoles") || filter !== "";
    out.push({ kind: "consoles", key: "consoles", depth: 0, count: files.length, isOpen: open, isBusy: false });
    if (open) {
      for (const console of files) {
        const source = list?.sources.find((s) => s.id === console.target.source) ?? null;
        out.push({ kind: "console", key: `console/${console.path}`, depth: 1, console, source });
      }
    }
  }
  return out;
}

/** The text in pieces, every other one of which matches the filter. */
export function pieces(text: string, filter: string): string[] {
  const at = filter ? text.toLowerCase().indexOf(filter.toLowerCase()) : -1;
  return at < 0 ? [text] : [text.slice(0, at), text.slice(at, at + filter.length), text.slice(at + filter.length)];
}
