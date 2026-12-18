import { EditorSelection, EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { activeBlock, depths, indentOf } from "./guides";

const code = [
  "class Order {",
  "    void pay() {",
  "        check();",
  "",
  "        if (paid) {",
  "\t\t\treturn;",
  "        }",
  "    }",
  "",
  "    void ship() {",
  "    }",
  "}",
].join("\n");

const at = (line: number) => {
  const state = EditorState.create({ doc: code });
  return state.update({ selection: EditorSelection.cursor(state.doc.line(line).from + 2) }).state;
};

test("measures indentation in columns, with tabs up to the next stop", () => {
  expect(indentOf("    x", 4)).toBe(4);
  expect(indentOf("\t\tx", 4)).toBe(8);
  expect(indentOf("  \tx", 4)).toBe(4);
  expect(indentOf("   ", 4)).toBeNull();
});

test("a blank line belongs to the block it is in", () => {
  const depth = depths(at(1).doc, 4);
  expect(depth(4)).toBe(8);
  expect(depth(9)).toBe(4);
  expect(depth(6)).toBe(12);
});

test("the guide of the block with the cursor runs between its first and last line", () => {
  const state = at(3);
  const depth = depths(state.doc, 4);
  expect(activeBlock(state, depth, 4)).toEqual({ column: 4, from: 2, to: 8 });
  expect(activeBlock(at(6), depth, 4)).toEqual({ column: 8, from: 5, to: 7 });
  expect(activeBlock(at(10), depth, 4)).toEqual({ column: 0, from: 1, to: 12 });
  expect(activeBlock(at(1), depth, 4)).toBeNull();
});
