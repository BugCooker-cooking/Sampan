// Bars next to the line numbers where a file differs from the last commit. A
// click shows what was there before.

import { Chunk, getChunks, goToNextChunk, goToPreviousChunk } from "@codemirror/merge";
import { type Extension, RangeSet, StateEffect, StateField, Text } from "@codemirror/state";
import { EditorView, gutter, GutterMarker, keymap, showTooltip, type Tooltip, ViewPlugin } from "@codemirror/view";
import { markOf, repositoryOf, showChange, useGit } from "../git";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { t } from "../i18n";
import { projectId, type Tab } from "../state";
import { hasConflicts, nextConflict } from "./conflicts";
import { editor } from "./documents";

const diffConfig = { scanLimit: 500, timeout: 200 };

type Kind = "added" | "modified" | "deleted";

interface Changes {
  /** Which version of which file it is compared with. */
  key: string;
  base: Text | null;
  chunks: readonly Chunk[];
  marks: RangeSet<GutterMarker>;
}

class Bar extends GutterMarker {
  constructor(private readonly kind: Kind) {
    super();
  }

  override toDOM(): Node {
    const bar = document.createElement("span");
    bar.className = `change-bar ${this.kind}`;
    return bar;
  }
}

const bars: Record<Kind, Bar> = { added: new Bar("added"), modified: new Bar("modified"), deleted: new Bar("deleted") };

const kindOf = (chunk: Chunk): Kind => (chunk.fromA === chunk.toA ? "added" : chunk.fromB === chunk.toB ? "deleted" : "modified");

function marksOf(doc: Text, chunks: readonly Chunk[]): RangeSet<GutterMarker> {
  const out = chunks.flatMap((chunk) => {
    const bar = bars[kindOf(chunk)];
    const first = doc.lineAt(Math.min(chunk.fromB, doc.length)).number;
    const last = chunk.fromB === chunk.toB ? first : doc.lineAt(Math.min(chunk.endB, doc.length)).number;
    return Array.from({ length: last - first + 1 }, (_, i) => bar.range(doc.line(first + i).from));
  });
  return RangeSet.of(out, true);
}

const nothing: Changes = { key: "", base: null, chunks: [], marks: RangeSet.empty };

const setBase = StateEffect.define<{ key: string; text: string | null }>();

const changes = StateField.define<Changes>({
  create: () => nothing,
  update(now, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setBase)) continue;
      const { key, text } = effect.value;
      if (text === null) return { ...nothing, key };
      const base = Text.of(text.split("\n"));
      const chunks = Chunk.build(base, tr.newDoc, diffConfig);
      return { key, base, chunks, marks: marksOf(tr.newDoc, chunks) };
    }
    if (!tr.docChanged || !now.base) return now;
    const chunks = Chunk.updateB(now.chunks, now.base, tr.newDoc, tr.changes, diffConfig);
    return { ...now, chunks, marks: marksOf(tr.newDoc, chunks) };
  },
});

// ---- what was there before ---------------------------------------------------

const showBefore = StateEffect.define<number | null>();

/** The start of the change one looks at. */
const opened = StateField.define<number | null>({
  create: () => null,
  update(now, tr) {
    for (const effect of tr.effects) if (effect.is(showBefore)) return effect.value;
    return tr.docChanged ? null : now;
  },
  provide: (field) =>
    showTooltip.compute([field, changes], (state): Tooltip | null => {
      const at = state.field(field);
      const { chunks, base } = state.field(changes);
      const chunk = chunks.find((c) => c.fromB === at);
      if (!chunk || !base) return null;
      return { pos: Math.min(chunk.fromB, state.doc.length), above: true, arrow: false, create: (view) => ({ dom: popover(view, chunk, base) }) };
    }),
});

const before = (chunk: Chunk, base: Text) => base.sliceString(chunk.fromA, Math.max(chunk.fromA, chunk.toA - 1));

function rollback(view: EditorView, chunk: Chunk): void {
  const { base } = view.state.field(changes);
  if (!base || view.state.readOnly) return;
  const { length } = view.state.doc;
  const end = chunk.fromA !== chunk.toA && chunk.toB <= length ? "\n" : "";
  view.dispatch({ changes: { from: chunk.fromB, to: Math.min(length, chunk.toB), insert: before(chunk, base) + end }, userEvent: "revert" });
  view.focus();
}

