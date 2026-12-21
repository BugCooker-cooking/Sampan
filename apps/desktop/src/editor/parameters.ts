// What the call around the cursor takes: ⌘P, and by itself after a parenthesis
// or a comma.

import { type Extension, Prec, StateEffect, StateField, type Transaction } from "@codemirror/state";
import { EditorView, keymap, showTooltip, type Tooltip, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { Signatures } from "../bindings/Signatures";
import { call } from "../host/api";
import { t } from "../i18n";
import { cursorIn, type Tab } from "../state";

/** Someone who knows what comes next should not be disturbed. */
const PATIENCE = 550;

const setSignatures = StateEffect.define<Signatures | null>();

const shown = StateField.define<Signatures | null>({
  create: () => null,
  update(now, tr) {
    for (const effect of tr.effects) if (effect.is(setSignatures)) return effect.value;
    return now && tr.docChanged ? { ...now, from: tr.changes.mapPos(now.from, 1) } : now;
  },
  provide: (field) => showTooltip.from(field, (found): Tooltip | null => found && { pos: found.from, above: true, create: () => ({ dom: list(found) }) }),
});

function list({ all }: Signatures): HTMLElement {
  const dom = document.createElement("div");
  dom.className = "parameter-info";
  // Those that cannot be meant any more come last.
  for (const signature of [...all].sort((a, b) => Number(b.isPossible) - Number(a.isPossible))) {
    const line = dom.appendChild(document.createElement("div"));
    line.className = `${signature.isChosen ? "chosen" : ""} ${signature.isPossible ? "" : "impossible"}`;
    if (signature.params.length === 0) line.append(t("editor.noParameters"));
    signature.params.forEach((text, i) => {
      if (i > 0) line.append(", ");
      const part = line.appendChild(document.createElement(i === signature.current ? "b" : "span"));
      part.textContent = text;
    });
  }
  return dom;
}

async function ask(view: EditorView, tab: Tab): Promise<void> {
  const { doc, selection } = view.state;
  const found = await call("java.signatures", cursorIn(tab, doc.toString(), selection.main.head)).catch(() => null);
  const { state } = view;
  // The tab may have gone, or the text gone on. Then another question follows.
  if (state.field(shown, false) === undefined || state.doc !== doc || !state.selection.eq(selection)) return;
  if (found || state.field(shown)) view.dispatch({ effects: setSignatures.of(found) });
}

/** Whether a parenthesis or a comma was typed, also by choosing a method from a list. */
const asksForMore = (tr: Transaction) => {
  if (!tr.isUserEvent("input")) return false;
  let does = false;
  tr.changes.iterChanges((_, __, ___, ____, text) => (does ||= /(\(\)?|,\s?)$/.test(text.toString())));
  return does;
};

class Follower {
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly view: EditorView,
    private readonly tab: Tab,
  ) {}

  update(update: ViewUpdate): void {
    const isOpen = update.state.field(shown) !== null;
    if (isOpen && (update.docChanged || update.selectionSet)) this.schedule(40);
    else if (update.docChanged) {
      clearTimeout(this.timer);
      if (update.transactions.some(asksForMore)) this.schedule(PATIENCE);
    }
  }

  destroy(): void {
    clearTimeout(this.timer);
  }

  private schedule(delay: number): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void ask(this.view, this.tab), delay);
  }
}

const hide = (view: EditorView) => {
  if (!view.state.field(shown, false)) return false;
  view.dispatch({ effects: setSignatures.of(null) });
  return true;
};

export const showParameters = (tab: Tab, view: EditorView): Promise<void> => ask(view, tab);

export const parameterInfo = (tab: Tab): Extension => [
  shown,
  ViewPlugin.define((view) => new Follower(view, tab)),
  Prec.high(keymap.of([{ key: "Escape", run: hide }])),
  EditorView.domEventHandlers({ blur: (_, view) => void setTimeout(() => view.hasFocus || hide(view)) }),
];
