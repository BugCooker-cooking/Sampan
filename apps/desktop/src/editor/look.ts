// How code looks: its font, size, line height, and whether long lines wrap and
// spaces show. The same for every editor. The terminals follow the font, in
// `consoles.ts`.

import { Decoration, type DecorationSet, MatchDecorator, type ViewUpdate, ViewPlugin } from "@codemirror/view";
import type { EditorSettings } from "../bindings/EditorSettings";
import { get } from "../state";
import { editor } from "./documents";

export const standardLook: EditorSettings = { font: "", fontSize: 13, lineHeight: 1.6, ligatures: false, wrap: false, whitespace: false, guides: true, parameterHints: true, typeHints: true, chainHints: true, stickyLines: true, localHistory: true };

/** The font that comes with Sampan, and what stands in for a character it lacks. */
export const builtInFonts = '"JetBrains Mono Variable", "SF Mono", Menlo, "Cascadia Mono", Consolas, "PingFang SC", "Microsoft YaHei", monospace';

export const lookOf = (): EditorSettings => get().settings.editor ?? standardLook;

/** The font of code, as a list for CSS. A chosen font falls back to the one that comes with Sampan. */
export const codeFonts = (look = lookOf()) => (look.font ? `"${look.font}", ${builtInFonts}` : builtInFonts);

/** Fonts people like for code. Only those on this computer are offered. */
const candidates = [
  "SF Mono", "Menlo", "Monaco", "Consolas", "Cascadia Code", "Cascadia Mono", "Fira Code", "Source Code Pro",
  "Hack", "IBM Plex Mono", "Ubuntu Mono", "Roboto Mono", "Inconsolata", "Courier New",
];

/** A font is there when text in it is as wide as in no other. */
function isInstalled(font: string): boolean {
  const context = document.createElement("canvas").getContext("2d");
  if (!context) return false;
  const sample = "mmmmmmmmmmlli10OO@@WW";
  return ["monospace", "serif", "sans-serif"].some((fallback) => {
    context.font = `40px ${fallback}`;
    const without = context.measureText(sample).width;
    context.font = `40px "${font}", ${fallback}`;
    return context.measureText(sample).width !== without;
  });
}

let installed: string[] | null = null;
export const installedFonts = () => (installed ??= candidates.filter(isInstalled));

/** Puts the settings into effect in the editors. */
export function applyLook(look: EditorSettings): void {
  const root = document.documentElement;
  root.style.setProperty("--code-font", codeFonts(look));
  root.style.setProperty("--code-size", `${look.fontSize}px`);
  root.style.setProperty("--code-line", String(look.lineHeight));
  root.style.setProperty("--code-ligatures", look.ligatures ? "normal" : "none");
  root.toggleAttribute("data-wrap", look.wrap);
  const view = editor();
  if (view) {
    // The sizes of lines are measured again, and the spaces drawn or not.
    view.requestMeasure();
    view.dispatch({});
  }
}

const tab = Decoration.mark({ class: "cm-highlightTab" });
const space = Decoration.mark({ class: "cm-highlightSpace" });
const marks = new MatchDecorator({ regexp: /\t| /g, decoration: (m) => (m[0] === "\t" ? tab : space), boundary: /\S/ });

/** Spaces and tabs as dots and arrows, if the settings say so. */
export const whitespace = ViewPlugin.fromClass(
  class {
    shown = lookOf().whitespace;
    decorations: DecorationSet;
    constructor(view: ViewUpdate["view"]) {
      this.decorations = this.shown ? marks.createDeco(view) : Decoration.none;
    }
    update(update: ViewUpdate) {
      const shown = lookOf().whitespace;
      if (shown !== this.shown) {
        this.shown = shown;
        this.decorations = shown ? marks.createDeco(update.view) : Decoration.none;
      } else if (shown) {
        this.decorations = marks.updateDeco(update, this.decorations);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);
