// The keys of the actions: those of IntelliJ IDEA, unless other ones were
// chosen in the settings. This knows nothing of what the actions do, so that
// every part of the window can show their keys.

import { isMac } from "./host/platform";
import { get } from "./state";

/** Physical keys, such as `Mod+Shift+F`. `Mod` is Cmd on a Mac and Ctrl elsewhere. Others can follow after a space. */
export interface Keys {
  mac?: string;
  other?: string;
}

const standard = new Map<string, string>();

export function setStandardKeys(all: readonly (Keys & { id: string })[]): void {
  for (const { id, mac, other } of all) standard.set(id, (isMac ? mac : other) ?? "");
}

const split = (keys: string | undefined): string[] => keys?.split(" ").filter(Boolean) ?? [];

export const standardKeys = (id: string): string[] => split(standard.get(id));
/** The combinations that start an action. */
export const keysOf = (id: string): string[] => split(get().settings.keymap[id] ?? standard.get(id));

const symbols: Record<string, string> = {
  Mod: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧", BracketLeft: "[", BracketRight: "]", Comma: ",", Semicolon: ";", Slash: "/", Minus: "-", Equal: "=", Period: ".", Quote: "'", Backquote: "`", Backslash: "\\",
  ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓",
};

/** IDEA shows these on a Mac only. */
const macSymbols: Record<string, string> = { Enter: "⏎", Insert: "Ins", Backspace: "⌫", Delete: "⌦", Escape: "⎋", Tab: "⇥" };

/** A combination as it is printed in menus. */
export function written(keys: string, mac = isMac): string {
  if (keys === "DoubleShift") return mac ? "⇧⇧" : "Shift Shift";
  if (keys === "DoubleCtrl") return mac ? "⌃⌃" : "Ctrl Ctrl";
  // A Mac shows ⌃⌥⇧⌘ in this order, whatever order they are written in.
  const order = mac ? ["Ctrl", "Alt", "Shift", "Mod"] : ["Mod", "Ctrl", "Alt", "Shift"];
  const rank = (part: string) => (order.includes(part) ? order.indexOf(part) : order.length);
  const parts = keys.split("+").sort((a, b) => rank(a) - rank(b));
  if (mac) return parts.map((p) => macSymbols[p] ?? symbols[p] ?? p).join("");
  return parts.map((p) => (p === "Mod" ? "Ctrl" : p.length > 1 && !/^(Alt|Shift|F\d+)$/.test(p) ? (symbols[p] ?? p) : p)).join("+");
}

/** How the keys of an action are written, or nothing if it has none. */
export function shortcut(id: string): string {
  const [keys] = keysOf(id);
  return keys ? written(keys) : "";
}
