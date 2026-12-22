// The debugger as it is shown: where programs have stopped, what there is to
// see, and the breakpoints. The host does the work.

import { create } from "zustand";
import type { Breakpoint } from "./bindings/Breakpoint";
import type { Children } from "./bindings/Children";
import type { DebugSettings } from "./bindings/DebugSettings";
import type { DebugState } from "./bindings/DebugState";
import type { ExceptionRule } from "./bindings/ExceptionRule";
import type { Frame } from "./bindings/Frame";
import type { FrameAt } from "./bindings/FrameAt";
import type { InlineValue } from "./bindings/InlineValue";
import type { Location } from "./bindings/Location";
import type { Step } from "./bindings/Step";
import type { Stopped } from "./bindings/Stopped";
import type { SwapRefusal } from "./bindings/SwapRefusal";
import type { Trouble } from "./bindings/Trouble";
import type { Variable } from "./bindings/Variable";
import { activeTab, editor, open, save, saveAll } from "./editor/documents";
import { isJava } from "./editor/languages";
import { call, HostFailure } from "./host/api";
import { drawAttention } from "./host/platform";
import { type Key, t } from "./i18n";
import { get, projectId, report, set, toast } from "./state";

/** Most stacks fit in. The rest is read when someone looks for it. */
const FRAMES = 100;
/** A step is over sooner, and what is shown does not flicker. */
const GOING = 220;

/** A frame of a program at a certain stop. All questions are about one. */
export type At = { run: number } & FrameAt;

/** A value next to the code. */
export type Shown = InlineValue & { changed: boolean };

export interface Session {
  state: DebugState;
  /** The thread and the frame one looks at. */
  thread: number | null;
  threadName: string;
  frame: number;
  frames: Frame[];
  total: number;
  /** Where the code of that frame is. */
  place: Location | null;
  /** The values in that frame, and which frame they are from. */
  seen: { at: At; variables: Variable[] } | null;
  watches: Record<string, Variable>;
  /** What was asked last, and the answer once it is there. */
  answer: { text: string; value: Variable | null } | null;
  inline: Shown[];
}

export interface DebugStore {
  settings: DebugSettings;
  sessions: Record<number, Session>;
  /** The run that is shown. */
  active: number | null;
}

const noSettings: DebugSettings = { breakpoints: [], exceptions: [], muted: false, watches: [], remote: "" };
const nothing = { thread: null, threadName: "", frame: 0, frames: [], total: 0, place: null, seen: null, watches: {}, answer: null, inline: [] };

export const useDebug = create<DebugStore>()(() => ({ settings: noSettings, sessions: {}, active: null }));
export const debug = useDebug.getState;
const change = useDebug.setState;

export const resetDebug = () => change({ settings: noSettings, sessions: {}, active: null });
export const showRun = (run: number | null) => change({ active: run });

const update = (run: number, part: Partial<Session>) =>
  change((s) => {
    const session = s.sessions[run];
    return session ? { sessions: { ...s.sessions, [run]: { ...session, ...part } } } : s;
  });

export const activeSession = (s: DebugStore = debug()): Session | undefined => (s.active === null ? undefined : s.sessions[s.active]);

/** The frame that is shown, if the program has stopped. */
export function position(session = activeSession()): At | null {
  const stop = session?.state.status.stop;
  if (!session || !stop || session.thread === null) return null;
  return { run: session.state.run, stop: stop.id, thread: session.thread, frame: session.frame };
}

/** Tells calls of methods apart. Their variables have nothing in common. */
export function whereabouts({ frames, frame, total }: Session): string {
  const call = frames[frame];
  return call ? `${call.package}.${call.className}.${call.method} ${total - frame}` : "";
}

/** Knows what was shown at the stop before, to tell what is different now. */
export class Memory {
  private before: { stop: number; where: string; texts: Map<string, string> } | null = null;
  private now: typeof this.before = null;

  /** Takes note of what is shown at a stop, and returns the keys of what has changed. */
  changes(stop: number, where: string, texts: Map<string, string>): Set<string> {
    if (this.now?.stop !== stop || this.now.where !== where) {
      if (this.now?.stop !== stop) this.before = this.now;
      this.now = { stop, where, texts };
    } else this.now.texts = new Map([...this.now.texts, ...texts]);
    const before = this.before?.where === where ? this.before.texts : new Map<string, string>();
    return new Set([...texts].filter(([key, text]) => before.has(key) && before.get(key) !== text).map(([key]) => key));
  }
}

const memories = new Map<number, Memory>();

