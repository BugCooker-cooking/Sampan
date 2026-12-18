import { expect, test } from "vitest";
import { fill } from "./i18n";

test("numbers have the right word next to them", () => {
  const text = "{count|file still has|files still have} conflicts in {name}";
  expect(fill(text, { count: 1, name: "shop" })).toBe("1 file still has conflicts in shop");
  expect(fill(text, { count: 3, name: "shop" })).toBe("3 files still have conflicts in shop");
  expect(fill("{count|file|files}", { count: 0 })).toBe("0 files");
  expect(fill("{missing} stays", {})).toBe("{missing} stays");
});
