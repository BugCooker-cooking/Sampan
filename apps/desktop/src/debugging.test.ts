import { expect, test } from "vitest";
import { Memory } from "./debugging";

const texts = (entries: Record<string, string>) => new Map(Object.entries(entries));

test("what is different from the stop before has changed", () => {
  const memory = new Memory();
  expect([...memory.changes(1, "pay 2", texts({ count: "1", name: "Tea" }))]).toEqual([]);
  expect([...memory.changes(2, "pay 2", texts({ count: "2", name: "Tea", total: "8" }))]).toEqual(["count"]);
  // Asking again gives the same answer, also with more to look at.
  expect([...memory.changes(2, "pay 2", texts({ count: "2", name: "Tea", total: "9" }))]).toEqual(["count"]);
  expect([...memory.changes(3, "pay 2", texts({ count: "2", name: "Tea", total: "9" }))]).toEqual([]);
});

test("a variable of another method is another variable", () => {
  const memory = new Memory();
  memory.changes(1, "pay 2", texts({ count: "1" }));
  expect([...memory.changes(2, "check 3", texts({ count: "5" }))]).toEqual([]);
  expect([...memory.changes(3, "pay 2", texts({ count: "5" }))]).toEqual([]);
});

test("looking at the caller does not forget the stop before", () => {
  const memory = new Memory();
  memory.changes(1, "pay 2", texts({ count: "1" }));
  memory.changes(2, "pay 2", texts({ count: "2" }));
  memory.changes(2, "main 1", texts({ args: "0" }));
  expect([...memory.changes(2, "pay 2", texts({ count: "2" }))]).toEqual(["count"]);
});