const samePosition = (a: At | null, b: At | null) =>
  a?.run === b?.run && a?.stop === b?.stop && a?.thread === b?.thread && a?.frame === b?.frame;
/** Whether a program is still where it was, and one still looks at the same frame. */
export const isStill = (at: At) => samePosition(position(debug().sessions[at.run]), at);

/** The program may run on at any time. What was asked does not matter then. */
const isGone = (e: unknown) => e instanceof HostFailure && e.code === "gone";
export const reportUnlessGone = (e: unknown) => {
  if (!isGone(e)) report(e);
};

// ---- what the host tells ---------------------------------------------------------

export function settingsChanged(settings: DebugSettings): void {
  const { watches } = debug().settings;
  change({ settings });
  if (JSON.stringify(watches) === JSON.stringify(settings.watches)) return;
  const at = position();
  if (at) void readWatches(at).catch(reportUnlessGone);
}

export function stateChanged(state: DebugState): void {
  const { run, status, project } = state;
  const before = debug().sessions[run];
  if (project !== projectId() || (before && before.state.status.version > status.version)) return;
  change((s) => ({ sessions: { ...s.sessions, [run]: { ...(before ?? nothing), state } } }));
  if (status.ended) update(run, nothing);
  else if (!status.stop) {
    setTimeout(() => {
      if (!debug().sessions[run]?.state.status.stop) update(run, nothing);
    }, GOING);
  } else if (status.stop.id !== before?.state.status.stop?.id) void arrive(run, status.stop).catch(reportUnlessGone);
}

export function dropSession(run: number): void {
  memories.delete(run);
  change((s) => {
    const { [run]: _, ...sessions } = s.sessions;
    return { sessions, active: s.active === run ? null : s.active };
  });
}

/** Shows where a program has stopped. */
async function arrive(run: number, stop: Stopped): Promise<void> {
  const found = await call("debug.frames", { run, stop: stop.id, thread: stop.thread, from: 0, count: FRAMES });
  const isHere = () => debug().sessions[run]?.state.status.stop?.id === stop.id;
  if (!isHere()) return;
  // What went wrong in a library began in one's own code, most of the time.
  const isDeep = stop.reason.kind === "exception" || stop.reason.kind === "pause";
  const own = isDeep ? found.frames.find((f) => f.own && !f.synthetic) : undefined;
  update(run, { thread: stop.thread, threadName: stop.threadName, frame: own?.index ?? 0, ...found, answer: null });
  const shown = activeSession();
  if (!shown?.state.status.stop || shown.state.run === run) {
    change({ active: run });
    set({ bottom: "debug" });
  }
  void drawAttention();
  await look(run);
}

// ---- looking around ----------------------------------------------------------------

/** Reads everything about the frame that is selected. */
async function look(run: number): Promise<void> {
  const at = position(debug().sessions[run]);
  if (!at) return;
  const place = await call("debug.locate", at);
  if (!isStill(at)) return;
  update(run, { place, inline: [] });
  if (place && debug().active === run) {
    await open({ path: place.path, libraryType: place.libraryType, span: place.span }, { remember: false, calm: true }).catch(report);
  }
  if (isStill(at)) await read(at);
}

async function read(at: At): Promise<void> {
  const variables = await call("debug.variables", at);
  if (!isStill(at)) return;
  update(at.run, { seen: { at, variables } });
  const inline = await call("debug.inline", at);
  const session = debug().sessions[at.run];
  if (!session || !isStill(at)) return;
  const memory = memories.get(at.run) ?? new Memory();
  memories.set(at.run, memory);
  const changes = memory.changes(at.stop, whereabouts(session), new Map(inline.map((v) => [v.name, v.text])));
  update(at.run, { inline: inline.map((v) => ({ ...v, changed: changes.has(v.name) })) });
  await readWatches(at);
}

async function readWatches(at: At): Promise<void> {
  for (const text of debug().settings.watches) {
    const value = await call("debug.evaluate", { ...at, text });
    if (!isStill(at)) return;
    update(at.run, { watches: { ...debug().sessions[at.run]?.watches, [text]: value } });
  }
}

export async function selectFrame(run: number, frame: number): Promise<void> {
  if (debug().sessions[run]?.frame === frame && debug().sessions[run]?.seen) {
    const { place } = debug().sessions[run] ?? {};
    if (place) await open({ path: place.path, libraryType: place.libraryType, span: place.span }, { remember: false, calm: true });
    return;
  }
  update(run, { frame, answer: null });
  await look(run);
}

