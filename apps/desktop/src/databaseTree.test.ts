import { describe, expect, it } from "vitest";
import type { Console } from "./bindings/Console";
import type { DatabaseSource } from "./bindings/DatabaseSource";
import type { DatabaseTable } from "./bindings/DatabaseTable";
import type { SchemaInfo } from "./bindings/SchemaInfo";
import type { TableColumn } from "./bindings/TableColumn";
import type { TableDetail } from "./bindings/TableDetail";
import { type Inside, schemaKey, sourceKey, tableKey } from "./database";
import { type Known, pieces, treeRows } from "./databaseTree";

const source = (id: string, isConnected = true, more: Partial<DatabaseSource> = {}): DatabaseSource => ({
  id, name: id, kind: "mysql", product: "MySQL", url: "", address: {} as DatabaseSource["address"], user: "", password: "none" as DatabaseSource["password"], driver: "", jars: [], readOnly: false, color: "",
  properties: {}, schemas: [], origin: null, isChanged: false, missing: [], isInMemory: false, connection: isConnected ? ({ product: "MySQL", version: "8" } as DatabaseSource["connection"]) : null, ...more,
});
const schema = (name: string, isShown = true): SchemaInfo => ({ name, isSystem: false, isHome: false, isShown });
const table = (name: string, comment = "", kind: DatabaseTable["kind"] = "table"): DatabaseTable => ({ name, kind, comment, columns: [] });
const column = (name: string): TableColumn => ({ name, typeName: "int", sense: "number", nullable: true, default: null, comment: "", counts: false, computed: false, key: false });
const file = (name: string, of: string): Console => ({ path: `/c/${name}.sql`, name, target: { source: of, schema: "" } });

const inside = (schemas: SchemaInfo[], tables: Inside["tables"] = {}, details: Inside["details"] = {}): Inside => ({ schemas, tables, details });
const known = (sources: DatabaseSource[], more: Partial<Known> = {}): Known => ({
  list: { sources, hidden: 0, keepsPasswords: true, downloads: "" }, consoles: [], connecting: [], troubles: {}, inside: {}, reading: [], expanded: new Set(), ...more,
});

/** The rows as a drawing: two blanks for each level. */
const drawn = (state: Known, filter = "") => treeRows(state, filter).map((row) => {
  const name = {
    source: () => row.kind === "source" && row.source.name, schema: () => row.kind === "schema" && `${row.schema.name} ${row.count}`, table: () => row.kind === "table" && row.table.name,
    column: () => row.kind === "column" && `${row.column.name}${row.leadsTo ? ` → ${row.leadsTo.table}` : ""}`, group: () => row.kind === "group" && `${row.group} ${row.count}`,
    index: () => row.kind === "index" && row.index.name, foreign: () => row.kind === "foreign" && row.link.name, console: () => row.kind === "console" && row.console.name,
    trouble: () => row.kind === "trouble" && `! ${row.text}`, nothing: () => row.kind === "nothing" && `no ${row.what}`, hidden: () => row.kind === "hidden" && `${row.count} hidden`,
    inMemory: () => "in memory", consoles: () => "consoles",
  }[row.kind]();
  return `${"  ".repeat(row.depth)}${name}`;
});

const shop = inside([schema("shop"), schema("mysql", false)], { shop: [table("v_paid", "", "view"), table("t_order", "订单"), table("t_user", "用户")] });
const everything = new Set([sourceKey("a"), schemaKey("a", "shop")]);

describe("the tree of databases", () => {
  it("shows tables before views, and only the schemas one wants", () => {
    expect(drawn(known([source("a"), source("b", false)], { inside: { a: shop }, expanded: everything }))).toEqual(["a", "  shop 3", "    t_order", "    t_user", "    v_paid", "b"]);
    const [first] = treeRows(known([source("a")], { inside: { a: shop } }));
    expect(first).toMatchObject({ isOpen: false, shown: 1, schemas: 2 });
  });

  it("leaves out the level of schemas if there are none", () => {
    const bare = inside([schema("")], { "": [table("goods")] });
    expect(drawn(known([source("a")], { inside: { a: bare }, expanded: new Set([sourceKey("a")]) }))).toEqual(["a", "  goods"]);
    expect(treeRows(known([source("a")], { inside: { a: bare } }))[0]).toMatchObject({ schemas: 0 });
  });

  it("shows what belongs to a table once it is known", () => {
    const place = { source: "a", schema: "shop", name: "t_order" };
    const detail: TableDetail = {
      table: { ...table("t_order"), columns: [column("id"), column("user_id")] }, identity: ["id"], isUnique: true, isEditable: true,
      keys: { primary: ["id"], indexes: [{ name: "ix_user", unique: false, columns: ["user_id"] }], foreign: [{ name: "fk_user", columns: ["user_id"], schema: "shop", table: "t_user", to: ["id"] }], referring: [] },
    };
    const open = new Set([...everything, tableKey(place)]);
    expect(drawn(known([source("a")], { inside: { a: shop }, expanded: open }))).toEqual(["a", "  shop 3", "    t_order", "    t_user", "    v_paid"]);
    const read = { a: { ...shop, details: { [tableKey(place)]: detail } } };
    expect(drawn(known([source("a")], { inside: read, expanded: open })).slice(2, 7)).toEqual(["    t_order", "      id", "      user_id → t_user", "      foreign 1", "      indexes 1"]);
    expect(drawn(known([source("a")], { inside: read, expanded: new Set([...open, `${tableKey(place)}/foreign`]) })).slice(5, 8)).toEqual(["      foreign 1", "        fk_user", "      indexes 1"]);
  });

  it("finds tables by their names and comments, also in what is closed", () => {
    const state = known([source("a"), source("b", false), source("order", false)], { inside: { a: shop }, consoles: [file("orders", "a"), file("b", "b")] });
    expect(drawn(state, "ORDER")).toEqual(["a", "  shop 3", "    t_order", "order", "consoles", "  orders"]);
    expect(drawn(state, "用户")).toEqual(["a", "  shop 3", "    t_user"]);
    expect(drawn(state, "nowhere")).toEqual([]);
  });

  it("says what is missing", () => {
    const empty = { a: inside([schema("shop")], { shop: [] }), b: inside([schema("mysql", false)]) };
    expect(drawn(known([source("a"), source("b")], { inside: empty, expanded: new Set([...everything, sourceKey("b")]) }))).toEqual(["a", "  shop 0", "    no tables", "b", "  no schemas"]);
    const state = known([source("a", false, { isInMemory: true })], { troubles: { a: "refused" } });
    expect(drawn({ ...state, list: state.list && { ...state.list, hidden: 2 } })).toEqual(["a", "  ! refused", "2 hidden"]);
    expect(drawn(known([source("a", true, { isInMemory: true })], { expanded: everything }))).toEqual(["a", "  in memory"]);
  });

  it("lists the consoles, also those of databases that are gone", () => {
    const rows = treeRows(known([source("a")], { consoles: [file("one", "a"), file("two", "gone")], expanded: new Set(["consoles"]) }));
    expect(rows.slice(1).map((row) => row.kind === "console" ? [row.console.name, row.source?.name ?? null] : row.kind)).toEqual(["consoles", ["one", "a"], ["two", null]]);
  });
});

describe("a match", () => {
  it("cuts a name in pieces", () => {
    expect(pieces("t_Order", "ord")).toEqual(["t_", "Ord", "er"]);
    expect(pieces("t_order", "")).toEqual(["t_order"]);
    expect(pieces("t_order", "x")).toEqual(["t_order"]);
  });
});
