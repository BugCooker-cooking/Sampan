// How often and how long agents were at work today. Kept on this computer
// only, and without a word of what was asked or changed.

import { create } from "zustand";

export interface Tally {
  /** The day that the numbers are about. */
  day: string;
  turns: number;
  seconds: number;
  files: number;
}

const KEY = "agent.today";

export const dayOf = (date: Date) =>
  [date.getFullYear(), date.getMonth() + 1, date.getDate()].map((part) => String(part).padStart(2, "0")).join("-");

const count = (value: unknown): number => (typeof value === "number" && Number.isFinite(value) && value > 0 ? Math.floor(value) : 0);

/** Anything may be in the storage. Keeps what makes sense and starts again where a new day has begun. */
export function readTally(text: string | null, today: string): Tally {
  let raw: Record<string, unknown> = {};
  try {
    const parsed: unknown = JSON.parse(text ?? "{}");
    if (parsed && typeof parsed === "object") raw = parsed as Record<string, unknown>;
  } catch { /* Damaged numbers are not worth a message. */ }
  if (raw.day !== today) raw = {};
  return { day: today, turns: count(raw.turns), seconds: count(raw.seconds), files: count(raw.files) };
}

export const afterTurn = (tally: Tally, seconds: number, files: number): Tally =>
  ({ ...tally, turns: tally.turns + 1, seconds: tally.seconds + Math.max(1, Math.round(seconds)), files: tally.files + files });

const stored = (): string | null => {
  try { return localStorage.getItem(KEY); }
  catch { return null; }
};
const now = () => dayOf(new Date());

export const useTally = create<Tally>()(() => readTally(stored(), now()));

/** Reads it first: another window of the same app may have written to it. */
export function writeTally(change: (tally: Tally) => Tally): void {
  const tally = change(readTally(stored() ?? JSON.stringify(useTally.getState()), now()));
  try { localStorage.setItem(KEY, JSON.stringify(tally)); }
  catch { /* It lasts as long as this window. */ }
  useTally.setState(tally);
}

/** Takes over what another window has written, and a new day. */
export function followTally(): void {
  const refresh = () => useTally.setState(readTally(stored() ?? JSON.stringify(useTally.getState()), now()));
  addEventListener("storage", (e) => { if (e.key === KEY) refresh(); });
  addEventListener("focus", () => { if (useTally.getState().day !== now()) refresh(); });
}
