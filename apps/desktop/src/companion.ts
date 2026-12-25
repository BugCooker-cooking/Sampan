import { useEffect, useState } from "react";
import type { CompanionProject } from "./bindings/CompanionProject";
import { create } from "zustand";
import { call, HostFailure, inDesktopApp } from "./host/api";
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
const fillsScreen = (mode: Mode) => mode === "wide" || mode === "local" || mode === "terminal";
type Frame = { x: number; y: number; width: number; height: number };
type Desktop = {
  frame: Frame;
  scale: number;
  maximized: boolean;
  floating: boolean;
};

export const useCompanion = create<{ app: DesktopApp; mode: Mode; group?: Group; pin: boolean; busy: boolean }>(() => ({
  app: "ChatGPT", mode: "normal", pin: true, busy: false,
}));
const update = useCompanion.setState;
const state = useCompanion.getState;
let original: Desktop | undefined;

export function arrange(area: Frame, frame: Frame, scale: number, mode: Mode, previous: Desktop) {
  const work = { ...area, width: area.width - frame.width, height: area.height - frame.height };
  if (mode !== "normal" && (work.width < 820 * scale || work.height < 520 * scale)) return null;
  if (fillsScreen(mode)) return work;
  if (mode === "side") {
    const width = Math.round(320 * scale);
    return { ...work, width, x: work.x + work.width - width };
  }
  const width = Math.min(work.width, Math.round(previous.frame.width * scale / previous.scale));
  const height = Math.min(work.height, Math.round(previous.frame.height * scale / previous.scale));
  return { width, height,
    x: Math.min(Math.max(previous.frame.x, work.x), work.x + work.width - width),
    y: Math.min(Math.max(previous.frame.y, work.y), work.y + work.height - height) };
}

async function place(mode: Mode) {
  if (!inDesktopApp) return;
  const { getCurrentWindow, currentMonitor, LogicalSize, PhysicalPosition, PhysicalSize } = await import("@tauri-apps/api/window");
  const w = getCurrentWindow();
  const [monitor, full, wide, pinned] = await Promise.all([
    currentMonitor(), w.isFullscreen(), w.isMaximized(), w.isAlwaysOnTop(),
  ]);
  if (full) throw new Error(t("companion.leaveSpace"));
  if (!monitor) throw new Error(t("companion.area"));
  const scale = monitor.scaleFactor;
  const { position, size } = monitor.workArea;
  const area = { x: position.x, y: position.y, width: size.width, height: size.height };
  // The IDE and the local-app workspace share one frame. Never unzoom
  // and zoom again on each focus handoff.
  const fill = fillsScreen(mode);
  if (wide && !fill && (mode !== "normal" || original && !original.maximized)) await w.unmaximize();
  const [at, outer, inner] = await Promise.all([w.outerPosition(), w.outerSize(), w.innerSize()]);
  const border = { x: 0, y: 0, width: outer.width - inner.width, height: outer.height - inner.height };
  original ??= { frame: { x: at.x, y: at.y, width: inner.width, height: inner.height }, scale, maximized: wide, floating: pinned };
  const next = arrange(area, border, scale, mode, original);
  if (!next) throw new Error(t("companion.area"));
  const floating = mode === "side" ? state().pin : mode === "local" || mode === "terminal" ? false : original.floating;
  if (pinned !== floating) await w.setAlwaysOnTop(floating);
  if (mode === "side") await w.setMinSize(new LogicalSize(300, 400));
  if (!(wide && fill)) {
    if (inner.width !== next.width || inner.height !== next.height)
      await w.setSize(new PhysicalSize(next.width, next.height));
    if (at.x !== next.x || at.y !== next.y || inner.height !== next.height)
      await w.setPosition(new PhysicalPosition(next.x, next.y));
  }
  if (mode !== "side") await w.setMinSize(new LogicalSize(820, 520));
  if (mode === "normal") {
    if (original.maximized && !wide) await w.maximize();
    original = undefined;
  }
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

/** Resize only this app. An overlapping click can never replace the saved frame. */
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
    await place(mode);
    if (mode === "normal" || mode === "terminal") await releaseGroup();
    update({ mode, app });
    return true;
  } catch (error) {
    if (merge || original) await releaseGroup();
    if (original) {
      try {
        await place("normal");
        update({ mode: "normal" });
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
