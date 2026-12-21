import { expect, test } from "vitest";
import { placeOf, splitKeys } from "./tooltips";

test("keys at the end of a title stand apart", () => {
  expect(splitKeys("运行 ⌃R")).toEqual({ words: "运行", keys: "⌃R" });
  expect(splitKeys("Search Everywhere Ctrl+Shift+F10")).toEqual({ words: "Search Everywhere", keys: "Ctrl+Shift+F10" });
  expect(splitKeys("Next F2")).toEqual({ words: "Next", keys: "F2" });
  expect(splitKeys("设置 ⌘,")).toEqual({ words: "设置", keys: "⌘," });
  // These only look a little like keys.
  for (const text of ["Order.java", "/Users/a/b F", "JDK 21", "12 files", "⌃R"]) expect(splitKeys(text)).toEqual({ words: text, keys: "" });
});

test("a tip stays in the window and beside the strips", () => {
  const room = { width: 1000, height: 600 };
  const size = { width: 80, height: 24 };
  const box = (left: number, top: number, width = 30, height = 30) => ({ left, top, right: left + width, bottom: top + height });
  expect(placeOf(box(500, 100), size, room, null)).toEqual({ left: 475, top: 137 });
  expect(placeOf(box(500, 560), size, room, null)).toEqual({ left: 475, top: 529 });
  expect(placeOf(box(980, 100, 20), size, room, null)).toEqual({ left: 916, top: 137 });
  expect(placeOf(box(200, 100, 400), size, room, null)).toEqual({ left: 200, top: 137 });
  expect(placeOf(box(5, 100), size, room, "right")).toEqual({ left: 42, top: 103 });
  expect(placeOf(box(965, 100), size, room, "left")).toEqual({ left: 878, top: 103 });
});
