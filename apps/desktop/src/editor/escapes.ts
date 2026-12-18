// Characters written as `\u4e2d` in `.properties` files show as what they
// are, as with IDEA's transparent native-to-ASCII conversion. A file that
// writes its characters this way goes on doing so: what is typed into it is
// written as escapes when it is saved, and still shows as it was typed.

import { RangeSetBuilder } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";

interface Escape {
  from: number;
  to: number;
  char: string;
}

const isComment = (line: string) => /^[ \t\f]*[#!]/.test(line);
const hex4 = /^[0-9a-fA-F]{4}$/;
/** What would be hard to see as itself: controls, spaces of all kinds, marks without width. */
const unseen = /^[\p{C}\p{Z}]$/u;

/** The escapes of a line that stand for characters one can see. */
export function escapesIn(line: string): Escape[] {
  const out: Escape[] = [];
  for (let i = 0; i < line.length; i++) {
    if (line[i] !== "\\") continue;
    const at = i;
    // Any other escape, `\\` included, is two characters long.
    i++;
    if (line[i] !== "u" || !hex4.test(line.slice(i + 1, i + 5))) continue;
    const high = parseInt(line.slice(i + 1, i + 5), 16);
    let end = i + 5;
    let char = String.fromCharCode(high);
    if (high >= 0xd800 && high <= 0xdbff) {
      const low = line.slice(end + 2, end + 6);
      const isLow = line.slice(end, end + 2) === "\\u" && hex4.test(low) && parseInt(low, 16) >= 0xdc00 && parseInt(low, 16) <= 0xdfff;
      if (!isLow) continue;
      char = String.fromCharCode(high, parseInt(low, 16));
      end += 6;
    }
    i = end - 1;
    if (!unseen.test(char)) out.push({ from: at, to: end, char });
  }
  return out;
}

class Character extends WidgetType {
  constructor(
    readonly char: string,
    readonly raw: string,
  ) {
    super();
  }

  eq(other: Character) {
    return other.raw === this.raw;
  }

  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-escaped";
    span.textContent = this.char;
    span.title = this.raw;
    return span;
  }

  ignoreEvent() {
    return false;
  }
}

function decorate(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  let done = -1;
  for (const { from, to } of view.visibleRanges) {
    for (let pos = Math.max(from, done + 1); pos <= to; ) {
      const line = view.state.doc.lineAt(pos);
      if (!isComment(line.text)) {
        for (const e of escapesIn(line.text)) {
          const widget = new Character(e.char, line.text.slice(e.from, e.to));
          builder.add(line.from + e.from, line.from + e.to, Decoration.replace({ widget }));
        }
      }
      done = line.to;
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

/** Shows escaped characters as themselves, each one a single step for the cursor. */
export const escapedCharacters = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = decorate(view);
    }
    update(update: ViewUpdate) {
      if (update.docChanged || update.viewportChanged) this.decorations = decorate(update.view);
    }
  },
  {
    decorations: (plugin) => plugin.decorations,
    provide: (plugin) => EditorView.atomicRanges.of((view) => view.plugin(plugin)?.decorations ?? Decoration.none),
  },
);

/**
 * Whether a file writes characters beyond ASCII as escapes: it has some, and
 * none written as they are. Comments do not count, they are for people.
 */
export function writesEscapes(text: string): boolean {
  let escaped = false;
  for (const line of text.split("\n")) {
    if (isComment(line)) continue;
    if (/[^\x00-\x7f]/.test(line)) return false;
    escaped ||= escapesIn(line).some((e) => e.char.codePointAt(0)! > 0x7f);
  }
  return escaped;
}

/** The text with the characters beyond ASCII of its keys and values escaped. */
export function escapeTyped(text: string): string {
  // In the case of the escapes that are there: Java's own are upper case.
  const sample = [...text.matchAll(/\\u([0-9a-fA-F]{4})/g)].map((m) => m[1] ?? "").find((hex) => /[a-fA-F]/.test(hex));
  const lower = sample !== undefined && sample === sample.toLowerCase();
  const escape = (c: string) => {
    let out = "";
    for (let i = 0; i < c.length; i++) {
      const hex = c.charCodeAt(i).toString(16).padStart(4, "0");
      out += `\\u${lower ? hex : hex.toUpperCase()}`;
    }
    return out;
  };
  return text
    .split("\n")
    .map((line) => (isComment(line) ? line : line.replace(/[^\x00-\x7f]/gu, escape)))
    .join("\n");
}
