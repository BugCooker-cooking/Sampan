import { describe, expect, it } from "vitest";
import type { Cell } from "./bindings/Cell";
import type { RowField } from "./bindings/RowField";
import type { Sense } from "./bindings/Sense";
import {
  addRow, applied, at, averageOf, boundsOf, carried, type Changes, choicesOf, columnsBetween, countChanges, deleteRows, edgesOf, editsOf, isCutCell, keyOf, moved, noChanges, ordered, pasted, placesIn, readTsv, restoreRows, setCells, shownText, sortedBy,
  stepped, typedValue,
  sumOf, valueAt, widthFor, writeTsv,
} from "./grid";

const field = (name: string, sense: Sense = "text"): RowField => ({ label: name, name, table: "t", schema: "s", typeName: "", sense });
const fields = [field("id", "number"), field("name"), field("age", "number")];
const rows: Cell[][] = [["1", "张三", "30"], ["2", null, "9"], ["3", "李四", null]];
const size = { rows: 3, columns: 3 };

describe("values", () => {
  it("are shown on one line", () => {
    expect(shownText("a\r\nb\tc")).toBe("a↵b⇥c");
    expect(shownText(null)).toBe("NULL");
    expect(shownText({ text: "long", length: 90000 })).toBe("long…");
    expect(shownText({ hex: "DEADBEEF", size: 4 })).toBe("0xDEADBEEF");
    expect(shownText({ hex: "DEADBEEF", size: 5000 })).toBe("0xDEADBEEF…");
  });

  it("know whether something is missing of them", () => {
    expect([null, undefined, "", "text", { hex: "DEAD", size: 2 }, { error: "no" }].some(isCutCell)).toBe(false);
    expect([{ hex: "DEAD", size: 5000 }, { text: "long", length: 90000 }, { text: "long", length: null }].every(isCutCell)).toBe(true);
  });

  it("are nothing when nothing is typed, but not for a text", () => {
    expect(typedValue("", "number", true)).toBeNull();
    expect(typedValue("", "number", false)).toBe("");
    expect(typedValue("", "text", true)).toBe("");
    expect(typedValue("5", "number", true)).toBe("5");
  });

  it("can be chosen if the type lists them", () => {
    expect(choicesOf("enum('normal','it''s')", "text")).toEqual(["normal", "it's"]);
    expect(choicesOf("varchar(20)", "text")).toEqual([]);
    expect(choicesOf("bit(1)", "flag")).toEqual(["1", "0"]);
    expect(choicesOf("boolean", "flag")).toEqual(["true", "false"]);
  });
});

describe("changes", () => {
  it("are gone when a value is as it was", () => {
    const changed = setCells(rows, noChanges, [{ row: 0, column: 1, value: "王五" }]);
    expect(countChanges(changed)).toBe(1);
    expect(valueAt(rows, changed, 0, 1)).toBe("王五");
    expect(valueAt(rows, changed, 0, 2)).toBe("30");
    expect(countChanges(setCells(rows, changed, [{ row: 0, column: 1, value: "张三" }]))).toBe(0);
    expect(countChanges(setCells(rows, noChanges, [{ row: 1, column: 1, value: null }]))).toBe(0);
  });

  it("keep new rows apart", () => {
    let changes = addRow(addRow(noChanges));
    expect(changes.added).toEqual([-1, -2]);
    changes = setCells(rows, changes, [{ row: -2, column: 1, value: "新" }, { row: -1, column: 0, value: null }]);
    expect(valueAt(rows, changes, -1, 1)).toBeUndefined();
    changes = deleteRows(changes, [-1, 2]);
    expect(changes.added).toEqual([-2]);
    expect([...changes.deleted]).toEqual([2]);
    expect(countChanges(changes)).toBe(2);
    expect(addRow(changes).added).toEqual([-2, -3]);
    expect(countChanges(restoreRows(changes, [2, -2]))).toBe(0);
  });

  it("become edits with the key as it was read", () => {
    let changes: Changes = setCells(rows, noChanges, [{ row: 0, column: 0, value: "7" }, { row: 0, column: 2, value: null }, { row: 1, column: 1, value: "x" }]);
    changes = deleteRows(setCells(rows, addRow(changes), [{ row: -1, column: 1, value: "新" }]), [1]);
    expect(editsOf(rows, fields, ["id"], changes)).toEqual([
      { kind: "delete", key: [{ column: "id", value: "2" }] },
      { kind: "update", key: [{ column: "id", value: "1" }], values: [{ column: "id", value: "7" }, { column: "age", value: null }] },
      { kind: "insert", values: [{ column: "name", value: "新" }] },
    ]);
  });

  it("need a key that is there as a whole", () => {
    expect(keyOf(fields, ["1", "a", "2"], ["id", "name"])).toEqual([{ column: "id", value: "1" }, { column: "name", value: "a" }]);
    expect(keyOf(fields, ["1", { text: "cut", length: 5 }, "2"], ["name"])).toBeNull();
    expect(keyOf(fields, ["1", "a", "2"], ["other"])).toBeNull();
    expect(keyOf(fields, ["1", "a", "2"], [])).toBeNull();
  });
});

