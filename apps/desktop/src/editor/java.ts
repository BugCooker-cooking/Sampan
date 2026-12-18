// What the editor can do with Java: completion, documentation and links.

import { autocompletion, type Completion, type CompletionContext, type CompletionResult, insertCompletionText, pickedCompletion, snippet } from "@codemirror/autocomplete";
import { type Extension, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, hoverTooltip } from "@codemirror/view";
import type { CompletionItem } from "../bindings/CompletionItem";
import type { CompletionKind } from "../bindings/CompletionKind";
import type { Completions } from "../bindings/Completions";
import { valueTooltip } from "../components/valueTooltip";
import { call } from "../host/api";
import { isMac } from "../host/platform";
import { t } from "../i18n";
import { projectId, report, set, type Tab, toast } from "../state";
import { bulb } from "./bulb";
import { openLocation } from "./documents";
import { emphasis } from "./emphasis";
import { isJava } from "./languages";
import { fits } from "./match";
import { runButtons } from "./runButtons";

const cursor = (tab: Tab, text: string, offset: number) => ({
  project: projectId(),
  path: tab.path,
  libraryType: tab.libraryType,
  text,
  offset,
});

// ---- completion ------------------------------------------------------------

const badges: Record<CompletionKind, string> = {
  keyword: "", snippet: "…", variable: "v", field: "f", method: "m", class: "C", interface: "I", enum: "E", constant: "c", package: "p", property: "k",
};

interface Option extends Completion {
  kind: CompletionKind;
}

function accept(item: CompletionItem) {
  return (view: EditorView, completion: Completion, from: number, to: number) => {
    let shift = 0;
    if (item.import) {
      const { doc } = view.state;
      const at = item.import.line < doc.lines ? doc.line(item.import.line + 1).from : doc.length;
      view.dispatch({ changes: { from: at, insert: item.import.text }, userEvent: "input.complete" });
      if (at <= from) shift = item.import.text.length;
    }
    if (item.insert.includes("${")) {
      snippet(item.insert)(view, completion, from + shift, to + shift);
    } else {
      view.dispatch({
        ...insertCompletionText(view.state, item.insert, from + shift, to + shift),
        annotations: pickedCompletion.of(completion),
      });
    }
  };
}

/** The host knows Java and has sorted the list, so it is shown as it is. */
function resultOf(from: number, options: readonly Completion[], typed: string, complete: boolean): CompletionResult {
  return {
    from,
    options,
    filter: false,
    getMatch: (option) => (option.label.toLowerCase().startsWith(typed.toLowerCase()) ? [0, typed.length] : []),
    // While one goes on typing, a complete list only gets shorter. That needs
    // no new question, so the list is always ready to be used.
    update: (_, start, end, context) => {
      const now = context.state.sliceDoc(start, end);
      if (!complete || !now.startsWith(typed) || !/^[\w$]*$/.test(now)) return null;
      const left = options.filter((option) => fits(now, option.label));
      const exact = (option: Completion) => (option.label.toLowerCase().startsWith(now.toLowerCase()) ? 0 : 1);
      return left.length === 0 ? null : resultOf(start, left.sort((x, y) => exact(x) - exact(y)), now, true);
    },
  };
}

type Source = (text: string, offset: number) => Promise<Completions>;

async function complete(source: Source, context: CompletionContext): Promise<CompletionResult | null> {
  const word = context.matchBefore(/[\w$\u0080-\uffff]*/);
  const start = word?.from ?? context.pos;
  const before = context.state.sliceDoc(Math.max(0, start - 2), start);
  const asked = context.explicit || /[.@]$|::$/.test(before) || start < context.pos;
  if (!asked) return null;
  const result = await source(context.state.doc.toString(), context.pos).catch(() => null);
  if (!result || context.aborted || result.items.length === 0) return null;
  const options: Option[] = result.items.map((item) => ({
    label: item.label,
    displayLabel: item.label + item.signature,
    detail: item.detail,
    kind: item.kind,
    apply: accept(item),
  }));
  return resultOf(result.from, options, context.state.sliceDoc(result.from, context.pos), result.complete);
}

export const completeFrom = (source: Source): Extension =>
  autocompletion({
    override: [(context) => complete(source, context)],
    icons: false,
    activateOnTypingDelay: 40,
    maxRenderedOptions: 60,
    addToOptions: [
      {
        position: 10,
        render: (option) => {
          const badge = document.createElement("span");
          const { kind } = option as Option;
          badge.className = `badge badge-${kind}`;
          badge.textContent = badges[kind];
          return badge;
        },
      },
    ],
  });

// ---- documentation -----------------------------------------------------------

