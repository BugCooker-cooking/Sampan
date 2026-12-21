import { Chunk } from "@codemirror/merge";
import { Text } from "@codemirror/state";
import { expect, test } from "vitest";
import type { OutlineItem } from "../bindings/OutlineItem";
import { changedLines, reviewLinks } from "./review";

const item = (name: string, line: number, lastLine: number, depth: number, kind: OutlineItem["kind"] = "method"): OutlineItem => ({
  name, kind, span: { line, column: 0, endColumn: 1 }, lastLine, depth, detail: "", nature: null, access: "public",
  isStatic: false, isAbstract: false, isDeprecated: false,
});

test("labels edits inside overloaded methods and nested classes", () => {
  const items = [
    item("Shop", 0, 30, 0, "class"), item("pay()", 1, 9, 1), item("pay(int n)", 11, 17, 1),
    item("Order", 18, 29, 1, "class"), item("price", 19, 19, 2, "field"), item("pay()", 21, 28, 2),
  ];
  const edits = [3, 7, 15, 19, 23].map((line) => ({ first: line, last: line, target: line, deleted: false }));
  const links = reviewLinks(edits, items, []);
  expect(links[1]?.declaration).toEqual(items[2]!.span);
  expect(links.map(({ label, line }) => [label, line])).toEqual([
    ["Shop.pay()", 3], ["Shop.pay(int n)", 15], ["Shop.Order.price", 19], ["Shop.Order.pay()", 23],
  ]);
});

test("deleting a statement still links to the surviving method declaration", () => {
  const before = Text.of(["class A {", "  void run() {", "    old();", "  }", "}"]);
  const after = Text.of(["class A {", "  void run() {", "  }", "}"]);
  const ranges = changedLines(Chunk.build(before, after), before, after);
  const items = [item("A", 0, 3, 0, "class"), item("run()", 1, 2, 1)];
  const [link] = reviewLinks(ranges, items, [item("A", 0, 4, 0, "class"), item("run()", 1, 3, 1)]);
  expect(link).toEqual({ label: "A.run()", kind: "method", line: 2, deleted: false, declaration: items[1]!.span });
});

test("a pure deletion is located using the old file and points to the surviving line", () => {
  const before = Text.of(["class A {", "  void gone() {}", "  int x;", "}"]);
  const after = Text.of(["class A {", "  int x;", "}"]);
  const ranges = changedLines(Chunk.build(before, after), before, after);
  expect(reviewLinks(ranges, [], [item("A", 0, 3, 0, "class"), item("gone()", 1, 1, 1)]))
    .toEqual([{ label: "A.gone()", kind: "method", line: 1, deleted: true }]);
});
