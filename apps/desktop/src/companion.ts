import { create } from "zustand";
import { inDesktopApp } from "./host/api";
import { t } from "./i18n";
import { report } from "./state";

type Mode = "normal" | "side" | "wide" | "local";
type Frame = { x: number; y: number; width: number; height: number };
type Desktop = {
  frame: Frame;
  scale: number;
  maximized: boolean;
  floating: boolean;
};

export const useCompanion = create<{ mode: Mode; pin: boolean; busy: boolean }>(() => ({
  mode: "normal", pin: true, busy: false,
}));
const update = useCompanion.setState;
const state = useCompanion.getState;
let original: Desktop | undefined;

export function arrange(area: Frame, frame: Frame, scale: number, mode: Mode, previous: Desktop) {
  const work = { ...area, width: area.width - frame.width, height: area.height - frame.height };
  if (mode !== "normal" && (work.width < 820 * scale || work.height < 520 * scale)) return null;
  if (mode === "wide" || mode === "local") return work;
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
  const fill = mode === "wide" || mode === "local";
  if (wide && !fill && (mode !== "normal" || original && !original.maximized)) await w.unmaximize();
  const [at, outer, inner] = await Promise.all([w.outerPosition(), w.outerSize(), w.innerSize()]);
  const border = { x: 0, y: 0, width: outer.width - inner.width, height: outer.height - inner.height };
  original ??= { frame: { x: at.x, y: at.y, width: inner.width, height: inner.height }, scale, maximized: wide, floating: pinned };
  const next = arrange(area, border, scale, mode, original);
  if (!next) throw new Error(t("companion.area"));
  const floating = mode === "side" ? state().pin : mode === "local" ? false : original.floating;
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

/** Resize only this app. An overlapping click can never replace the saved frame. */
export async function layout(mode: Mode) {
  if (state().busy) return false;
  if (state().mode === mode) return true;
  update({ busy: true });
  try {
    await place(mode);
    update({ mode });
    return true;
  } catch (error) {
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