/** What is known of a name: its signature, where it is from and what it is for. */
export function describe(found: { signature: string; container: string; doc: string; defaultValue: string | null; deprecated: string | null }): HTMLElement {
  const dom = document.createElement("div");
  dom.className = "hover-doc";
  const part = (name: string, text: string) => {
    if (!text) return;
    const element = document.createElement("div");
    element.className = name;
    element.textContent = text;
    dom.append(element);
  };
  part("hover-signature", found.signature);
  part("hover-container", found.container);
  if (found.deprecated !== null) part("hover-deprecated", found.deprecated ? t("config.deprecatedFor", { name: found.deprecated }) : t("config.deprecated"));
  part("hover-text", found.doc);
  if (found.defaultValue !== null) part("hover-default", t("config.default", { value: found.defaultValue }));
  return dom;
}

export const documentation = (tab: Tab): Extension =>
  hoverTooltip(
    async (view, pos) => {
      const at = cursor(tab, view.state.doc.toString(), pos);
      const value = isJava(tab.path, tab.libraryType) ? await valueTooltip(view.state.doc, at) : null;
      if (value) return value;
      const hover = await call("java.hover", at).catch(() => null);
      if (!hover) return null;
      const line = view.state.doc.line(hover.span.line + 1);
      return {
        pos: line.from + hover.span.column,
        end: line.from + hover.span.endColumn,
        above: true,
        create: () => ({ dom: describe(hover) }),
      };
    },
    { hoverTime: 450 },
  );

// ---- navigation ------------------------------------------------------------

export async function goToDefinition(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const found = await call("java.definition", cursor(tab, view.state.doc.toString(), offset));
  const [first] = found;
  if (!first) return toast(t("editor.nothingHere"));
  if (found.length > 1) return set({ dialog: { kind: "locations", title: t("actions.definition"), locations: found } });
  const line = view.state.doc.lineAt(offset);
  const column = offset - line.from;
  const isHere =
    first.path === tab.path && first.libraryType === tab.libraryType && first.span.line === line.number - 1 &&
    column >= first.span.column && column <= first.span.endColumn;
  // On the declaration itself, the interesting question is who uses it.
  if (isHere) await findUsages(tab, view, offset);
  else await openLocation(first);
}

export async function goToImplementations(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const found = await call("java.implementations", cursor(tab, view.state.doc.toString(), offset));
  const [first] = found;
  if (!first) toast(t("editor.noImplementations"));
  else if (found.length === 1) await openLocation(first);
  else set({ dialog: { kind: "locations", title: t("actions.implementations"), locations: found } });
}

export async function findUsages(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const usages = await call("java.references", cursor(tab, view.state.doc.toString(), offset));
  set((s) => ({
    bottom: "find",
    find: { ...s.find, usagesOf: usages.title, matches: usages.matches, truncated: false, searched: true },
  }));
}

const setLink = StateEffect.define<{ from: number; to: number } | null>();

const link = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    let next = tr.docChanged ? Decoration.none : marks;
    for (const effect of tr.effects) {
      if (effect.is(setLink)) {
        next = effect.value ? Decoration.set(Decoration.mark({ class: "cm-link" }).range(effect.value.from, effect.value.to)) : Decoration.none;
      }
    }
    return next;
  },
  provide: (field) => EditorView.decorations.from(field),
});

/** Underlines what the mouse points at while Cmd or Ctrl is held. */
export const links = (tab: Tab): Extension => {
  const held = (e: MouseEvent | KeyboardEvent) => (isMac ? e.metaKey : e.ctrlKey);
  const clear = (view: EditorView) => {
    if (view.state.field(link).size > 0) view.dispatch({ effects: setLink.of(null) });
  };
  return [
    link,
    EditorView.domEventHandlers({
      mousemove(e, view) {
        const pos = held(e) ? view.posAtCoords({ x: e.clientX, y: e.clientY }) : null;
        const word = pos === null ? null : view.state.wordAt(pos);
        if (!word) return clear(view);
        const current = view.state.field(link).iter();
        if (current.value === null || current.from !== word.from) view.dispatch({ effects: setLink.of({ from: word.from, to: word.to }) });
      },
      mousedown(e, view) {
        if (e.button !== 0 || !held(e) || e.altKey) return false;
        const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
        if (pos === null) return false;
        e.preventDefault();
        clear(view);
        void goToDefinition(tab, view, pos).catch(report);
        return true;
      },
      keyup: (_, view) => clear(view),
      mouseleave: (_, view) => clear(view),
    }),
  ];
};

const completion = (tab: Tab): Extension =>
  tab.readOnly ? [] : completeFrom((text, offset) => call("java.complete", cursor(tab, text, offset)));

export const javaSupport = (tab: Tab): Extension => [completion(tab), documentation(tab), links(tab), runButtons(tab), bulb(tab), emphasis];

/** Mapper files lead to the Java code they belong to. */
export const xmlSupport = (tab: Tab): Extension => [links(tab), autocompletion()];
