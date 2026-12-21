// The light bulb beside the line of the cursor: something can be done there.
// Red if a mistake can be put right. A click shows what, as ⌥⏎ does.

import { type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, GutterMarker, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { showActions } from "../coding";
import { call } from "../host/api";
import { isMac } from "../host/platform";
import { t } from "../i18n";
import { Bulb } from "../icons";
import { get, projectId, report, type Tab } from "../state";

/** How long the cursor rests before the host is asked. */
const DELAY = 450;

class BulbMarker extends GutterMarker {
  constructor(readonly isFix: boolean) {
    super();
  }

  override eq(other: BulbMarker): boolean {
    return other.isFix === this.isFix;
  }

  override toDOM(): Node {
    const icon = document.createElement("span");
    icon.className = `bulb ${this.isFix ? "fix" : "idea"}`;
    // The keys of `showActions`, which cannot be asked for here without a circle of imports.
    icon.title = `${t("code.bulb")} ${isMac ? "⌥⏎" : "Alt+Enter"}`;
    icon.innerHTML = Bulb.markup();
    return icon;
  }
}

const [fixBulb, ideaBulb] = [new BulbMarker(true), new BulbMarker(false)];

/** The start of the line with the bulb. */
interface Lit {
  line: number;
  isFix: boolean;
}

const light = StateEffect.define<Lit | null>();

const lit = StateField.define<Lit | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(light)) return effect.value;
    if (!value) return null;
    // Typing makes it go out. On the same line it stays until the next answer.
    if (tr.docChanged) return null;
    return tr.state.doc.lineAt(tr.state.selection.main.head).from === value.line ? value : null;
  },
});

/** For the gutter it shares with the buttons that run code. `taken` lines have one of those. */
export function bulbMarkers(view: EditorView, taken: (line: number) => boolean): RangeSet<GutterMarker> {
  const value = view.state.field(lit, false);
  if (!value || taken(value.line)) return RangeSet.empty;
  return RangeSet.of([(value.isFix ? fixBulb : ideaBulb).range(value.line)]);
}

/** Whether a click on a line of the gutter was for the bulb. */
export function clickBulb(tab: Tab, view: EditorView, line: number): boolean {
  if (view.state.field(lit, false)?.line !== line) return false;
  void showActions(tab, view).catch(report);
  return true;
}

const asker = (tab: Tab) =>
  ViewPlugin.fromClass(
    class {
      private timer: ReturnType<typeof setTimeout> | undefined;
      /** Counts the questions, so that only the last answer counts. */
      private asked = 0;

      constructor(private readonly view: EditorView) {}

      update(update: ViewUpdate): void {
        if (update.docChanged || update.selectionSet || update.focusChanged) {
          clearTimeout(this.timer);
          this.asked++;
          this.timer = setTimeout(() => void this.ask(), DELAY);
        }
      }

      private async ask(): Promise<void> {
        const { view } = this;
        // Only for somebody who works in this editor now.
        if (!view.hasFocus || get().dialog || !get().project) return;
        const { doc, selection } = view.state;
        const { from, to, head } = selection.main;
        const question = ++this.asked;
        const actions = await call("java.actions", { project: projectId(), path: tab.path, text: doc.toString(), from, to }).catch(() => []);
        if (question !== this.asked || view.state.doc !== doc || !view.state.selection.eq(selection)) return;
        const shown = actions.length > 0 ? { line: doc.lineAt(head).from, isFix: actions.some((action) => action.isFix) } : null;
        const now = view.state.field(lit, false);
        if (shown?.line !== now?.line || shown?.isFix !== now?.isFix) view.dispatch({ effects: light.of(shown) });
      }

      destroy(): void {
        clearTimeout(this.timer);
        this.asked++;
      }
    },
  );

export const bulb = (tab: Tab): Extension => (tab.readOnly || tab.libraryType || tab.comparison ? [] : [lit, asker(tab)]);
