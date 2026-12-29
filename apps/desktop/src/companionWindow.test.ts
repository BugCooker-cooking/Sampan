import { beforeEach, describe, expect, it, vi } from "vitest";

// Two windows that behave like the ones of the systems, with their quirks.
type Frame = { x: number; y: number; width: number; height: number };
type Shape = { frame: Frame; maximized: boolean };

const desk = vi.hoisted(() => ({
  isMac: false, window: null as unknown, toasts: [] as string[],
}));
vi.mock("./host/api", () => ({ call: vi.fn(async () => null), inDesktopApp: true, HostFailure: class extends Error {} }));
vi.mock("./host/platform", async (original) => ({ ...await original<object>(), get isMac() { return desk.isMac; } }));
vi.mock("@tauri-apps/api/window", () => {
  class Pair { constructor(public a: number, public b: number) {} }
  return {
    LogicalSize: class extends Pair { unit = "logical"; }, PhysicalSize: Pair, PhysicalPosition: Pair,
    getCurrentWindow: () => desk.window,
    currentMonitor: async () => (desk.window as Model).monitor,
  };
});

type Pair = { a: number; b: number };
const scale = 2;
const area = { x: 0, y: 60, width: 3000, height: 1900 };

abstract class Model {
  monitor = { scaleFactor: scale, position: { x: 0, y: 0 }, size: { width: area.width, height: 2000 }, workArea: { position: { x: area.x, y: area.y }, size: { width: area.width, height: area.height } } };
  /** What was asked of the window, except for questions. */
  changes: string[] = [];
  least = { width: 820 * scale, height: 520 * scale };
  onTop = false;
  full = false;
  constructor(protected user: Frame, protected zoomed: boolean) {}
  isFullscreen = async () => this.full;
  isAlwaysOnTop = async () => this.onTop;
  setAlwaysOnTop = async (wanted: boolean) => { this.changes.push(`top ${wanted}`); this.onTop = wanted; };
  abstract isMaximized: () => Promise<boolean>;
  abstract now(): Frame;
  abstract drag(to: Frame): void;
  /** What the user gets on leaving "maximized". */
  abstract beneath(): Frame;
  shape(): Shape { return { frame: this.now(), maximized: this.zoomed }; }
}

/** Every change of size, position or minimum size ends "maximized", and goes on from the restored frame. */
class Windows extends Model {
  private border = 16;
  now = () => this.zoomed ? { ...area, x: area.x - 8, y: area.y - 8 } : { ...this.user };
  beneath = () => ({ ...this.user });
  drag = (to: Frame) => { this.zoomed = false; this.user = { ...to }; };
  isMaximized = async () => this.zoomed;
  innerSize = async () => { const { width, height } = this.now(); return { width, height }; };
  outerSize = async () => { const { width, height } = this.now(); return { width: width + this.border, height: height + this.border / 2 }; };
  outerPosition = async () => { const { x, y } = this.now(); return { x, y }; };
  private resize(width: number, height: number) {
    this.zoomed = false;
    this.user = { ...this.user, width: Math.max(width, this.least.width), height: Math.max(height, this.least.height) };
  }
  setSize = async ({ a, b }: Pair) => { this.changes.push("size"); this.resize(a, b); };
  setPosition = async ({ a, b }: Pair) => { this.changes.push("position"); this.zoomed = false; this.user = { ...this.user, x: a, y: b }; };
  setMinSize = async ({ a, b }: Pair) => {
    this.changes.push("least");
    this.least = { width: a * scale, height: b * scale };
    const { width, height } = this.now();
    this.resize(width, height);
  };
  maximize = async () => { this.changes.push("maximize"); this.zoomed = true; };
  unmaximize = async () => { this.changes.push("restore"); this.zoomed = false; };
}

/** "Maximized" is whatever fills the screen. The way there and back takes a while. */
class Mac extends Model {
  private frame = this.zoomed ? { ...area } : { ...this.user };
  now = () => ({ ...this.frame });
  // The system only notes a frame when it replaces it with the one of the screen.
  beneath = () => ({ ...this.fills() ? this.user : this.frame });
  drag = (to: Frame) => { this.frame = { ...to }; };
  override shape() { return { frame: this.now(), maximized: this.fills() }; }
  private fills = () => JSON.stringify(this.frame) === JSON.stringify(area);
  isMaximized = async () => this.fills();
  innerSize = async () => { const { width, height } = this.frame; return { width, height }; };
  outerSize = this.innerSize;
  outerPosition = async () => { const { x, y } = this.frame; return { x, y }; };
  setSize = async ({ a, b }: Pair) => { this.changes.push("size"); this.frame = { ...this.frame, width: a, height: b }; };
  setPosition = async ({ a, b }: Pair) => { this.changes.push("position"); this.frame = { ...this.frame, x: a, y: b }; };
  setMinSize = async ({ a, b }: Pair) => {
    this.changes.push("least");
    this.least = { width: a * scale, height: b * scale };
    this.frame = { ...this.frame, width: Math.max(this.frame.width, a * scale), height: Math.max(this.frame.height, b * scale) };
  };
  private glide(to: Frame) {
    const from = this.frame;
    for (let step = 1; step <= 5; step++) setTimeout(() => {
      const part = (a: number, b: number) => Math.round(a + (b - a) * step / 5);
      this.frame = { x: part(from.x, to.x), y: part(from.y, to.y), width: part(from.width, to.width), height: part(from.height, to.height) };
    }, step * 30);
  }
  maximize = async () => { this.changes.push("maximize"); if (!this.fills()) { this.user = { ...this.frame }; this.glide(area); } };
  unmaximize = async () => { this.changes.push("restore"); if (this.fills()) this.glide(this.user); };
}

