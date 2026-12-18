// A part of the code that something outside of the editor points at, such as
// the expression that is chosen in a list.

import { StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

type Part = { from: number; to: number };

const setEmphasis = StateEffect.define<readonly Part[]>();
const look = Decoration.mark({ class: "cm-emphasis" });

export const emphasis = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    let next = marks.map(tr.changes);
    for (const effect of tr.effects) {
      if (!effect.is(setEmphasis)) continue;
      const parts = effect.value.filter((part) => part.to > part.from && part.to <= tr.state.doc.length);
      next = Decoration.set(parts.map((part) => look.range(part.from, part.to)), true);
    }
    return next;
  },
  provide: (field) => EditorView.decorations.from(field),
});

/** Shows where some parts are, or nothing with `null`. The first one comes into view. */
export function emphasize(view: EditorView, parts: Part | readonly Part[] | null): void {
  const all = parts === null ? [] : "from" in parts ? [parts] : parts;
  const [first] = all;
  const scroll = first ? [EditorView.scrollIntoView(first.from, { y: "nearest", yMargin: 60 })] : [];
  view.dispatch({ effects: [setEmphasis.of(all), ...scroll] });
}
