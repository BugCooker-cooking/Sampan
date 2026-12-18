import { expect, it } from "vitest";
import { combination } from "./keys";

const press = (code: string, held: string[] = []) => ({
  code, metaKey: held.includes("meta"), ctrlKey: held.includes("ctrl"), altKey: held.includes("alt"), shiftKey: held.includes("shift"),
});

it("uses the physical key, because Alt changes what a Mac key types", () => {
  expect(combination(press("KeyB", ["meta", "alt"]), true)).toBe("Mod+Alt+B");
  expect(combination(press("KeyR", ["ctrl"]), true)).toBe("Ctrl+R");
  expect(combination(press("KeyR", ["ctrl"]), false)).toBe("Mod+R");
  expect(combination(press("Digit1", ["alt"]), false)).toBe("Alt+1");
  expect(combination(press("F10", ["shift"]), false)).toBe("Shift+F10");
});
