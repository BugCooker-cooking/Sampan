// Marks every place in the file that means the same as the one at the cursor:
// other uses of a variable, or the other ways out of a method.

import { EditorSelection, type Extension, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { Occurrence } from "../bindings/Occurrence";
import { call } from "../host/api";
import { cursorIn, type Tab } from "../state";

const DELAY = 140;

const setOccurrences = StateEffect.define<readonly Occurrence[]>();
const read = Decoration.mark({ class: "cm-occurrence" });
const written = Decoration.mark({ class: "cm-occurrence cm-written" });

const field = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    // What one types can change what everything means.
    let next = tr.docChanged ? Decoration.none : marks;
    // Drop the old highlight as the caret leaves it. Removing it later
    // would detach the element under a pending debugger hover.
    if (tr.selection && next.size) {
      const { main, ranges } = tr.selection;
      let inside = false;
      if (main.empty && ranges.length === 1) next.between(main.head, main.head, () => { inside = true; });
      if (!inside) next = Decoration.none;
    }
    for (const effect of tr.effects) {
      if (effect.is(setOccurrences)) next = Decoration.set(effect.value.map((o) => (o.isWrite ? written : read).range(o.from, o.to)), true);
    }
    return next;
  },
  provide: (self) => EditorView.decorations.from(self),
});

export interface Marked {
  from: number;
  to: number;
  isWrite: boolean;
}

/** The marked places, in order. */
export function occurrencesOf(view: EditorView): Marked[] {
  const out: Marked[] = [];
  const marks = view.state.field(field, false);
  for (const at = marks?.iter(); at?.value; at.next()) out.push({ from: at.from, to: at.to, isWrite: at.value === written });
  return out;
}

/** Whether a change of the editor can have changed the marks. */
export const hasNewOccurrences = (update: ViewUpdate) => update.startState.field(field, false) !== update.state.field(field, false);

class Follower {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private isAlive = true;

  constructor(
    private readonly view: EditorView,
    private readonly tab: Tab,
  ) {
    this.schedule();
  }

  update(update: ViewUpdate): void {
    if ((update.docChanged || update.selectionSet) && !update.state.field(field).size) this.schedule();
  }

  destroy(): void {
    this.isAlive = false;
    clearTimeout(this.timer);
  }

  private schedule(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.ask(), DELAY);
  }

  private async ask(): Promise<void> {
    const { doc, selection } = this.view.state;
    const show = (found: readonly Occurrence[]) => {
      const isKnown = found.length === 0 && occurrencesOf(this.view).length === 0;
      if (this.isAlive && !isKnown) this.view.dispatch({ effects: setOccurrences.of(found) });
    };
    // A selection marks the same text instead.
    if (!selection.main.empty || selection.ranges.length > 1) return show([]);
    const found = await call("java.occurrences", cursorIn(this.tab, doc.toString(), selection.main.head)).catch(() => []);
    const { state } = this.view;
    if (state.doc === doc && state.selection.eq(selection)) show(found);
  }
}

/** Goes to the next marked place, or the one before. */
export const nextMarked = (step: 1 | -1) => (view: EditorView): boolean => {
  const all = occurrencesOf(view);
  const { head } = view.state.selection.main;
  const next = step === 1 ? (all.find(({ from }) => from > head) ?? all[0]) : (all.findLast(({ to }) => to < head) ?? all.at(-1));
  if (!next) return false;
  view.dispatch({ selection: EditorSelection.cursor(next.from), effects: EditorView.scrollIntoView(next.from, { y: "nearest", yMargin: 90 }) });
  return true;
};

export const occurrences = (tab: Tab): Extension => [field, ViewPlugin.define((view) => new Follower(view, tab))];
