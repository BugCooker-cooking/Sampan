import { expect, test } from "vitest";
import type { TestNode } from "./bindings/TestNode";
import type { TestState } from "./bindings/TestState";
import { apply, nextFailure, rowsOf, seconds, type Tree } from "./testing";

const node = (id: number, parent: number, name: string, state: TestState, more: Partial<TestNode> = {}): TestNode => ({
  id, parent, name, state, isTest: !/^[A-Z]/.test(name), className: "A", method: /^[A-Z]/.test(name) ? "" : name, millis: null, message: "", isComparison: false, place: null, ...more,
});

const build = (nodes: TestNode[], last = new Map<string, TestState>()): Tree => {
  const tree: Tree = { nodes: new Map(), children: new Map(), summary: { total: 0, passed: 0, failed: 0, skipped: 0, millis: 0 } };
  apply(tree, nodes, last);
  return tree;
};

const all = { passed: true, skipped: true, byTime: false };
const names = (tree: Tree, filter = all, open = new Map<number, boolean>()) => rowsOf(tree, open, filter).map(({ node, depth }) => `${"  ".repeat(depth)}${node.name}`);

const some = [
  node(1, 0, "Prices", "failed"), node(2, 1, "adds", "passed", { millis: 5 }), node(3, 1, "odd", "failed"), node(4, 3, "[1]", "passed", { method: "odd" }),
  node(5, 3, "[2]", "failed", { method: "odd" }), node(6, 1, "later", "skipped"), node(7, 1, "slow", "passed", { millis: 900 }),
];

test("a tree shows what is asked for", () => {
  const tree = build(some);
  expect(names(tree)).toEqual(["Prices", "  adds", "  odd", "    [1]", "    [2]", "  later", "  slow"]);
  expect(names(tree, { passed: false, skipped: false, byTime: false })).toEqual(["Prices", "  odd", "    [2]"]);
  expect(names(tree, { ...all, byTime: true }).slice(0, 3)).toEqual(["Prices", "  slow", "  adds"]);
  expect(names(tree, all, new Map([[3, false]]))).not.toContain("    [1]");
});

test("failures are found one after the other", () => {
  const tree = build([...some, node(8, 0, "Other", "failed"), node(9, 8, "breaks", "broken")]);
  expect(nextFailure(tree, 0, 1)).toBe(5);
  expect(nextFailure(tree, 5, 1)).toBe(9);
  expect(nextFailure(tree, 9, 1)).toBeNull();
  expect(nextFailure(tree, 9, -1)).toBe(5);
  expect(nextFailure(tree, 7, -1)).toBe(5);
});

test("the last result belongs to the method and not to one of its calls", () => {
  const last = new Map<string, TestState>();
  build(some, last);
  expect(last.get("A#odd")).toBe("failed");
  apply(build(some), [node(4, 3, "[1]", "passed", { method: "odd" })], last);
  expect(last.get("A#odd")).toBe("failed");
  expect(last.get("A#")).toBe("failed");
});

test("times are short", () => {
  expect([0, 999, 1234, 12_345, 61_000].map(seconds)).toEqual(["0 ms", "999 ms", "1.23 s", "12.3 s", "1 min 1 s"]);
});
