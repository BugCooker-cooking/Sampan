import { Text } from "@codemirror/state";
import { expect, test, vi } from "vitest";

vi.mock("./documents", () => ({ isFromDisk: () => true }));
const { conflictsIn, decide } = await import("./conflicts");

const doc = (text: string) => Text.of(text.split("\n"));
const solve = (text: string, what: "ours" | "theirs" | "both") => {
  const before = doc(text);
  const [conflict] = conflictsIn(before);
  if (!conflict) return text;
  const { from, to, insert } = decide(before, conflict, what);
  return before.replace(from, to, doc(insert)).toString();
};

const simple = "a\n<<<<<<< HEAD\nmine 1\nmine 2\n=======\nyours\n>>>>>>> feature/pay\nz";

test("conflicts are found, with the names of both sides", () => {
  expect(conflictsIn(doc(simple))).toEqual([{ start: 2, base: null, middle: 5, end: 7, ours: "HEAD", theirs: "feature/pay" }]);
  expect(conflictsIn(doc("=======\na heading\n======="))).toEqual([]);
  expect(conflictsIn(doc("<<<<<<< HEAD\nnever closed"))).toEqual([]);
});

test("one side, or both", () => {
  expect(solve(simple, "ours")).toBe("a\nmine 1\nmine 2\nz");
  expect(solve(simple, "theirs")).toBe("a\nyours\nz");
  expect(solve(simple, "both")).toBe("a\nmine 1\nmine 2\nyours\nz");
});

test("a side can be empty", () => {
  expect(solve("a\n<<<<<<< HEAD\n=======\nnew\n>>>>>>> b\nz", "ours")).toBe("a\nz");
  expect(solve("<<<<<<< HEAD\n=======\nnew\n>>>>>>> b", "ours")).toBe("");
});

test("the common version is never taken", () => {
  const text = "<<<<<<< HEAD\nmine\n||||||| 1234567\nold\n=======\nyours\n>>>>>>> b\n";
  expect(solve(text, "both")).toBe("mine\nyours\n");
});