const mine = { x: 210, y: 180, width: 2400, height: 1500 };
let companion: typeof import("./companion");
let state: typeof import("./state");

/** A window on one of the systems, as its user left it. */
function open(system: "Windows" | "macOS", maximized: boolean, frame: Frame = mine): Model {
  desk.isMac = system === "macOS";
  const model = desk.isMac ? new Mac({ ...frame }, maximized) : new Windows({ ...frame }, maximized);
  desk.window = model;
  return model;
}
const go = async (mode: Parameters<typeof companion.layout>[0]) => expect(await companion.layout(mode)).toBe(true);

beforeEach(async () => {
  vi.resetModules();
  companion = await import("./companion");
  state = await import("./state");
});

describe.each(["Windows", "macOS"] as const)("the companion on %s", (system) => {
  describe.each([["maximized", true], ["an ordinary size", false]] as const)("in a window that is %s", (_, maximized) => {
    it("leaves the window alone between the editor, the terminal and a desktop app", async () => {
      const w = open(system, maximized);
      const before = w.shape();
      for (const mode of ["terminal", "normal", "terminal", "normal", "local", "wide", "local", "wide", "normal"] as const) {
        await go(mode);
        expect([mode, w.shape()]).toEqual([mode, before]);
      }
      expect(w.changes).toEqual([]);
    });

    it("returns from the column to exactly the same window, and back to the same column", async () => {
      const w = open(system, maximized);
      const before = w.shape();
      await go("side");
      expect(w.shape().maximized).toBe(false);
      expect(w.now()).toMatchObject({ y: area.y, width: 640 });
      expect(w.onTop).toBe(true);
      const own = { x: 1900, y: 300, width: 800, height: 1200 };
      w.drag(own);
      for (let i = 0; i < 3; i++) {
        await go("wide");
        expect(w.shape()).toEqual(before);
        expect(w.onTop).toBe(false);
        expect(w.least).toEqual({ width: 1640, height: 1040 });
        await go("side");
        expect(w.shape()).toEqual({ frame: own, maximized: false });
      }
      await go("normal");
      expect(w.shape()).toEqual(before);
      expect(w.beneath()).toEqual(mine);
    });

    it("keeps what the user did to the window while files were open", async () => {
      const w = open(system, maximized);
      await go("side");
      await go("wide");
      const own = { x: 40, y: 100, width: 1900, height: 1300 };
      w.drag(own);
      await go("side");
      await go("wide");
      expect(w.shape()).toEqual({ frame: own, maximized: false });
      await go("normal");
      expect(w.shape()).toEqual({ frame: own, maximized: false });
    });
  });

  it("does not take a maximized column for the place of the column", async () => {
    const w = open(system, false);
    await go("side");
    const column = w.now();
    await (w as unknown as { maximize(): Promise<void> }).maximize();
    await new Promise((next) => setTimeout(next, 200));
    await go("wide");
    expect(w.shape()).toEqual({ frame: mine, maximized: false });
    await go("side");
    expect(w.now()).toEqual(column);
  });

  it("puts the window back if it cannot become a column", async () => {
    const w = open(system, true);
    const before = w.shape();
    const setMinSize = (w as unknown as Windows).setMinSize;
    let failures = 1;
    (w as unknown as Windows).setMinSize = async (size) => { if (failures-- > 0) throw new Error("no"); return setMinSize(size); };
    expect(await companion.layout("side")).toBe(false);
    expect(companion.useCompanion.getState()).toMatchObject({ mode: "normal", busy: false });
    expect(w.shape()).toEqual(before);
    expect(state.get().toasts).toHaveLength(1);
  });

  it("changes nothing in system full screen or on a screen that is too small", async () => {
    const w = open(system, false);
    await go("wide");
    w.full = true;
    expect(await companion.layout("side")).toBe(false);
    expect(companion.useCompanion.getState().mode).toBe("wide");
    // The terminal has no use for another window.
    await go("terminal");
    w.full = false;
    w.monitor.workArea.size = { width: 1600, height: 1000 };
    expect(await companion.layout("side")).toBe(false);
    expect(w.changes).toEqual([]);
    expect(state.get().toasts).toHaveLength(2);
  });
});

describe("a window that is too small for ChatGPT on macOS", () => {
  const little = { x: 1200, y: 400, width: 1700, height: 1060 };
  it("grows once, and is small again afterwards", async () => {
    const w = open("macOS", false, little);
    await go("local");
    const grown = w.now();
    expect(grown).toEqual({ x: 908, y: 400, width: 2092, height: 1104 });
    for (const mode of ["wide", "local", "wide"] as const) {
      await go(mode);
      expect(w.now()).toEqual(grown);
    }
    await go("normal");
    expect(w.now()).toEqual(little);
  });
  it("stays as the user made it in the meantime", async () => {
    const w = open("macOS", false, little);
    await go("local");
    const own = { x: 100, y: 100, width: 2500, height: 1400 };
    w.drag(own);
    await go("wide");
    await go("normal");
    expect(w.now()).toEqual(own);
  });
  it("lets go of the companion in system full screen", async () => {
    const w = open("macOS", false, little);
    await go("local");
    await go("wide");
    w.full = true;
    w.changes = [];
    await go("normal");
    expect(w.changes).toEqual([]);
    expect(state.get().toasts).toEqual([]);
  });
  it("becomes small again from the column too", async () => {
    const w = open("macOS", false, little);
    await go("local");
    await go("side");
    await go("normal");
    expect(w.now()).toEqual(little);
  });
});
