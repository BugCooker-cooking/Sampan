import type { IBufferLine } from "@xterm/xterm";
import { expect, it } from "vitest";
import { findInTerminal } from "./terminalFind";

// An empty string is the trailing cell of a double-width character, null is a blank cell.
function screen(rows: { cells: (string | null)[]; wrapped?: boolean }[]) {
  const lines = rows.map(({ cells, wrapped }) => ({
    length: cells.length, isWrapped: !!wrapped,
    getCell(x: number) {
      if (x >= cells.length) return;
      return { getChars: () => cells[x] || "", getWidth: () => cells[x] === "" ? 0 : cells[x + 1] === "" ? 2 : 1 };
    },
    translateToString(trim: boolean, from = 0, end = cells.length) {
      const text = cells.slice(from, end).map((v) => v ?? " ").join("");
      return trim ? text.trimEnd() : text;
    },
  } as IBufferLine));
  return { length: rows.length, getLine: (y: number) => lines[y] };
}

it("matches across soft wraps, including the gap before a wide character", () => {
  const buffer = screen([
    { cells: ["a", "界", "", "b", null] },
    { cells: ["中", "", "😀", "", "e\u0301"], wrapped: true },
    { cells: ["s", "a", "m", "e", "!"] },
  ]);
  const hits = (q: string) => findInTerminal(buffer, 5, q, false).hits;
  expect(hits("B中😀")).toEqual([{ row: 0, column: 3, length: 6 }]);
  expect(hits("😀e\u0301")).toEqual([{ row: 1, column: 2, length: 3 }]);
  expect(hits("界")).toEqual([{ row: 0, column: 1, length: 2 }]);
  expect(hits("e\u0301s")).toHaveLength(0);
  expect(hits("")).toHaveLength(0);
});

it("keeps both halves of a wide glyph just before another wide glyph wraps", () => {
  const buffer = screen([
    { cells: ["a", "b", "界", ""] },
    { cells: ["文", "", "c", "d"], wrapped: true },
  ]);
  expect(findInTerminal(buffer, 4, "界文c", true).hits).toEqual([{ row: 0, column: 2, length: 5 }]);
});

it("searches literal text, honours case, and keeps the latest matches under the limit", () => {
  const buffer = screen([{ cells: [..."a.*A.*"] }, { cells: [..."A.*a.*"] }]);
  expect(findInTerminal(buffer, 6, "a.*", true).hits).toEqual([
    { row: 0, column: 0, length: 3 }, { row: 1, column: 3, length: 3 },
  ]);
  expect(findInTerminal(buffer, 6, "a.*", false, 2)).toEqual({ more: true, hits: [
    { row: 1, column: 0, length: 3 }, { row: 1, column: 3, length: 3 },
  ] });
});

it("bounds a very long wrapped log without losing hits across a block boundary", () => {
  const buffer = screen(Array.from({ length: 129 }, (_, y) => ({
    cells: [...(y === 64 ? "abcD" : y === 65 ? "EFxx" : "xxxx")], wrapped: y !== 0,
  })));
  expect(findInTerminal(buffer, 4, "DEF", true).hits).toEqual([{ row: 64, column: 3, length: 3 }]);
  const result = findInTerminal(buffer, 4, "x", true, 300);
  expect(result.more).toBe(true);
  expect(result.hits).toHaveLength(300);
  expect(new Set(result.hits.map((hit) => 4 * hit.row + hit.column)).size).toBe(300);
});

it("does not count the same terminal cell twice at an overlapping search boundary", () => {
  const buffer = screen(Array.from({ length: 65 }, (_, y) => ({ cells: [..."aaa"], wrapped: !!y })));
  const { hits } = findInTerminal(buffer, 3, "aa", true);
  expect(hits).toHaveLength(97);
  const starts = hits.map((hit) => hit.row * 3 + hit.column);
  expect(starts.every((at, i) => !i || starts[i - 1]! + 2 <= at)).toBe(true);
});
