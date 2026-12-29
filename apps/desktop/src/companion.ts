import { useEffect, useState } from "react";
import type { CompanionProject } from "./bindings/CompanionProject";
import { create } from "zustand";
import { call, HostFailure, inDesktopApp } from "./host/api";
import { isMac } from "./host/platform";
import { t } from "./i18n";
import { ask, get, projectId, report, set, toast, useStore } from "./state";

export type DesktopApp = "ChatGPT" | "DeepSeek Harness" | "custom";
export const windowsDesktop = inDesktopApp && /^Win/i.test(navigator.platform);

export function useCustomApp() {
  const path = useStore(s => s.settings.desktopApp);
  return windowsDesktop && path ? path.split(/[\\/]/).pop()!.replace(/\.exe$/i, "") : null;
}

/** The host owns the native picker. A path never travels from the renderer to a launch RPC. */
export async function chooseDesktop(clear = false): Promise<boolean> {
  const project = projectId();
  if (!windowsDesktop || !project) return false;
  try {
    const desktopApp = await call("activity.chooseDesktop", { project, clear, title: t("local.chooseTitle") });
    if (!desktopApp && !clear) return false;
    set(({ settings }) => ({ settings: { ...settings, desktopApp } }));
    if (clear && useCompanion.getState().app === "custom") update({ app: desktopClients[0]! });
    return projectId() === project;
  } catch {
    toast(t("local.invalid"), true);
    return false;
  }
}

export const desktopClients: DesktopApp[] = !inDesktopApp ? [] : windowsDesktop
  ? ["DeepSeek Harness", "ChatGPT"] : /mac/i.test(navigator.platform) ? ["ChatGPT"] : [];

type Mode = "normal" | "side" | "wide" | "local" | "terminal";
export type Group = { project: number; session: number };
export const compactMode = (mode: Mode) => mode === "side" || mode === "local" || mode === "terminal";

export const useCompanion = create<{ app: DesktopApp; mode: Mode; group?: Group; pin: boolean; busy: boolean }>(() => ({
  app: "ChatGPT", mode: "normal", pin: true, busy: false,
}));
const update = useCompanion.setState;
const state = useCompanion.getState;

type Size = { width: number; height: number };
/** The corner of the frame and the size of what is inside, in physical pixels. */
type Frame = Size & { x: number; y: number };
/** A screen, and the area that the menu bar, the dock or the task bar leave of it. */
type Screen = { bounds: Frame; area: Frame; scale: number };
type Placed = Screen & { frame: Frame };

// One native window has two shapes: the window of the user, and a column beside
// another app. Both stay where the user left them, and only a step from one to
// the other moves anything. The remaining modes lay out the page and nothing
// else: on Windows, even setting the same minimum size again ends "maximized".
/** The window of the user, while it is a column. */
let whole: Placed & { maximized: boolean; floating: boolean } | undefined;
let column: Placed | undefined;
/** A window that was too small for a desktop app, and what it became. */
let small: Placed & { grown: Frame } | undefined;

const smallest = { width: 820, height: 520 };
/** ChatGPT on macOS does not get smaller. See SPSlot in chatgpt/window.m. */
const beside = { width: 1046, height: 552 };

const sameFrame = (a: Frame, b: Frame) => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
const sameScreen = (a: Screen, b: Screen) => a.scale === b.scale && sameFrame(a.bounds, b.bounds);
const between = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));

/** Moved and cut no more than it takes to be inside the area. */
function inside({ area }: Screen, border: Size, frame: Frame): Frame {
  const width = Math.min(frame.width, area.width - border.width);
  const height = Math.min(frame.height, area.height - border.height);
  return { width, height,
    x: between(frame.x, area.x, area.x + area.width - border.width - width),
    y: between(frame.y, area.y, area.y + area.height - border.height - height) };
}

/** Where the window belongs on this screen: on its own exactly where it was, and entirely inside another. */
export function wholeOn(screen: Screen, border: Size, placed: Placed): Frame {
  const { frame } = placed, zoom = screen.scale / placed.scale;
  if (sameScreen(placed, screen) && sameFrame(placed.area, screen.area)) return frame;
  return inside(screen, border, { ...frame, width: Math.round(frame.width * zoom), height: Math.round(frame.height * zoom) });
}

/** The column as the user left it, or along the right edge if it is new to this screen. */
export function columnOn(screen: Screen, border: Size, placed?: Placed): Frame {
  if (placed && sameScreen(placed, screen)) return wholeOn(screen, border, placed);
  const { area, scale } = screen;
  const width = Math.round((placed ? placed.frame.width / placed.scale : 320) * scale);
  return { x: area.x + area.width - border.width - width, y: area.y, width, height: area.height - border.height };
}