export async function selectThread(run: number, thread: number, threadName: string): Promise<void> {
  const stop = debug().sessions[run]?.state.status.stop?.id;
  if (stop === undefined) return;
  const found = await call("debug.frames", { run, stop, thread, from: 0, count: FRAMES });
  if (debug().sessions[run]?.state.status.stop?.id !== stop) return;
  const own = found.frames.find((f) => f.own && !f.synthetic);
  update(run, { ...nothing, thread, threadName, frame: own?.index ?? 0, ...found });
  await look(run);
}

export async function moreFrames(run: number): Promise<void> {
  const session = debug().sessions[run];
  if (!session || session.thread === null || !session.state.status.stop) return;
  const stop = session.state.status.stop.id;
  const { frames } = await call("debug.frames", { run, stop, thread: session.thread, from: session.frames.length, count: 4 * FRAMES });
  const current = debug().sessions[run];
  if (current?.state.status.stop?.id !== stop || current.thread !== session.thread || current.frames !== session.frames) return;
  update(run, { frames: [...session.frames, ...frames] });
}

/** Opens the code of the frame again, after one has looked elsewhere. */
export async function showPlace(): Promise<void> {
  const session = activeSession();
  if (session?.place) await selectFrame(session.state.run, session.frame);
}

export const unfold = (at: At, children: Children) => call("debug.children", { ...at, children });

const failed = (name: string, trouble: Trouble): Variable =>
  ({ name, role: "result", kind: "none", typeName: "", text: "", cut: false, children: null, object: 0, trouble });

export async function evaluate(text: string): Promise<void> {
  const at = position();
  if (!at || !text.trim()) return;
  update(at.run, { answer: { text, value: null } });
  const value = await call("debug.evaluate", { ...at, text }).catch((e: unknown) => {
    if (isGone(e)) return null;
    return failed(text, { code: "internal", what: e instanceof Error ? e.message : String(e) });
  });
  if (!value || !isStill(at)) return;
  update(at.run, { answer: { text, value } });
  // It may have changed something.
  if (text.includes("(") || /[^=!<>]=[^=]|\+\+|--/.test(text)) await read(at);
}

/** Returns why it was not possible. */
export async function assign(at: At, inside: Children | null, name: string, text: string): Promise<Trouble | null> {
  const trouble = await call("debug.assign", { ...at, inside, name, text });
  if (!trouble && isStill(at)) void read(at).catch(reportUnlessGone);
  return trouble;
}

// ---- going on --------------------------------------------------------------------------

/** Does something with the program that is shown. */
const withProgram = (act: (run: number, session: Session) => Promise<unknown>) => async () => {
  const session = activeSession();
  if (session && !session.state.status.ended) await act(session.state.run, session).catch(reportUnlessGone);
};

const whenStopped = (act: (run: number, session: Session) => Promise<unknown>) =>
  withProgram(async (run, session) => {
    if (session.state.status.stop) await act(run, session);
  });

export const resume = whenStopped((run) => call("debug.resume", { run }));
export const pause = withProgram(async (run, session) => {
  if (!session.state.status.stop) await call("debug.pause", { run });
});
export const step = (kind: Step) =>
  whenStopped(async (run, { thread }) => {
    if (thread !== null) await call("debug.step", { run, thread, step: kind });
  });

export const runToCursor = whenStopped(async (run) => {
  const [tab, view] = [activeTab(), editor()];
  if (!tab || !view || !isJava(tab.path, tab.libraryType)) return;
  await save(tab.id);
  const line = view.state.doc.lineAt(view.state.selection.main.head).number - 1;
  await call("debug.runTo", { project: projectId(), run, path: tab.path, libraryType: tab.libraryType, line });
});

export const popFrame = whenStopped(async () => {
  const at = position();
  if (at) await call("debug.popFrame", at);
});

const refusals: Record<SwapRefusal, Key> = {
  methods: "debug.swapMethods", fields: "debug.swapFields", hierarchy: "debug.swapHierarchy", modifiers: "debug.swapModifiers", other: "debug.swapOther",
};

/** Gives running programs the code that was compiled since they started. */
export async function swapCode(runs = [debug().active]): Promise<void> {
  for (const run of runs) {
    const session = run === null ? undefined : debug().sessions[run];
    if (run === null || !session || session.state.status.ended) continue;
    const { classes, refusal } = await call("debug.swap", { project: projectId(), run });
    if (refusal) toast(t("debug.swapRefused", { reason: t(refusals[refusal]) }), true);
    else if (classes > 0) toast(t("debug.swapped", { count: classes }));
    const at = position(debug().sessions[run]);
    // The frames may be those of code that is gone.
    if (classes > 0 && at) await selectThread(run, at.thread, session.threadName).catch(reportUnlessGone);
  }
}

