// What the agents are doing: one turn for every terminal in which an agent is
// at work. Once it is over, the user hears about it unless they are watching.

import { useSyncExternalStore } from "react";
import { create } from "zustand";
import { useActivity } from "../activity";
import { compactMode, useCompanion } from "../companion";
import { drawAttention } from "../host/platform";
import { get, report, useStore } from "../state";
import { Pulse, type Stretch } from "./pulse";
import { afterTurn, useTally, writeTally } from "./tally";
import { lineAt, read } from "./words";

export interface Turn {
  terminal: number;
  from: number;
  /** Since when the agent is quiet. It is at work until then. */
  to: number | null;
  /** What changed on the disk meanwhile, the latest last. It may have been somebody else. */
  files: string[];
  /** The user was somewhere else when it stopped, and has not looked yet. */
  isNews: boolean;
}

export const useTurns = create<{
  /** Under way, or over since a short while. At most one for each terminal, the latest last. */
  turns: Turn[];
  /** The card is open because somebody asked for it, or because an agent has stopped. */
  card: "asked" | "offered" | null;
}>()(() => ({ turns: [], card: null }));

/** An answer that only takes a moment is not worth a word. */
const SHORTEST = 8;
/** So long one can still see that an agent has stopped. */
const LINGER = 12_000;
const TICK = 500;
const MOST_FILES = 999;

const pulses = new Map<number, Pulse>();
const savedHere = new Map<string, number>();
let clock: ReturnType<typeof setInterval> | undefined;

const change = (edit: (turns: Turn[]) => Turn[]) => useTurns.setState(({ turns }) => ({ turns: edit(turns) }));
export const underWay = (turns: Turn[]) => turns.filter((turn) => turn.to === null);
export const lengthOf = (turn: Turn, now = Date.now()) => Math.max(0, (turn.to ?? now) - turn.from) / 1000;
/** The one to show where there is only room for one: it has news, or it is under way, or it was the last one. */
export const foremost = (turns: Turn[]): Turn | undefined =>
  turns.find((turn) => turn.isNews) ?? turns.findLast((turn) => turn.to === null) ?? turns.at(-1);

/** `3:07`, or `1:02:45` for very long ones. */
export function clockText(seconds: number): string {
  const whole = Math.floor(seconds), hours = Math.floor(whole / 3600);
  const two = (n: number) => String(n).padStart(2, "0");
  const minutes = Math.floor(whole / 60) % 60;
  return hours ? `${hours}:${two(minutes)}:${two(whole % 60)}` : `${minutes}:${two(whole % 60)}`;
}

let second = 0;
let seconds: ReturnType<typeof setInterval> | undefined;
const watchers = new Set<() => void>();
const stopped = () => () => {};
function watchClock(watcher: () => void): () => void {
  watchers.add(watcher);
  if (watchers.size === 1) {
    second = Date.now();
    seconds = setInterval(() => {
      second = Date.now();
      for (const each of watchers) each();
    }, 1000);
  }
  return () => {
    watchers.delete(watcher);
    if (!watchers.size) clearInterval(seconds);
  };
}

/** The time. It moves on once a second while `isRunning`, for everything on the screen at once. */
export function useClock(isRunning: boolean): number {
  const time = useSyncExternalStore(isRunning ? watchClock : stopped, () => second);
  return watchers.size ? time : Date.now();
}

/** Its changes are recorded, so they can be reviewed one by one. */
export const isTracked = (terminal: number) => useActivity.getState().current?.terminal === terminal;

/** A line for the time in between. Nothing, if the user does not want any. */
export function useWords(turn: Turn | undefined): string {
  return useStore((s) => s.settings.waiting.words) ? wordsOf(turn) : "";
}

function wordsOf(turn: Turn | undefined): string {
  const now = new Date();
  if (!turn) return read({ key: "waiting.words.idle", index: now.getDate() + now.getHours() });
  if (turn.to !== null) return read({ key: "waiting.words.done", index: Math.floor(turn.to / 1000) });
  const files = turn.files.length, { turns } = useTally.getState();
  return read(lineAt(turn.from, { now, seconds: lengthOf(turn), files, turns, isTracked: isTracked(turn.terminal) }), { count: files, turns: turns + 1 });
}

/** The user has this terminal in front of them, and works in it. */
function isWatched(terminal: number): boolean {
  const { activeTerminal, bottom, focused, dialog } = get();
  const { mode } = useCompanion.getState();
  const isShown = mode === "normal" || mode === "wide" ? bottom === "terminal" && focused === "terminal" : compactMode(mode);
  return document.hasFocus() && activeTerminal === terminal && isShown && !dialog;
}

const isAgent = (terminal: number) => {
  const { current } = useActivity.getState();
  return current?.terminal === terminal && (current.kind === "claude" || current.kind === "codex");
};

function tick(now = Date.now()): void {
  for (const [terminal, pulse] of pulses) {
    const stretch = pulse.rest(now);
    if (stretch) stop(terminal, stretch);
  }
  if ([...pulses.values()].every((pulse) => pulse.isIdle)) {
    clearInterval(clock);
    clock = undefined;
  }
}