function popover(view: EditorView, chunk: Chunk, base: Text): HTMLElement {
  const box = document.createElement("div");
  box.className = "change-popover";
  const bar = box.appendChild(document.createElement("div"));
  bar.className = "change-tools";
  const button = (label: string, title: string, run: () => void) => {
    const b = bar.appendChild(document.createElement("button"));
    b.type = "button";
    b.textContent = label;
    b.title = title;
    b.setAttribute("aria-label", title);
    b.addEventListener("mousedown", (e) => {
      e.preventDefault();
      run();
    });
  };
  button("↑", t("diff.previous"), () => step(view, -1, true));
  button("↓", t("diff.next"), () => step(view, 1, true));
  button(t("git.rollback"), t("git.rollback"), () => rollback(view, chunk));
  const text = before(chunk, base);
  if (text) button(t("text.copy"), t("text.copy"), () => void navigator.clipboard.writeText(text));
  if (text) {
    const old = box.appendChild(document.createElement("pre"));
    old.textContent = text;
  }
  return box;
}

/** Goes to the next change of the file, or the one before. */
function step(view: EditorView, direction: 1 | -1, open: boolean): boolean {
  const { chunks } = view.state.field(changes, false) ?? nothing;
  if (chunks.length === 0) return false;
  const { head } = view.state.selection.main;
  const ahead = direction === 1 ? chunks.find((c) => c.fromB > head) : chunks.filter((c) => c.endB < head || (c.fromB === c.toB && c.fromB < head)).at(-1);
  const next = ahead ?? (direction === 1 ? chunks[0] : chunks.at(-1));
  if (!next) return false;
  const at = Math.min(next.fromB, view.state.doc.length);
  view.dispatch({ selection: { anchor: at }, effects: [EditorView.scrollIntoView(at, { y: "center" }), showBefore.of(open ? next.fromB : null)] });
  return true;
}

/** Goes to the next difference, in a comparison or in the file itself. */
export function nextDifference(direction: 1 | -1): void {
  const view = editor();
  if (!view) return;
  if (getChunks(view.state)) (direction === 1 ? goToNextChunk : goToPreviousChunk)(view);
  else if (hasConflicts(view.state)) nextConflict(view, direction);
  else step(view, direction, true);
}

/** Takes back the change at the cursor. Returns whether there was one. */
export function rollbackHere(): boolean {
  const view = editor();
  const { head } = view?.state.selection.main ?? { head: 0 };
  const chunk = view?.state.field(changes, false)?.chunks.find((c) => c.fromB <= head && head <= Math.max(c.fromB, c.endB));
  if (!view || !chunk) return false;
  rollback(view, chunk);
  return true;
}

const barGutter = gutter({
  class: "cm-change-gutter",
  markers: (view) => view.state.field(changes).marks,
  domEventHandlers: {
    mousedown(view, line) {
      const { chunks } = view.state.field(changes);
      const chunk = chunks.find((c) => c.fromB <= line.to && line.from <= Math.max(c.fromB, c.endB));
      if (!chunk) return false;
      const isOpen = view.state.field(opened) === chunk.fromB;
      view.dispatch({ effects: showBefore.of(isOpen ? null : chunk.fromB) });
      return true;
    },
  },
});

const closeBefore = (view: EditorView) => {
  if (view.state.field(opened) === null) return false;
  view.dispatch({ effects: showBefore.of(null) });
  return true;
};

/** Reads the file as it was committed last, whenever that can have changed. */
const inStep = (tab: Tab) =>
  ViewPlugin.define((view) => {
    let alive = true;
    const look = () => {
      const { state } = useGit.getState();
      const repo = repositoryOf(tab.path, state);
      const change = repo?.status.changes.find((c) => c.path === relativePath(repo.root, tab.path));
      const mark = markOf(state, tab.path);
      const isKnown = repo?.status.commit && mark !== "untracked" && mark !== "ignored" && mark !== "added" && mark !== "conflict";
      const path = repo ? (change?.from ?? relativePath(repo.root, tab.path)) : "";
      const key = isKnown ? `${repo.root}\n${repo.status.commit}\n${path}` : "";
      if (!alive || key === view.state.field(changes).key) return;
      if (!isKnown) return view.dispatch({ effects: setBase.of({ key, text: null }) });
      call("git.text", { project: projectId(), repo: repo.root, at: "HEAD", path }).then(({ text }) => {
        if (alive) view.dispatch({ effects: setBase.of({ key, text }) });
      }, () => {});
    };
    // The view is still being put together here.
    queueMicrotask(look);
    const unsubscribe = useGit.subscribe((now, then) => {
      if (now.state !== then.state) look();
    });
    return {
      destroy() {
        alive = false;
        unsubscribe();
      },
    };
  });

export const changeBars = (tab: Tab): Extension => [
  changes,
  opened,
  barGutter,
  inStep(tab),
  keymap.of([{ key: "Escape", run: closeBefore }]),
  EditorView.domEventHandlers({ mousedown: (_, view) => void closeBefore(view) }),
];

/** Compares the active file with the last commit. */
export async function compareActive(path: string): Promise<void> {
  const repo = repositoryOf(path);
  const change = repo?.status.changes.find((c) => c.path === relativePath(repo.root, path));
  if (repo && change) await showChange(repo.root, change, { now: true }, [change], { calm: false, keep: true });
}