/** The same window with enough room for a desktop app, or null if it has that. */
export function besideOn(screen: Screen, border: Size, frame: Frame): Frame | null {
  const width = Math.min(screen.area.width - border.width, Math.round(beside.width * screen.scale));
  const height = Math.min(screen.area.height - border.height, Math.round(beside.height * screen.scale));
  if (frame.width >= width && frame.height >= height) return null;
  return inside(screen, border, { ...frame, width: Math.max(frame.width, width), height: Math.max(frame.height, height) });
}

/** Whether the window has the shape for a mode. If not, says why and has changed nothing. */
async function place(mode: Mode): Promise<boolean> {
  const shape = mode === "side" ? !whole : !!whole;
  const room = mode === "local" && isMac;
  const shrink = mode === "normal" && !!small;
  if (!inDesktopApp || !shape && !room && !shrink) return true;
  const { getCurrentWindow, currentMonitor, LogicalSize, PhysicalPosition, PhysicalSize } = await import("@tauri-apps/api/window");
  const w = getCurrentWindow();
  const [monitor, full] = await Promise.all([currentMonitor(), w.isFullscreen()]);
  const { width, height } = monitor?.workArea.size ?? { width: 0, height: 0 };
  const scale = monitor?.scaleFactor ?? 1;
  const refused = full ? "companion.leaveSpace" : width < smallest.width * scale || height < smallest.height * scale ? "companion.area" : null;
  if (!monitor || refused) {
    // Making the window small again is no reason to stay in the companion.
    if (shrink && !shape) { small = undefined; return true; }
    toast(t(refused ?? "companion.area"), true);
    return false;
  }
  const flat = ({ position: { x, y }, size: { width, height } }: Pick<typeof monitor, "position" | "size">) => ({ x, y, width, height });
  const screen = { bounds: flat(monitor), area: flat(monitor.workArea), scale };

  const measure = async () => {
    const [at, outer, inner] = await Promise.all([w.outerPosition(), w.outerSize(), w.innerSize()]);
    return {
      frame: { x: at.x, y: at.y, width: inner.width, height: inner.height },
      border: { width: outer.width - inner.width, height: outer.height - inner.height },
    };
  };
  const move = async (to: Frame) => {
    await w.setSize(new PhysicalSize(to.width, to.height));
    await w.setPosition(new PhysicalPosition(to.x, to.y));
  };
  // macOS animates it, and a frame from half way would be kept as the one of the user.
  const maximize = async (wanted: boolean) => {
    await (wanted ? w.maximize() : w.unmaximize());
    let before: Frame | undefined;
    for (let i = 0; i < 25; i++) {
      const [{ frame }, maximized] = await Promise.all([measure(), w.isMaximized()]);
      if (maximized === wanted && before && sameFrame(before, frame)) return;
      before = frame;
      await new Promise((next) => setTimeout(next, 40));
    }
  };
  const float = async (wanted: boolean) => { if (await w.isAlwaysOnTop() !== wanted) await w.setAlwaysOnTop(wanted); };

  if (mode === "side") {
    const [maximized, floating] = await Promise.all([w.isMaximized(), w.isAlwaysOnTop()]);
    if (maximized) await maximize(false);
    const { frame, border } = await measure();
    whole = { ...screen, frame, maximized, floating };
    await float(state().pin);
    await w.setMinSize(new LogicalSize(300, 400));
    await move(columnOn(screen, border, column));
    return true;
  }
  if (whole) {
    const { frame, border } = await measure();
    // Somebody may have maximized the column. That is not where it belongs.
    if (!await w.isMaximized()) column = { ...screen, frame };
    await float(whole.floating);
    await move(wholeOn(screen, border, whole));
    // Before the window is maximized: afterwards this would end it on Windows.
    await w.setMinSize(new LogicalSize(smallest.width, smallest.height));
    if (whole.maximized) await maximize(true);
    whole = undefined;
  }
  if (room && !await w.isMaximized()) {
    const { frame, border } = await measure();
    const grown = besideOn(screen, border, frame);
    if (grown) {
      small = { ...screen, frame, grown };
      await move(grown);
    }
  }
  if (mode === "normal" && small) {
    const { frame, border } = await measure();
    if (sameFrame(frame, small.grown)) await move(wholeOn(screen, border, small));
    small = undefined;
  }
  return true;
}

/** Ask before starting a new watch or attaching a native window. An empty
 * selection is current-only; closing the dialog cancels the entire launch. */
export async function chooseProjects(): Promise<string[] | null> {
  const project = get().project;
  if (!inDesktopApp || !project || state().group) return [];
  const others = await call("window.projects", {});
  if (project.id !== projectId() || get().dialog) return null;
  if (!others.length) return [];
  const side = state().mode === "side";
  if (side && !await layout("wide")) return null;
  const choice = await ask<string>(done => ({
    kind: "choice", title: t("companion.mergeTitle", { count: others.length + 1 }),
    text: t("companion.mergeHelp"), details: [project.root, ...others].join("\n"),
    choices: [{ id: "current", label: t("companion.only") }, { id: "all", label: t("companion.merge"), look: "primary" }], done,
  }));
  if (project.id !== projectId()) return null;
  if (!choice && side && !get().dialog) await layout("side");
  return choice === "all" ? others : choice === "current" ? [] : null;
}

