// What the active file declares. Several parts of the window show it, so it is
// asked for once and kept here. It follows the text with a short delay.

import { useEffect } from "react";
import { create } from "zustand";
import type { OutlineItem } from "./bindings/OutlineItem";
import { activeTab, textOf } from "./editor/documents";
import { isJava } from "./editor/languages";
import { call } from "./host/api";
import { useStore } from "./state";

interface Outline {
  /** The tab it is for. */
  tab: string | null;
  items: OutlineItem[];
  /** The first class in each file that was looked at, by tab. */
  heads: Record<string, OutlineItem>;
}

const nothing: OutlineItem[] = [];
export const useOutlines = create<Outline>()(() => ({ tab: null, items: nothing, heads: {} }));

let asked = 0;

async function refresh(): Promise<void> {
  const question = ++asked;
  const tab = activeTab();
  const text = tab && isJava(tab.path, tab.libraryType) ? textOf(tab.id) : undefined;
  if (!tab || text === undefined) return useOutlines.setState({ tab: tab?.id ?? null, items: nothing });
  // What another file declares is of no use here.
  if (useOutlines.getState().tab !== tab.id) useOutlines.setState({ tab: tab.id, items: nothing });
  const items = await call("java.outline", { text }).catch(() => nothing);
  if (question !== asked) return;
  const [head] = items;
  // Comparisons have a fixed icon. A followed edit can create a new
  // comparison ID on every save, which must never become a permanent key.
  useOutlines.setState((s) => ({ tab: tab.id, items, heads: head && !tab.comparison ? { ...s.heads, [tab.id]: head } : s.heads }));
}

let isFollowing = false;

/** Follows the active file from the first time on that somebody wants to know. */
function follow(): void {
  if (isFollowing) return;
  isFollowing = true;
  void refresh();
  // The syntax is checked after every change, which makes a good signal.
  const signal = (s: ReturnType<typeof useStore.getState>) => (s.active ? s.syntax[s.active] : undefined);
  useStore.subscribe((now, before) => {
    if (now.tabs !== before.tabs && now.tabs.length <= before.tabs.length) {
      const { heads } = useOutlines.getState();
      const open = new Set(now.tabs.map((tab) => tab.id));
      if (Object.keys(heads).some((id) => !open.has(id))) {
        useOutlines.setState({ heads: Object.fromEntries(Object.entries(heads).filter(([id]) => open.has(id))) });
      }
    }
    if (now.active !== before.active || signal(now) !== signal(before)) void refresh();
  });
}

export function useOutline(): OutlineItem[] {
  useEffect(follow, []);
  return useOutlines((s) => s.items);
}

/** The declarations around a line counted from 0, the outermost first. */
export function enclosing(items: readonly OutlineItem[], line: number): OutlineItem[] {
  const found: OutlineItem[] = [];
  for (const item of items) {
    if (item.span.line > line) break;
    if (item.lastLine < line) continue;
    found.length = Math.min(found.length, item.depth);
    found.push(item);
  }
  return found;
}
