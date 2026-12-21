// Something to read beside the cursor: what is wrong there, or what a name
// means. It goes with the next key that moves the cursor.

import { forEachDiagnostic, type Diagnostic } from "@codemirror/lint";
import { EditorSelection, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { EditorView, keymap, showTooltip, type Tooltip } from "@codemirror/view";
import { call } from "../host/api";
import { t } from "../i18n";
import { CircleAlert, TriangleAlert } from "../icons";
import { cursorIn, type Tab, toast } from "../state";

const setTip = StateEffect.define<Tooltip | null>();

const field = StateField.define<Tooltip | null>({
  create: () => null,
  update(now, tr) {
    for (const effect of tr.effects) if (effect.is(setTip)) return effect.value;
    return tr.docChanged || tr.selection ? null : now;
  },
  provide: (self) => showTooltip.from(self),
});

const hide = (view: EditorView) => {
  if (!view.state.field(field, false)) return false;
  view.dispatch({ effects: setTip.of(null) });
  return true;
};

export const tips: Extension = [field, Prec.high(keymap.of([{ key: "Escape", run: hide }]))];

/** What is wrong, with how to get help. */
export function explanation(found: readonly Diagnostic[], keys: string): HTMLElement {
  const dom = document.createElement("div");
  dom.className = "problem-tip";
  for (const { severity, message } of found) {
    const line = dom.appendChild(document.createElement("div"));
    line.className = severity === "error" ? "bad" : "warn";
    line.innerHTML = (severity === "error" ? CircleAlert : TriangleAlert).markup(15);
    line.appendChild(document.createElement("span")).textContent = message;
  }
  if (keys) {
    const help = dom.appendChild(document.createElement("footer"));
    help.textContent = t("actions.showActions");
    help.appendChild(document.createElement("kbd")).textContent = keys;
  }
  return dom;
}

interface Placed extends Diagnostic {
  from: number;
  to: number;
}

export function diagnosticsOf(view: EditorView): Placed[] {
  const all: Placed[] = [];
  forEachDiagnostic(view.state, (d, from, to) => all.push({ ...d, from, to }));
  return all.sort((a, b) => a.from - b.from);
}

/** Goes to the next mistake, or the one before, and says what it is. Errors come first: warnings are only visited when there are none. */
export function nextProblem(view: EditorView, step: 1 | -1, keys: string): void {
  const all = diagnosticsOf(view);
  const errors = all.filter((d) => d.severity === "error");
  const wanted = errors.length > 0 ? errors : all;
  const { head } = view.state.selection.main;
  const next = step === 1 ? (wanted.find((d) => d.from > head) ?? wanted[0]) : (wanted.findLast((d) => d.from < head) ?? wanted.at(-1));
  if (!next) return toast(t("problems.noneInFile"));
  const here = all.filter((d) => d.from <= next.from && next.from <= d.to);
  view.dispatch({
    selection: EditorSelection.cursor(next.from),
    effects: [EditorView.scrollIntoView(next.from, { y: "center" }), setTip.of({ pos: next.from, end: next.to, above: false, create: () => ({ dom: explanation(here, keys) }) })],
  });
  view.focus();
}

/** F1: what the name at the cursor means. */
export async function showDocumentation(tab: Tab, view: EditorView, describe: (found: NonNullable<Awaited<ReturnType<typeof hoverAt>>>) => HTMLElement): Promise<void> {
  const { doc, selection } = view.state;
  const found = await hoverAt(tab, view);
  if (view.state.doc !== doc || !view.state.selection.eq(selection)) return;
  if (!found) return toast(t("editor.noDocumentation"));
  const line = doc.line(found.span.line + 1);
  view.dispatch({ effects: setTip.of({ pos: line.from + found.span.column, end: line.from + found.span.endColumn, above: true, create: () => ({ dom: describe(found) }) }) });
}

const hoverAt = (tab: Tab, view: EditorView) => call("java.hover", cursorIn(tab, view.state.doc.toString(), view.state.selection.main.head));