/** The build reply can arrive before the event that updates the toolbar.
 * Read the post-build count from the host before deciding which VMs to update. */
export async function swapEverywhere(): Promise<void> {
  const project = projectId();
  for (const { state } of Object.values(debug().sessions)) {
    if (state.project !== project || state.status.ended) continue;
    const current = await call("debug.state", { run: state.run }).catch(reportUnlessGone);
    if (project !== projectId()) return;
    if (current && current.project === project && !current.status.ended && current.outdated > 0) {
      await swapCode([current.run]).catch(reportUnlessGone);
    }
  }
}

// ---- breakpoints -----------------------------------------------------------------------

/** Sets or removes a breakpoint. With a point on the screen, it can ask there. */
export async function toggleBreakpoint(line?: number, at?: { x: number; y: number }): Promise<void> {
  const [tab, view] = [activeTab(), editor()];
  if (!tab || !view || !isJava(tab.path, tab.libraryType)) return;
  const where = line ?? view.state.doc.lineAt(view.state.selection.main.head).number - 1;
  await save(tab.id);
  const added = await call("debug.toggle", { project: projectId(), path: tab.path, libraryType: tab.libraryType, line: where });
  // With lambdas in the line, it is not clear what should stop.
  if (added?.lambdas && at) set({ dialog: { kind: "breakpoint", id: added.id, ...at } });
}

export async function changeBreakpoint(id: number, part: Partial<Breakpoint>): Promise<void> {
  const breakpoint = debug().settings.breakpoints.find((b) => b.id === id);
  if (breakpoint) await call("debug.change", { project: projectId(), breakpoint: { ...breakpoint, ...part } });
}

export const removeBreakpoints = (ids: number[]) => call("debug.remove", { project: projectId(), ids });
let muting: Promise<unknown> = Promise.resolve();

/** Turns all breakpoints off, or on again. The panel shows it at once, so that
 * a second click undoes the first before the host has answered, and the host
 * hears the clicks in their order. */
export async function toggleMute(): Promise<void> {
  const muted = !debug().settings.muted;
  change({ settings: { ...debug().settings, muted } });
  const sent = muting.then(() => call("debug.configure", { project: projectId(), muted }));
  muting = sent.catch(() => {});
  try {
    await sent;
  } catch (e) {
    settingsChanged(await call("debug.settings", { project: projectId() }));
    throw e;
  }
}
export const setExceptions = (exceptions: ExceptionRule[]) => call("debug.configure", { project: projectId(), exceptions });

export async function watch(text: string): Promise<void> {
  const { watches } = debug().settings;
  const wanted = text.trim();
  if (wanted && !watches.includes(wanted)) await setWatches([...watches, wanted]);
}

export const setWatches = (watches: string[]) => call("debug.configure", { project: projectId(), watches });

export async function attach(address: string): Promise<void> {
  await saveAll();
  const run = await call("debug.attach", { project: projectId(), address });
  change({ active: run.id });
  set({ bottom: "debug" });
}

/** After the window was opened again: programs that are still being debugged. */
export async function findSessions(): Promise<void> {
  const project = projectId();
  const settings = await call("debug.settings", { project });
  if (project !== projectId()) return;
  settingsChanged(settings);
  for (const run of get().runs.filter((r) => r.debug && r.state !== "exited")) {
    const state = await call("debug.state", { run: run.id }).catch(() => null);
    if (project !== projectId()) return;
    if (state) stateChanged(state);
  }
}

const troubles: Record<Trouble["code"], Key> = {
  syntax: "trouble.syntax", unknownName: "trouble.unknownName", unknownType: "trouble.unknownType", noField: "trouble.noField",
  noMethod: "trouble.noMethod", null: "trouble.null", thrown: "trouble.thrown", mismatch: "trouble.mismatch",
  divisionByZero: "trouble.divisionByZero", outOfBounds: "trouble.outOfBounds", unsupported: "trouble.unsupported",
  compiler: "trouble.compiler", cannotRun: "trouble.cannotRun", timeout: "trouble.timeout", busy: "trouble.busy",
  gone: "trouble.gone", ended: "trouble.ended", internal: "trouble.internal",
};

/** Why there is no value, in the language of the user. */
export const explainTrouble = ({ code, what }: Trouble) => t(troubles[code], { what }).replace(/[:：]\s*$/, "");
