import { afterEach, beforeEach, expect, test, vi } from "vitest";

const around = vi.hoisted(() => ({ hasFocus: false, tracked: null as { terminal: number; kind: string } | null, attention: vi.fn(async () => {}), ring: vi.fn() }));
vi.mock("../host/api", () => ({ call: vi.fn(), inDesktopApp: false, HostFailure: class extends Error {} }));
vi.mock("../host/platform", () => ({ drawAttention: around.attention }));
vi.mock("../activity", () => ({ useActivity: { getState: () => ({ current: around.tracked }) } }));
vi.mock("../companion", () => ({ compactMode: () => false, useCompanion: { getState: () => ({ mode: "normal" }) } }));
vi.mock("./bell", () => ({ ring: around.ring }));

const FIRST = 7, SECOND = 8;
const agent = () => true;

beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers({ now: new Date(2026, 5, 3, 10) });
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) });
  vi.stubGlobal("document", { hasFocus: () => around.hasFocus });
  Object.assign(around, { hasFocus: false, tracked: null });
  around.attention.mockClear();
  around.ring.mockClear();
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

async function start(waiting = {}) {
  const [module, { get, set }, { useTally }] = [await import("./turns"), await import("../state"), await import("./tally")];
  set(({ settings }) => ({ settings: { ...settings, waiting: { status: true, words: true, bell: false, nudge: false, ...waiting } } }));
  /** Redraws one line, as an agent does while it works. */
  const work = (seconds: number, terminal = FIRST, isPrompting = agent) => {
    for (let drawn = 0; drawn < seconds * 10; drawn++) {
      module.terminalDrew(terminal, isPrompting);
      vi.advanceTimersByTime(100);
    }
  };
  const turns = () => module.useTurns.getState().turns;
  return { ...module, get, set, useTally, work, turns, card: () => module.useTurns.getState().card };
}

test("a turn lasts while the agent works, with what changed meanwhile, and is over once it is quiet", async () => {
  const { work, turns, card, filesMoved, noteSaved, lengthOf, useTally } = await start();
  work(2);
  expect(turns()).toEqual([]);
  work(5);
  expect(turns()).toMatchObject([{ terminal: FIRST, to: null, files: [] }]);
  noteSaved("Mine.java");
  filesMoved(["Mine.java", "Order.java"]);
  filesMoved(["Coupon.java"]);
  filesMoved(["Order.java"]);
  expect(turns()[0]!.files).toEqual(["Coupon.java", "Order.java"]);
  work(14);
  expect(card()).toBeNull();
  vi.advanceTimersByTime(4_500);
  const [turn] = turns();
  expect(turn).toMatchObject({ isNews: true });
  expect(lengthOf(turn!)).toBeCloseTo(21, 0);
  expect(card()).toBe("offered");
  expect(useTally.getState()).toMatchObject({ turns: 1, seconds: 21, files: 2 });
  expect(around.attention).not.toHaveBeenCalled();
  expect(around.ring).not.toHaveBeenCalled();
});

test("an answer that takes a moment is not worth a word", async () => {
  const { work, turns, card, useTally } = await start();
  work(5);
  expect(turns()).toHaveLength(1);
  vi.advanceTimersByTime(5_000);
  expect(turns()).toEqual([]);
  expect(card()).toBeNull();
  expect(useTally.getState().turns).toBe(0);
});

test("a build is not an agent, unless it runs in the terminal of one", async () => {
  const { work, turns } = await start();
  work(12, FIRST, () => false);
  expect(turns()).toEqual([]);
  around.tracked = { terminal: FIRST, kind: "claude" };
  work(12, FIRST, () => false);
  expect(turns()).toHaveLength(1);
});

test("whoever is watching is not told, and the turn is out of sight after a while", async () => {
  const { work, turns, card, set } = await start({ bell: true, nudge: true });
  around.hasFocus = true;
  set({ bottom: "terminal", focused: "terminal", activeTerminal: FIRST });
  work(12);
  vi.advanceTimersByTime(5_000);
  expect(turns()).toMatchObject([{ isNews: false }]);
  expect(card()).toBeNull();
  await vi.advanceTimersByTimeAsync(20_000);
  expect(turns()).toEqual([]);
  expect(around.attention).not.toHaveBeenCalled();
  expect(around.ring).not.toHaveBeenCalled();
});

test("everybody else is called in the ways they have chosen", async () => {
  const { work, turns } = await start({ bell: true, nudge: true });
  work(12);
  await vi.advanceTimersByTimeAsync(5_000);
  expect(turns()).toMatchObject([{ isNews: true }]);
  expect(around.attention).toHaveBeenCalledTimes(1);
  await vi.waitFor(() => expect(around.ring).toHaveBeenCalledTimes(1));
});

test("two agents that have stopped are read one after the other", async () => {
  const { work, turns, card, closeCard, foremost } = await start();
  work(10, FIRST);
  work(10, SECOND);
  vi.advanceTimersByTime(5_000);
  expect(turns().map((turn) => turn.isNews)).toEqual([true, true]);
  expect(foremost(turns())!.terminal).toBe(FIRST);
  closeCard();
  expect(card()).toBe("offered");
  expect(foremost(turns())!.terminal).toBe(SECOND);
  closeCard();
  expect(card()).toBeNull();
  vi.advanceTimersByTime(15_000);
  expect(turns()).toEqual([]);
});

test("a break is not interrupted by the card, which comes right after it", async () => {
  const { work, card, set, offerCard } = await start();
  set({ dialog: { kind: "break" } });
  work(10);
  vi.advanceTimersByTime(5_000);
  expect(card()).toBeNull();
  set({ dialog: null });
  offerCard();
  expect(card()).toBe("offered");
});

test("a program that ends has stopped, and a closed terminal takes its turn along", async () => {
  const { work, turns, terminalGone, resetTurns } = await start();
  work(10, FIRST);
  work(10, SECOND);
  terminalGone(SECOND);
  expect(turns().find((turn) => turn.terminal === SECOND)).toMatchObject({ isNews: true });
  terminalGone(SECOND, true);
  expect(turns().map((turn) => turn.terminal)).toEqual([FIRST]);
  resetTurns();
  expect(turns()).toEqual([]);
  expect(vi.getTimerCount()).toBe(0);
});

test("nothing happens at all once it is switched off", async () => {
  const { work, turns } = await start({ status: false });
  work(12);
  expect(turns()).toEqual([]);
  expect(vi.getTimerCount()).toBe(0);
});