export async function connectDesktop(app: DesktopApp, session: number, selection?: string[]) {
  const project = projectId();
  const roots = selection ?? await chooseProjects();
  if (!roots || !project || projectId() !== project || state().busy) return false;
  return layout("local", app, roots.length ? { project, session, roots } : undefined);
}

function reportGroupError(error: unknown) {
  if (error instanceof HostFailure && (error.code === "gone" || error.code === "notFound")) return;
  report(error);
}

async function releaseGroup() {
  const group = state().group;
  if (!group) return;
  update({ group: undefined });
  // Stop and project close already drop the exact same observers on the host.
  await call("companion.join", { ...group, roots: [] }).catch(reportGroupError);
}

/** An overlapping click can never replace the saved frames. */
export async function layout(mode: Mode, app = state().app, merge?: Group & { roots: string[] }) {
  if (state().busy) return false;
  if (state().mode === mode) return true;
  update({ busy: true });
  try {
    if (merge) {
      await call("companion.join", merge);
      update({ group: { project: merge.project, session: merge.session } });
      if (projectId() !== merge.project) { await releaseGroup(); return false; }
    }
    if (!await place(mode)) {
      if (merge) await releaseGroup();
      return false;
    }
    if (mode === "normal" || mode === "terminal") await releaseGroup();
    update({ mode, app });
    return true;
  } catch (error) {
    if (merge || whole) await releaseGroup();
    // Never leave the window half way between its two shapes.
    if (whole) {
      try {
        if (await place("normal")) update({ mode: "normal" });
      } catch (restoreError) {
        report(restoreError);
      }
    }
    report(error);
    return false;
  } finally {
    update({ busy: false });
  }
}

/** A picker is only an overlay. Reveal the workbench once a choice actually
 * needs the editor, never on open, dismissal or a change of picker scope. */
export async function inWorkbench(run: () => unknown) {
  const { mode } = state();
  if (compactMode(mode)) {
    const project = projectId();
    if (!await layout(mode === "terminal" ? "normal" : "wide") || project !== projectId() || get().dialog) return;
  }
  return run();
}

export async function togglePin() {
  if (state().busy || state().mode !== "side") return;
  update({ busy: true });
  const pin = !state().pin;
  try {
    if (inDesktopApp) {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().setAlwaysOnTop(pin);
    }
    update({ pin });
  } catch (error) {
    report(error);
  } finally {
    update({ busy: false });
  }
}

type NamedProject = Pick<CompanionProject, "name" | "root">;

/** Show just enough parent directories to distinguish same-name checkouts. */
export function projectTabName(project: NamedProject, projects: NamedProject[]) {
  const parents = (root: string) => root.split(/[\\/]/).slice(0, -1);
  const others = projects.filter(p => p.name === project.name && p.root !== project.root).map(p => parents(p.root));
  if (!others.length) return project.name;
  const path = parents(project.root);
  for (let n = 1; n <= path.length; n++) {
    const prefix = path.slice(-n).join(" / ");
    if (prefix && others.every(p => p.slice(-n).join(" / ") !== prefix)) return `${prefix} / ${project.name}`;
  }
  return project.root;
}

// Each poll contains the entire membership, but only changed projects include files.
// Never carry data across a project close/reopen, even at the very same path.
export function mergeProjects(previous: CompanionProject[], next: CompanionProject[]) {
  const byId = new Map(previous.map(p => [p.id, p]));
  const merged = next.map(p => {
    const old = byId.get(p.id);
    return p.files === null && old?.revision === p.revision ? old : p;
  });
  return previous.length === merged.length && merged.every((p, i) => p === previous[i]) ? previous : merged;
}

export function useCompanionProjects(group?: Group) {
  const [projects, setProjects] = useState<CompanionProject[]>([]);
  useEffect(() => {
    setProjects([]);
    if (!group) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const session = group;
    let previous: CompanionProject[] = [];
    async function poll() {
      const known = Object.fromEntries(previous.map(p => [p.id, p.revision]));
      try {
        const next = await call("companion.projects", { ...session, known });
        if (!live || state().group !== session) return;
        previous = mergeProjects(previous, next);
        setProjects(previous);
        if (previous.length) timer = setTimeout(poll, 750);
        else update({ group: undefined }); // Last peer closed; allow another merge on the next launch.
      } catch (error) {
        if (live && state().group === session) {
          setProjects([]);
          if (!state().busy) reportGroupError(error);
          void releaseGroup();
        }
      }
    }
    void poll();
    return () => { live = false; clearTimeout(timer); };
  }, [group]);
  return projects;
}