describe("rows that come later", () => {
  const cellsOf = ({ cells }: Changes) => Object.fromEntries([...cells].map(([row, values]) => [row, Object.fromEntries(values)]));

  it("have in them what was sent, and keep what was changed since", () => {
    const changed = setCells(rows, noChanges, [{ row: 0, column: 1, value: "张小三" }, { row: 2, column: 2, value: "40" }]);
    const sent = setCells(rows, addRow(deleteRows(changed, [1])), [{ row: -1, column: 1, value: "新" }]);
    const { rows: now, places } = applied(rows, sent, 3);
    expect(now).toEqual([["1", "张小三", "30"], ["3", "李四", "40"], [null, "新", null]]);
    expect(countChanges(carried(rows, sent, now, places, sent))).toBe(0);
    // Another value in a row that was sent, one that is taken back, one in the new row, and another new row.
    const since = addRow(setCells(rows, sent, [{ row: 0, column: 2, value: "31" }, { row: 2, column: 2, value: null }, { row: -1, column: 2, value: "5" }]));
    const left = carried(rows, since, now, places, sent);
    expect(cellsOf(left)).toEqual({ 0: { 2: "31" }, 1: { 2: null }, 2: { 2: "5" } });
    expect([left.added, left.deleted.size]).toEqual([[-2], 0]);
  });

  it("are known by their keys", () => {
    const later: Cell[][] = [["3", "李四", "8"], ["1", "张三", "31"]];
    const places = placesIn(rows, later, fields, ["id"]);
    expect([...places]).toEqual([[0, 1], [2, 0]]);
    expect(placesIn(rows, later, fields, []).size).toBe(0);
    // The first is there already, and the row of the third is not.
    const edits = [{ row: 0, column: 2, value: "31" }, { row: 0, column: 1, value: "张小三" }, { row: 1, column: 1, value: "王五" }, { row: -1, column: 1, value: "新" }];
    const left = carried(rows, deleteRows(setCells(rows, addRow(noChanges), edits), [1, 2]), later, places);
    expect(cellsOf(left)).toEqual({ 1: { 1: "张小三" }, [-1]: { 1: "新" } });
    expect([left.added, [...left.deleted]]).toEqual([[-1], [0]]);
  });
});

describe("the choice", () => {
  it("moves and grows inside of the table", () => {
    expect(moved(at(1, 1), -5, 1, size, false)).toEqual(at(0, 2));
    const grown = moved(moved(at(0, 0), 1, 0, size, true), 0, 1, size, true);
    expect(boundsOf(grown)).toEqual({ top: 0, bottom: 1, left: 0, right: 1 });
    expect(grown.head).toEqual({ row: 1, column: 1 });
  });

  it("goes on in the next row", () => {
    expect(stepped(at(0, 2), 1, size)).toEqual(at(1, 0));
    expect(stepped(at(1, 0), -1, size)).toEqual(at(0, 2));
    expect(stepped(at(2, 2), 1, size)).toEqual(at(2, 2));
  });
});

