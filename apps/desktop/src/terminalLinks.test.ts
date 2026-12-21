import type { IBufferLine } from "@xterm/xterm";
import { expect, test } from "vitest";
import { sourceLinks, terminalLine } from "./terminalLinks";

test("opens stack frames only once, preserving Java inner class resolution", () => {
  const text = "  at example.Order$Item.price(Order.java:55)";
  const links = sourceLinks(text, "/repo");
  expect(links).toHaveLength(1);
  expect(links[0]).toMatchObject({ line: 55, target: { className: "example.Order$Item" } });
  expect(text.slice(links[0]!.start, links[0]!.end)).toBe("Order.java:55");
});

test("understands CLI positions, Maven diagnostics and paths containing spaces", () => {
  const text = "修复 src/订单.java:21:8 and \"lib/Files here.ts\":41 /repo/Api.java:[32,5] (settings.xml#L8C7) \x60docs/README.md:9\x60";
  const links = sourceLinks(text, "/repo");
  expect(links.map(({ line, target }) => [line, target])).toEqual([
    [21, { path: "/repo/src/订单.java", column: 8 }],
    [41, { path: "/repo/lib/Files here.ts", column: 1 }],
    [32, { path: "/repo/Api.java", column: 5 }],
    [8, { path: "/repo/settings.xml", column: 7 }],
    [9, { path: "/repo/docs/README.md", column: 1 }],
  ]);
  expect(links.map((l) => text.slice(l.start, l.end))).toContain("/repo/Api.java:[32,5]");
});

test("normalizes project paths on Windows and respects a terminal's launch folder", () => {
  const links = sourceLinks("c:\\Work\\src\\Main.java:5 ./inner/button.ts:4:2 src/docs.md", "C:\\Work", "C:\\Work\\mod");
  expect(links.map((l) => l.target)).toEqual([
    { path: "C:\\Work\\src\\Main.java", column: 1 },
    { path: "C:\\Work\\mod\\inner\\button.ts", column: 2 },
    { path: "C:\\Work\\mod\\src\\docs.md", column: 1 },
  ]);
  expect(sourceLinks("\\\\?\\C:\\Work\\src\\Main.java:9", "C:\\Work")[0]?.target)
    .toEqual({ path: "C:\\Work\\src\\Main.java", column: 1 });
  expect(sourceLinks("\\\\?\\C:\\Other\\src\\Main.java:9 \\\\?\\UNC\\host\\repo\\src\\A.java", "C:\\Work")).toEqual([]);
});

test("ignores URLs, traversal, non-project paths, metadata and invalid line numbers", () => {
  for (const bad of [
    "/repo2/src/A.java:2", "/tmp/A.java:23", "../sibling/A.java:1", "src/../x.txt:5",
    "https://example.org/file.java:20", "file:///repo/src/file.txt:6", "file.js:0", "text.java:-1",
    ".git/hooks/something.sh:3", "\\\\server\\file.xml:42", "2025-05-01 18:39:44",
  ]) expect(sourceLinks(bad, "/repo"), bad).toEqual([]);
});

test("calculates inclusive terminal cell ranges across wraps and wide characters", () => {
  const rows = [["调", "", "😀", "", " ", "s", "r", "c"], ["/", "A", ".", "t", "s", ":", "1", "2"]];
  const { text, range } = terminalLine({ getLine(y) {
    const row = rows[y];
    return row && { isWrapped: y > 0, length: row.length, getCell(i: number) {
      return { getChars: () => row[i], getWidth: () => !row[i] ? 0 : row[i + 1] === "" ? 2 : 1 };
    } } as IBufferLine;
  } }, 2);
  expect(text).toBe("调😀 src/A.ts:12");
  expect(range(sourceLinks(text, "/repo")[0]!)).toEqual({ start: { x: 6, y: 1 }, end: { x: 8, y: 2 } });
});
