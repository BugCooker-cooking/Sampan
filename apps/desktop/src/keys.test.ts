import { expect, it } from "vitest";
import { combination, DoubleModifier, inputMethodKey, terminalShortcut } from "./keys";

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

const stroke = (type: "keydown" | "keyup", key: string, timeStamp: number, extra: Partial<KeyboardEvent> = {}) => ({
  ...press(key + "Left", type === "keydown" ? [key === "Control" ? "ctrl" : "shift"] : []),
  type, key, timeStamp, getModifierState: () => false, ...extra,
}) as KeyboardEvent;

const tap = (keys: DoubleModifier, key: string, start: number, extra: Partial<KeyboardEvent> = {}) => {
  expect(keys.read(stroke("keydown", key, start, extra))).toBeUndefined();
  return keys.read(stroke("keyup", key, start + 25, extra));
};

it("detects bare double taps only after two independent releases, including right Control on macOS", () => {
  for (const [key, binding] of [["Shift", "DoubleShift"], ["Control", "DoubleCtrl"]] as const) {
    for (const side of ["Left", "Right"]) {
      const keys = new DoubleModifier();
      const code = key + side;
      expect(tap(keys, key, 0, { code })).toBeUndefined();
      expect(tap(keys, key, 180, { code })).toBe(binding);
      expect(tap(keys, key, 230, { code })).toBeUndefined();
      expect(tap(keys, key, 571, { code })).toBeUndefined();
    }
  }
  const keys = new DoubleModifier();
  expect(tap(keys, "Shift", 0)).toBeUndefined();
  expect(tap(keys, "Control", 40)).toBeUndefined();
  expect(tap(keys, "Shift", 80)).toBeUndefined();
  expect(tap(keys, "Meta", 120)).toBeUndefined();
  expect(tap(keys, "Meta", 170)).toBeUndefined();
});

it("does not use a chord, a held modifier, a stray release or an interrupted press as the first tap", () => {
  const keys = new DoubleModifier();
  const read = (type: "keydown" | "keyup", key: string, at: number, extra: Partial<KeyboardEvent> = {}) =>
    expect(keys.read(stroke(type, key, at, extra))).toBeUndefined();
  read("keydown", "Shift", 0);
  read("keydown", "A", 10);
  read("keyup", "Shift", 20);
  expect(tap(keys, "Shift", 70)).toBeUndefined();
  read("keyup", "Shift", 102);
  read("keydown", "Control", 110);
  read("keyup", "Control", 750);
  expect(tap(keys, "Control", 760)).toBeUndefined();
  read("keydown", "Control", 790);
  read("keydown", "Control", 800, { repeat: true });
  read("keyup", "Control", 810);
  expect(tap(keys, "Control", 820)).toBeUndefined();
  keys.reset();
  expect(tap(keys, "Control", 850)).toBeUndefined();
  read("keydown", "Control", 880);
  read("keydown", "Control", 890, { code: "ControlRight" });
  read("keyup", "Control", 900);
  read("keyup", "Control", 910, { code: "ControlRight" });
  expect(tap(keys, "Control", 930)).toBeUndefined();
});

it("leaves IME, dead-key and AltGr events alone", () => {
  for (const extra of [{ isComposing: true }, { keyCode: 229 }, { key: "Process" }, { key: "Dead" }, { key: "AltGraph" }]) {
    const keys = new DoubleModifier();
    expect(inputMethodKey(stroke("keydown", "Enter", 0, extra))).toBe(true);
    expect(tap(keys, "Shift", 30, extra)).toBeUndefined();
    expect(tap(keys, "Shift", 100)).toBeUndefined();
  }
  const altGr = stroke("keydown", "s", 0, {
    ...press("KeyS", ["ctrl", "alt"]), getModifierState: (key) => key === "AltGraph",
  });
  expect(inputMethodKey(altGr, false)).toBe(true);
  expect(inputMethodKey(stroke("keydown", "s", 1, press("KeyS", ["ctrl", "alt"])), false)).toBe(false);
});

it("lets the shell handle control keys and lets the IDE open its quick pickers", () => {
  for (const mac of [true, false]) {
    expect(terminalShortcut("runAnything", "DoubleCtrl", mac)).toBe(true);
    expect(terminalShortcut("search", "DoubleShift", mac)).toBe(true);
    expect(terminalShortcut("terminal", "Alt+F12", mac)).toBe(true);
    expect(terminalShortcut("terminalCompanion", "Alt+Shift+F12", mac)).toBe(true);
    expect(terminalShortcut("terminalCompanion", "Mod+C", mac)).toBe(false);
    expect(terminalShortcut("stepOver", "F8", mac)).toBe(false);
    expect(terminalShortcut("runHere", "Ctrl+Shift+R", mac)).toBe(false);
    for (const key of mac ? ["Ctrl+Tab", "Ctrl+R", "Mod+K", "Mod+C", "Mod+V", "Mod+F"] :
      ["Mod+Tab", "Mod+Shift+Tab", "Mod+D", "Mod+Shift+F", "Mod+Shift+C", "Mod+Shift+V"]) {
      expect(terminalShortcut("runAnything", key, mac)).toBe(false);
    }
  }
});

it("ignores the IME commit and language switch without delaying Double Ctrl", () => {
  const keys = new DoubleModifier();
  keys.committed(100);
  expect(tap(keys, "Shift", 105)).toBeUndefined();
  expect(tap(keys, "Shift", 210)).toBeUndefined();
  expect(tap(keys, "Control", 245)).toBeUndefined();
  expect(tap(keys, "Control", 335)).toBe("DoubleCtrl");
  expect(tap(keys, "Shift", 601)).toBeUndefined();
  expect(tap(keys, "Shift", 870)).toBeUndefined();
  expect(tap(keys, "Shift", 1010)).toBe("DoubleShift");
});
