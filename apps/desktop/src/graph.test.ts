import { expect, test } from "vitest";
import { type GraphRow, layOut } from "./graph";

/** `M:A,F` is a commit and its parents. */
const draw = (text: string) => layOut(text.split(" ").map((c) => {
  const [id = "", parents] = c.split(":");
  return { id, parents: parents ? parents.split(",") : [] };
}));
const columns = (rows: GraphRow[]) => rows.map((row) => row.column);

test("a single line", () => {
  const rows = draw("C:B B:A A");
  expect(columns(rows)).toEqual([0, 0, 0]);
  expect(rows.map((row) => row.colour)).toEqual([0, 0, 0]);
  expect(rows[0]).toMatchObject({ from: [], to: [{ column: 0 }], width: 1 });
  expect(rows[2]).toMatchObject({ from: [{ column: 0 }], to: [] });
});

test("a branch runs next to the main line until it is merged", () => {
  //  M
  //  |\
  //  | F2
  //  B |
  //  | F1
  //  |/
  //  A
  const rows = draw("M:B,F2 F2:F1 B:A F1:A A");
  expect(columns(rows)).toEqual([0, 1, 0, 1, 0]);
  expect(rows[0]?.to.map((line) => line.column)).toEqual([0, 1]);
  expect(rows[2]?.past).toEqual([{ column: 1, colour: 1 }]);
  expect(rows[4]?.from.map((line) => line.column)).toEqual([0, 1]);
});

test("columns are used again", () => {
  const rows = draw("M:B,X X:B B:A,Y Y:A A");
  expect(columns(rows)).toEqual([0, 1, 0, 1, 0]);
  expect(rows[3]?.colour).not.toBe(rows[1]?.colour);
});

test("two branches that nobody has merged", () => {
  const rows = draw("X:A Y:A A");
  expect(columns(rows)).toEqual([0, 1, 0]);
  expect(rows[2]).toMatchObject({ width: 2, to: [] });
});
