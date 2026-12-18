// Thin lines down the indentation, one for each level, so that the eye can
// follow which lines belong together. The line of the block that holds the
// cursor is darker, as in IDEA. Only the lines that can be seen are looked at.

import { getIndentUnit } from "@codemirror/language";
import { type EditorState, RangeSetBuilder, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { lookOf } from "./look";

/** How far a line is indented, in columns, or `null` if there is nothing on it. */
export function indentOf(text: string, tabSize: number): number | null {
  let column = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c === 32) column++;
    else if (c === 9) column += tabSize - (column % tabSize);
    else return column;
  }
  return null;
}

/** As far as one looks for the next line with something on it. */
const REACH = 200;

/**
 * The indentation of each line, where a blank line belongs to the block it is in:
 * as deep as the shallower of the lines around it.
 */
export function depths(doc: Text, tabSize: number): (line: number) => number {
  const known = new Map<number, number | null>();
  const own = (n: number) => {
    let found = known.get(n);
    if (found === undefined) known.set(n, (found = indentOf(doc.line(n).text, tabSize)));
    return found;
  };
  const nearest = (n: number, step: number): number => {
    for (let i = n + step, seen = 0; i >= 1 && i <= doc.lines && seen < REACH; i += step, seen++) {
      const found = own(i);
      if (found !== null) return found;
    }
    return 0;
  };
  return (n) => own(n) ?? Math.min(nearest(n, -1), nearest(n, 1));
}

/** As far as one looks for the ends of the block with the cursor. */
const BLOCK_REACH = 3000;

/** The column of the guide of the block with the cursor, and the lines it runs along, both ends left out. */
export function activeBlock(state: EditorState, depth: (line: number) => number, unit: number): { column: number; from: number; to: number } | null {
  const { doc } = state;
  const at = doc.lineAt(state.selection.main.head).number;
  const levels = Math.floor(depth(at) / unit);
  if (levels < 1) return null;
  const column = (levels - 1) * unit;
  const inside = (n: number) => indentOf(doc.line(n).text, state.tabSize) === null || depth(n) > column;
  let from = at - 1;
  while (from >= 1 && at - from < BLOCK_REACH && inside(from)) from--;
  let to = at + 1;
  while (to <= doc.lines && to - at < BLOCK_REACH && inside(to)) to++;
  return { column, from, to };
}

const made = new Map<string, Decoration>();

/** The guides of one line, drawn as its background behind the text. */
function guides(levels: number, unit: number, strong: number | null): Decoration {
  const key = `${levels}/${unit}/${strong}`;
  let found = made.get(key);
  if (!found) {
    const layers = [{ image: `repeating-linear-gradient(to right, var(--guide) 0 1px, transparent 1px ${unit}ch)`, size: `${levels * unit}ch 100%`, at: "0 0" }];
    if (strong !== null) layers.unshift({ image: "linear-gradient(var(--guide-strong), var(--guide-strong))", size: "1px 100%", at: `${strong}ch 0` });
    const style = [
      `background-image: ${layers.map((l) => l.image).join(", ")}`,
      `background-size: ${layers.map((l) => l.size).join(", ")}`,
      `background-position: ${layers.map((l) => l.at).join(", ")}`,
      "background-repeat: no-repeat",
      "background-origin: content-box",
    ].join("; ");
    found = Decoration.line({ attributes: { style } });
    made.set(key, found);
  }
  return found;
}

function build(view: EditorView): DecorationSet {
  const { state } = view;
  const unit = getIndentUnit(state);
  if (unit < 1) return Decoration.none;
  const depth = depths(state.doc, state.tabSize);
  const block = activeBlock(state, depth, unit);
  const builder = new RangeSetBuilder<Decoration>();
  let last = 0;
  for (const { from, to } of view.visibleRanges) {
    for (let pos = from; pos <= to;) {
      const line = state.doc.lineAt(pos);
      pos = line.to + 1;
      if (line.number <= last) continue;
      last = line.number;
      const levels = Math.floor(depth(line.number) / unit);
      const strong = block && line.number > block.from && line.number < block.to ? block.column : null;
      if (levels > 0) builder.add(line.from, line.from, guides(levels, unit, strong));
    }
  }
  return builder.finish();
}

/** The guides, if the settings say so. */
export const indentGuides = ViewPlugin.fromClass(
  class {
    shown = lookOf().guides;
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = this.shown ? build(view) : Decoration.none;
    }
    update(update: ViewUpdate) {
      const shown = lookOf().guides;
      if (shown === this.shown && !(shown && (update.docChanged || update.viewportChanged || update.selectionSet))) return;
      this.shown = shown;
      this.decorations = shown ? build(update.view) : Decoration.none;
    }
  },
  { decorations: (plugin) => plugin.decorations },
);
