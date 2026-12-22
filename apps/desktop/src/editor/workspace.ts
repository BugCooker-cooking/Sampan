// Only UI positions belong here. Reopening a workspace never replays commands,
// starts a terminal, reconnects to a database or restores source from the webview.
import { get, projectId, set, type State, useStore } from "../state";
import { rememberTab, resumeTabs, splitTab } from "./documents";

type Session = Pick<State, "left" | "right" | "bottom" | "active" | "recentTabs" | "split"> & {
  tabs: NonNullable<ReturnType<typeof rememberTab>>[];
};
const key = (root: string) => "workspace.v1:" + root;
let resuming = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

export function rememberWorkspace() {
  clearTimeout(timer);
  const { project, tabs, active, recentTabs, left, right, bottom, split } = get();
  if (!project || resuming === project.id) return;
  const recent = recentTabs.slice(0, 32);
  const saved = tabs.filter((tab) => recent.includes(tab.id)).map(rememberTab).filter((tab) => tab !== null);
  const valid = (id: string) => saved.some((tab) => tab.path === id);
  const place: Session = {
    tabs: saved, active: active && valid(active) ? active : recent.find(valid) ?? null,
    recentTabs: recent.filter(valid), left, right, bottom,
    split: split && valid(split.first) && valid(split.second) ? split : null,
  };
  try { localStorage.setItem(key(project.root), JSON.stringify(place)); } catch { /* Storage is optional. */ }
}

export function watchWorkspace() {
  const later = () => {
    if (!projectId()) return;
    clearTimeout(timer);
    timer = setTimeout(rememberWorkspace, 1200);
  };
  useStore.subscribe((now, before) => {
    if (now.project?.id === before.project?.id && (now.tabs !== before.tabs || now.active !== before.active ||
      now.split !== before.split || now.left !== before.left || now.right !== before.right || now.bottom !== before.bottom || now.cursor !== before.cursor)) later();
  });
  window.addEventListener("pagehide", rememberWorkspace);
  document.addEventListener("scroll", (event) => {
    if (event.target instanceof Element && event.target.matches(".editor .cm-scroller")) later();
  }, true);
}

export function restoreWorkspace() {
  const { project, settings } = get();
  if (!project) return;
  let place: Session;
  try {
    const raw = localStorage.getItem(key(project.root));
    if (!raw || raw.length > 512 * 1024) return;
    place = JSON.parse(raw);
    if (!Array.isArray(place.tabs) || !Array.isArray(place.recentTabs)) return;
    if (!place.tabs.every((s) => s && typeof s.path === "string")) return;
  } catch { return; }
  const disabled = settings.disabledPlugins;
  const visible = place.right === "maven" || (place.right === "activity" && !disabled.includes("activity"))
    || (place.right === "database" && !disabled.includes("database"));
  set({
    left: place.left === null || place.left === "commit" || place.left === "structure" ? place.left : "project",
    right: visible ? place.right : null,
    bottom: place.bottom && ["problems", "find", "git", "run", "debug", "services"].includes(place.bottom) ? place.bottom : null,
  });
  if (!place.tabs.length) return;
  resuming = project.id;
  requestAnimationFrame(() => {
    if (project.id !== projectId()) return;
    void resumeTabs(project.id, place.tabs.slice(0, 32), place.active, place.recentTabs.slice(0, 32))
      .then(() => {
        const panes = place.split;
        if (project.id !== projectId() || !panes || get().active !== place.active || get().split) return;
        if (get().tabs.some((t) => t.id === panes.first) && get().tabs.some((t) => t.id === panes.second)) {
          splitTab(panes.second, panes.axis === "down" ? "down" : "right", panes.first, place.active ?? panes.first);
        }
      }).catch(() => {}).finally(() => { if (resuming === project.id) resuming = 0; });
  });
}
