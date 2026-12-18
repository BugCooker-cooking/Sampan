// Conflicts in a text, with buttons to decide between the two sides.

import { type EditorState, type Extension, RangeSetBuilder, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, type Panel, showPanel, WidgetType } from "@codemirror/view";
import { t } from "../i18n";
import { isFromDisk } from "./documents";

/** Line numbers, counted from 1. */
export interface Conflict {
  start: number;
  /** Where the common version starts, if git was told to add it. */
  base: number | null;
  middle: number;
  end: number;
  ours: string;
  theirs: string;
}

export function conflictsIn(doc: Text): Conflict[] {
  const found: Conflict[] = [];
  let open: { start: number; ours: string; base: number | null; middle: number | null } | null = null;
  let number = 0;
  for (const line of doc.iterLines()) {
    number++;
    if (line.startsWith("<<<<<<< ")) open = { start: number, ours: line.slice(8).trim(), base: null, middle: null };
    else if (!open) continue;
    else if (line.startsWith("||||||| ") || line === "|||||||") open.base ??= number;
    else if (line === "=======") open.middle ??= number;
    else if (line.startsWith(">>>>>>> ") && open.middle !== null) {
      found.push({ start: open.start, base: open.base, middle: open.middle, end: number, ours: open.ours, theirs: line.slice(8).trim() });
      open = null;
    }
  }
  return found;
}

export type Decision = "ours" | "theirs" | "both";

/** The change that puts one side, or both, in the place of a conflict. */
export function decide(doc: Text, { start, base, middle, end }: Conflict, what: Decision): { from: number; to: number; insert: string } {
  const lines = (from: number, to: number) => (from > to ? [] : doc.sliceString(doc.line(from).from, doc.line(to).to).split("\n"));
  const ours = lines(start + 1, (base ?? middle) - 1);
  const theirs = lines(middle + 1, end - 1);
  const chosen = what === "ours" ? ours : what === "theirs" ? theirs : [...ours, ...theirs];
  const [from, last] = [doc.line(start).from, doc.line(end)];
  // Nothing is left of it, not even an empty line.
  if (chosen.length === 0) return { from, to: Math.min(doc.length, last.to + 1), insert: "" };
  return { from, to: last.to, insert: chosen.join("\n") };
}

class Buttons extends WidgetType {
  constructor(private readonly conflict: Conflict) {
    super();
  }

  override eq(other: Buttons): boolean {
    return JSON.stringify(other.conflict) === JSON.stringify(this.conflict);
  }

  override toDOM(view: EditorView): HTMLElement {
    const box = document.createElement("div");
    box.className = "cm-conflict-buttons";
    const { ours, theirs } = this.conflict;
    const choices: [Decision, string][] = [["ours", t("conflict.upper", { name: ours })], ["theirs", t("conflict.lower", { name: theirs })], ["both", t("conflict.both")]];
    for (const [what, label] of choices) {
      const button = box.appendChild(document.createElement("button"));
      button.type = "button";
      button.textContent = label;
      button.addEventListener("mousedown", (e) => {
        e.preventDefault();
        // The lines may have moved since the button was drawn.
        const now = view.state.field(conflicts).list.find((c) => c.start === view.state.doc.lineAt(view.posAtDOM(box)).number);
        if (now) view.dispatch({ changes: decide(view.state.doc, now, what), userEvent: "input" });
      });
    }
    return box;
  }

  override ignoreEvent(): boolean {
    return true;
  }
}

const look = {
  ours: Decoration.line({ class: "cm-conflict-ours" }),
  theirs: Decoration.line({ class: "cm-conflict-theirs" }),
  base: Decoration.line({ class: "cm-conflict-base" }),
  marker: Decoration.line({ class: "cm-conflict-marker" }),
};

function draw(state: EditorState, list: readonly Conflict[]): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  for (const conflict of list) {
    const { start, base, middle, end } = conflict;
    for (let number = start; number <= end; number++) {
      const { from } = state.doc.line(number);
      if (number === start) builder.add(from, from, Decoration.widget({ widget: new Buttons(conflict), block: true, side: -1 }));
      const isMarker = number === start || number === base || number === middle || number === end;
      builder.add(from, from, isMarker ? look.marker : number > middle ? look.theirs : base !== null && number > base ? look.base : look.ours);
    }
  }
  return builder.finish();
}

interface Found {
  list: readonly Conflict[];
  decorations: DecorationSet;
}

const find = (state: EditorState): Found => {
  const list = conflictsIn(state.doc);
  return { list, decorations: list.length > 0 ? draw(state, list) : Decoration.none };
};

const conflicts = StateField.define<Found>({
  create: find,
  update(now, tr) {
    // Nobody types a conflict. They come with a file, and are only solved here.
    if (!tr.docChanged || (now.list.length === 0 && !isFromDisk(tr))) return now;
    return find(tr.state);
  },
  provide: (field) => [
    EditorView.decorations.from(field, (found) => found.decorations),
    showPanel.from(field, (found) => (found.list.length > 0 ? bar : null)),
  ],
});

export const hasConflicts = (state: EditorState): boolean => (state.field(conflicts, false)?.list.length ?? 0) > 0;

/** Goes to the next conflict, or the one before. After the last one it starts again. */
export function nextConflict(view: EditorView, direction: 1 | -1 = 1): void {
  const { list } = view.state.field(conflicts);
  const here = view.state.doc.lineAt(view.state.selection.main.head).number;
  const ahead = direction === 1 ? list.find(({ start }) => start > here) : list.filter(({ end }) => end < here).at(-1);
  const next = ahead ?? list.at(direction === 1 ? 0 : -1);
  if (next) goTo(view, next);
}

/** Where one starts when a file is opened because of its conflicts. */
export function firstConflict(view: EditorView | null): void {
  const first = view?.state.field(conflicts, false)?.list[0];
  if (view && first) goTo(view, first);
}

function goTo(view: EditorView, { start }: Conflict): void {
  const { from } = view.state.doc.line(start);
  view.dispatch({ selection: { anchor: from }, effects: EditorView.scrollIntoView(from, { y: "center" }) });
}

/** Says above the text how many are left. */
function bar(view: EditorView): Panel {
  const dom = document.createElement("div");
  dom.className = "cm-conflict-bar";
  const text = dom.appendChild(document.createElement("span"));
  const button = (label: string, title: string, direction: 1 | -1) => {
    const b = dom.appendChild(document.createElement("button"));
    b.type = "button";
    b.textContent = label;
    b.title = title;
    b.setAttribute("aria-label", title);
    b.addEventListener("click", () => {
      nextConflict(view, direction);
      view.focus();
    });
  };
  button("↑", t("conflict.previous"), -1);
  button("↓", t("conflict.next"), 1);
  const say = (state: EditorState) => void (text.textContent = t("conflict.left", { count: state.field(conflicts).list.length }));
  say(view.state);
  return { dom, top: true, update: (update) => void (update.docChanged && hasConflicts(update.state) && say(update.state)) };
}

export const conflictSupport: Extension = conflicts;
