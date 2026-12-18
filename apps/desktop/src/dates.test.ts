import { expect, test } from "vitest";
import { exactly, when } from "./dates";

test("moments are told as briefly as possible", () => {
  const now = new Date(2026, 2, 9, 8, 30);
  const at = (...parts: [number, number, number, number, number]) => when(new Date(...parts).getTime() / 1000, (key) => key, now);
  expect(at(2026, 2, 9, 7, 5)).toBe("date.today 07:05");
  expect(at(2026, 2, 8, 23, 59)).toBe("date.yesterday 23:59");
  expect(at(2026, 0, 2, 3, 4)).toBe("01-02 03:04");
  expect(at(2025, 11, 31, 12, 0)).toBe("2025-12-31");
  expect(exactly(new Date(2026, 2, 9, 7, 5, 3).getTime() / 1000)).toBe("2026-03-09 07:05:03");
});