describe("the order", () => {
  it("counts numbers as numbers, and nothing first", () => {
    expect(ordered(rows, fields, [{ column: 2, descending: false }])).toEqual([2, 1, 0]);
    expect(ordered(rows, fields, [{ column: 2, descending: true }])).toEqual([0, 1, 2]);
    const long: Cell[][] = [["9007199254740993"], ["9007199254740992"]];
    expect(ordered(long, [field("id", "number")], [{ column: 0, descending: false }])).toEqual([1, 0]);
  });

  it("leaves out what has not the text", () => {
    expect(ordered(rows, fields, [], "李")).toEqual([2]);
    expect(ordered(rows, fields, [], "null")).toEqual([]);
  });

  it("goes up, down and back", () => {
    const up = sortedBy([], 1, false);
    const down = sortedBy(up, 1, false);
    expect([up, down, sortedBy(down, 1, false)]).toEqual([[{ column: 1, descending: false }], [{ column: 1, descending: true }], []]);
    expect(sortedBy(up, 2, true)).toEqual([{ column: 1, descending: false }, { column: 2, descending: false }]);
    expect(sortedBy(up, 2, false)).toEqual([{ column: 2, descending: false }]);
    expect(sortedBy([...down, ...sortedBy([], 2, false)], 1, true)).toEqual([{ column: 2, descending: false }]);
  });
});

describe("the clipboard", () => {
  it("brings everything back", () => {
    const all = [["a", "b\tc"], ['say "hi"', "two\nlines"], ["", "end"]];
    expect(readTsv(writeTsv(all))).toEqual(all);
    expect(writeTsv([[null, "x"]])).toBe("\tx");
  });

  it("takes what other programs write", () => {
    expect(readTsv("a\tb\r\nc\td\r\n")).toEqual([["a", "b"], ["c", "d"]]);
    // Quotes in the middle of a value, or that nobody closes, are just that.
    expect(readTsv('5" wide\t"open')).toEqual([['5" wide', '"open']]);
    expect(readTsv('"a" and "b"')).toEqual([['"a" and "b"']]);
    expect(readTsv("")).toEqual([[""]]);
  });

  it("goes into all chosen cells, or from the first on", () => {
    const four = { anchor: { row: 0, column: 0 }, head: { row: 1, column: 1 } };
    expect(pasted([["x"]], four, 3)).toHaveLength(4);
    expect(pasted([["x", "y"]], four, 3).map((p) => p.text)).toEqual(["x", "y", "x", "y"]);
    expect(pasted([["a", "b"], ["c", "d"], ["e", "f"]], at(2, 2), 3)).toEqual([
      { row: 2, column: 2, text: "a" }, { row: 3, column: 2, text: "c" }, { row: 4, column: 2, text: "e" },
    ]);
  });
});

describe("adding up", () => {
  it("is exact", () => {
    expect(sumOf(["0.1", "0.2"])).toBe("0.3");
    expect(sumOf(["9007199254740993", "-1", "0"])).toBe("9007199254740992");
    expect(sumOf(["-1.50", ".25"])).toBe("-1.25");
    expect(sumOf([])).toBeNull();
    expect(sumOf(["1", "x"])).toBeNull();
    expect(sumOf(["1", ""])).toBeNull();
  });

  it("finds the middle", () => {
    expect(averageOf(["1", "2"])).toBe("1.5");
    expect(averageOf(["1", "1", "2"])).toBe("1.33");
    expect(averageOf(["10", "20", "30"])).toBe("20");
    expect(averageOf(["-1", "-2", "-2"])).toBe("-1.67");
    expect(averageOf(["0.01", "0.02"])).toBe("0.015");
  });
});

describe("the columns", () => {
  it("are as wide as what is in them", () => {
    expect(widthFor("id", "", ["1", "2"])).toBe(61);
    expect(widthFor("name", "", ["x".repeat(500)])).toBe(320);
    expect(widthFor("a", "", ["订单订单订单"])).toBeGreaterThan(widthFor("a", "", ["abcdef"]));
  });

  it("are found by their place", () => {
    const edges = edgesOf([100, 50, 200]);
    expect(edges).toEqual([0, 100, 150, 350]);
    expect(columnsBetween(edges, 0, 90)).toEqual([0, 1]);
    expect(columnsBetween(edges, 100, 160)).toEqual([1, 3]);
    expect(columnsBetween(edges, 340, 900)).toEqual([2, 3]);
  });
});
