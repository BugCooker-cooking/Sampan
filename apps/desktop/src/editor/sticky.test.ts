import { expect, test } from "vitest";
import type { OutlineItem } from "../bindings/OutlineItem";
import { stickyLines } from "./sticky";
import { type Placed, visible } from "./stripe";

const item = (depth: number, line: number, lastLine: number) =>
  ({ depth, lastLine, span: { line, column: 0, endColumn: 1 } }) as OutlineItem;

// A class from line 2 to 40, with a method from 5 to 20 and one from 22 to 30.
const items = [item(0, 2, 40), item(1, 5, 20), item(1, 22, 30)];
/** Every line has the same height, and `top` is the first that can be seen. */
const from = (top: number) => stickyLines(items, (covered) => top + covered);

test("keeps the headers of what is around the first line", () => {
  expect(from(0)).toEqual([]);
  expect(from(2)).toEqual([]);
  expect(from(3)).toEqual([2]);
  expect(from(5)).toEqual([2, 5]);
  expect(from(12)).toEqual([2, 5]);
});

test("a method takes its header along when it ends", () => {
  expect(from(18)).toEqual([2, 5]);
  expect(from(19)).toEqual([2]);
  expect(from(20)).toEqual([2]);
  expect(from(22)).toEqual([2, 22]);
  expect(from(40)).toEqual([]);
});

test("shows the worst mark where several meet, above the others", () => {
  const mark = (y: number, look: Placed["look"]): Placed => ({ y, look, at: y });
  expect(visible([mark(4, "error"), mark(4, "use"), mark(9, "use"), mark(1, "warning")]).map((m) => `${m.y} ${m.look}`)).toEqual(["9 use", "1 warning", "4 error"]);
});
