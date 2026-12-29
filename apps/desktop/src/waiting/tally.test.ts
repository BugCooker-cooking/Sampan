import { expect, test } from "vitest";
import { afterTurn, dayOf, readTally } from "./tally";

const today = "2026-12-25";
const empty = readTally(null, today);

test("counts the turns of a day and starts again with the next one", () => {
  const tally = afterTurn(afterTurn(empty, 61.4, 3), 30, 0);
  expect(tally).toEqual({ day: today, turns: 2, seconds: 91, files: 3 });
  expect(readTally(JSON.stringify(tally), today)).toEqual(tally);
  expect(readTally(JSON.stringify(tally), "2026-12-26")).toEqual({ day: "2026-12-26", turns: 0, seconds: 0, files: 0 });
});

test("survives anything in the storage", () => {
  for (const text of ["", "null", "[]", "7", "{", '{"turns":"many"}']) expect(readTally(text, today)).toEqual(empty);
  expect(readTally(JSON.stringify({ day: today, turns: -4, seconds: 12.7, files: 1e999 }), today)).toEqual({ ...empty, seconds: 12 });
});

test("a day has the date of the place one is at", () => {
  expect(dayOf(new Date(2026, 0, 5, 23, 59))).toBe("2026-01-05");
});
