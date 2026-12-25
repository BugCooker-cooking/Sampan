import { isMac } from "./host/platform";

/** The combination as a string such as `Mod+Shift+F`. */
export function combination(e: Pick<KeyboardEvent, "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, mac = isMac): string {
  const key = e.code.replace(/^(Key|Digit)/, "");
  const parts: string[] = [];
  if (mac ? e.metaKey : e.ctrlKey) parts.push("Mod");
  if (mac && e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  return [...parts, key].join("+");
}

let composing: EventTarget | null = null;

/** Some webviews report Process or 229 on the key that commits the candidate,
 * after sending compositionend. AltGr may look like a Ctrl+Alt shortcut. */
export function inputMethodKey(e: KeyboardEvent, mac = isMac): boolean {
  return (composing !== null && composing === e.target) || e.isComposing || e.keyCode === 229 ||
    e.key === "Process" || e.key === "Dead" || e.key === "AltGraph" || (!mac && e.getModifierState("AltGraph"));
}

const tapWindow = 320;
const shiftWindow = 250;
type Tap = { code: string; time: number };

/** Only two complete, unaccompanied presses count. In particular, the Shift
 * released after typing an uppercase letter is not the first tap. */
export class DoubleModifier {
  private down?: Tap;
  private first?: Tap;
  private ignoreShiftUntil = 0;

  // On Windows the Shift committing the candidate may arrive *after* the
  // compositionend. Do not pair it with the switch back to Chinese.
  committed(at: number) {
    this.reset();
    this.ignoreShiftUntil = at + tapWindow;
  }

  reset() {
    this.down = this.first = undefined;
  }

  read(e: KeyboardEvent): "DoubleShift" | "DoubleCtrl" | undefined {
    const shift = e.key === "Shift";
    if ((shift && e.timeStamp < this.ignoreShiftUntil) || (!shift && e.key !== "Control") || e.repeat || e.altKey || e.metaKey || (shift ? e.ctrlKey : e.shiftKey) || inputMethodKey(e)) {
      this.reset();
      return;
    }
    const code = e.code || e.key;
    const time = e.timeStamp;
    if (e.type === "keydown" && !this.down) {
      this.down = { code, time };
      return;
    }
    const { down, first } = this;
    this.reset();
    if (e.type !== "keyup" || !down || down.code !== code || time - down.time > (shift ? 180 : tapWindow)) return;
    if (first?.code === code && time - first.time <= (shift ? shiftWindow : tapWindow)) return shift ? "DoubleShift" : "DoubleCtrl";
    this.first = { code, time };
  }
}

/** A double press cannot span two controls, windows or IME sessions. */
export function watchModifiers(taps: DoubleModifier) {
  const clear = () => { composing = null; taps.reset(); };
  window.addEventListener("compositionstart", (e) => { taps.reset(); composing = e.target; }, true);
  window.addEventListener("compositionend", e => { clear(); taps.committed(e.timeStamp); }, true);
  window.addEventListener("beforeinput", () => taps.reset(), true);
  window.addEventListener("input", () => taps.reset(), true);
  window.addEventListener("keydown", e => {
    if (e.keyCode === 229 || e.key === "Process") taps.committed(e.timeStamp);
  }, true);
  window.addEventListener("blur", clear);
  window.addEventListener("focusin", clear, true);
  window.addEventListener("pointerdown", () => taps.reset(), true);
  document.addEventListener("visibilitychange", clear);
}

/** A shell and full-screen TUIs own their control and function keys, even
 * when the same keys elsewhere in the IDE run, debug or navigate. */
export function terminalShortcut(action: string, key: string, mac = isMac): boolean {
  if (key === "DoubleShift" || key === "DoubleCtrl") return true;
  if (!["terminal", "terminalCompanion", "search", "runAnything", "actions", "settings"].includes(action)) return false;
  if (mac) return !key.startsWith("Ctrl+") && !["Mod+F", "Mod+K", "Mod+C", "Mod+V"].includes(key);
  return !/^Mod\+[A-Z]$/.test(key) && !["Mod+Tab", "Mod+Shift+Tab", "Mod+Shift+F", "Mod+Shift+C", "Mod+Shift+V"].includes(key);
}