/**
 * Something was drawn in a terminal. `isPrompting`: a program in it handles
 * pasted text by itself, as agents and shells do. A build does not.
 */
export function terminalDrew(terminal: number, isPrompting: () => boolean): void {
  if (!get().settings.waiting.status || (!isAgent(terminal) && !isPrompting())) return;
  let pulse = pulses.get(terminal);
  if (!pulse) pulses.set(terminal, (pulse = new Pulse()));
  const starts = pulse.drew(Date.now());
  clock ??= setInterval(tick, TICK);
  if (!starts) return;
  const turn: Turn = { terminal, from: pulse.since!, to: null, files: [], isNews: false };
  change((turns) => [...turns.filter((other) => other.terminal !== terminal), turn]);
}

export function terminalTyped(terminal: number, text: string): void {
  let pulse = pulses.get(terminal);
  if (!pulse) pulses.set(terminal, (pulse = new Pulse()));
  pulse.typed(Date.now(), text);
}

/** The program in a terminal has ended, or the terminal was closed. */
export function terminalGone(terminal: number, isClosed = false): void {
  const stretch = pulses.get(terminal)?.end();
  pulses.delete(terminal);
  if (isClosed) forget(terminal);
  else if (stretch) stop(terminal, stretch);
}

export function filesMoved(paths: string[]): void {
  if (!underWay(useTurns.getState().turns).length) return;
  const now = Date.now();
  // What the user saves in the editor does not come from the agent.
  const others = paths.filter((path) => now - (savedHere.get(path) ?? 0) > 3000);
  if (!others.length) return;
  change((turns) => turns.map((turn) => (turn.to !== null ? turn
    : { ...turn, files: [...turn.files.filter((path) => !others.includes(path)), ...others].slice(-MOST_FILES) })));
}

export function noteSaved(path: string): void {
  if (savedHere.size > 200) savedHere.clear();
  savedHere.set(path, Date.now());
}

function stop(terminal: number, { from, to }: Stretch): void {
  const turn = useTurns.getState().turns.find((other) => other.terminal === terminal && other.to === null);
  if (!turn) return;
  const seconds = (to - from) / 1000;
  if (seconds < SHORTEST) return forget(terminal);
  writeTally((tally) => afterTurn(tally, seconds, turn.files.length));
  const isNews = !isWatched(terminal);
  change((turns) => turns.map((other) => (other === turn ? { ...turn, to, isNews } : other)));
  if (!isNews) return fade(terminal, to);
  offerCard();
  const { bell, nudge } = get().settings.waiting;
  if (bell) void import("./bell").then(({ ring }) => ring()).catch(report);
  if (nudge) void drawAttention().catch(report);
}

/** Takes a turn that is over out of sight after a while, unless the next one has begun. */
function fade(terminal: number, to: number): void {
  setTimeout(() => change((turns) => turns.filter((turn) => turn.terminal !== terminal || turn.to !== to)), LINGER);
}

function forget(terminal: number): void {
  change((turns) => turns.filter((turn) => turn.terminal !== terminal));
}

/** The user knows that this one is over. */
export function markRead({ terminal, to, isNews }: Turn): void {
  if (to === null || !isNews) return;
  change((turns) => turns.map((turn) => (turn.terminal === terminal ? { ...turn, isNews: false } : turn)));
  if (!useTurns.getState().turns.some((turn) => turn.isNews)) useTurns.setState(({ card }) => ({ card: card === "offered" ? null : card }));
  fade(terminal, to);
}

/** Shows the card if there is news that nothing else shows, such as the panel of the agent. */
export function offerCard(): void {
  const { turns, card } = useTurns.getState();
  const { right, dialog } = get();
  const isNews = turns.some((turn) => turn.isNews && !(right === "activity" && isTracked(turn.terminal)));
  if (isNews && !card && dialog?.kind !== "break") useTurns.setState({ card: "offered" });
}

export function toggleCard(): void {
  if (useTurns.getState().card) closeCard();
  else useTurns.setState({ card: "asked" });
}

/** Closing it means that one has read it. If there is more news, that is next. */
export function closeCard(): void {
  const shown = foremost(useTurns.getState().turns);
  if (shown) markRead(shown);
  const isMore = useTurns.getState().turns.some((turn) => turn.isNews);
  useTurns.setState({ card: isMore ? "offered" : null });
}

/** Out of the way. The status bar goes on saying it. */
export const foldCard = () => useTurns.setState({ card: null });

/** Notices when the user looks at a terminal in which an agent has stopped. */
export function watchForReader(): void {
  const look = () => {
    for (const turn of useTurns.getState().turns) if (turn.isNews && isWatched(turn.terminal)) markRead(turn);
  };
  addEventListener("focusin", look);
  addEventListener("focus", look);
}

/** Another project has its own terminals. */
export function resetTurns(): void {
  pulses.clear();
  savedHere.clear();
  clearInterval(clock);
  clock = undefined;
  useTurns.setState({ turns: [], card: null });
}
