// What the editor can do with Java: completion, documentation and links.

import { acceptCompletion, closeCompletion, hasNextSnippetField, type Completion, type CompletionContext, type CompletionResult, type CompletionSource } from "@codemirror/autocomplete";
import { indentMore } from "@codemirror/commands";
import { syntaxTree } from "@codemirror/language";
import { type Extension, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, hoverTooltip, keymap } from "@codemirror/view";
import type { CompletionItem } from "../bindings/CompletionItem";
import type { Completions } from "../bindings/Completions";
import { valueTooltip } from "../components/valueTooltip";
import { call } from "../host/api";
import { isMac } from "../host/platform";
import { t } from "../i18n";
import { hasStatements, rowsAt } from "../mappers";
import { showTable } from "../sheets";
import { cursorIn as cursor, get, report, set, type Tab, toast } from "../state";
import { bulb } from "./bulb";
import { openLocation } from "./documents";
import { emphasis } from "./emphasis";
import { inlayHints } from "./inlay";
import { isJava } from "./languages";
import { annotationSupport, statementSource } from "./mapper";
import { refine } from "./match";
import { insertSuggestion } from "./completionEdit";
import { occurrences } from "./occurrences";
import { parameterInfo } from "./parameters";
import { runButtons } from "./runButtons";
import { sticky } from "./sticky";
import { type Suggested, suggestions } from "./suggest";

// ---- completion ------------------------------------------------------------

// Tab replaces the word at the caret. Enter and clicks insert a suggestion.
const replacing = new WeakSet<EditorView>();
function accept(item: CompletionItem) {
  return (view: EditorView, completion: Completion, from: number, to: number) =>
    insertSuggestion(view, completion, item, from, to, replacing.has(view));
}

/** Always filter the complete original list. A longer query may match a substring
 * that none of its one- or two-letter prefixes matched. */
function resultOf(from: number, all: readonly Completion[], original: string, complete: boolean,
  options: readonly Completion[] = all, typed = original): CompletionResult {
  return {
    from, options, filter: false,
    getMatch: (option) => {
      const offset = option.label.toLowerCase().indexOf(typed.toLowerCase());
      return offset < 0 || !typed ? [] : [offset, offset + typed.length];
    },
    update: (_, start, end, context) => {
      if (!complete) return null;
      const now = context.state.sliceDoc(start, end);
      const left = refine(all, original, now);
      return left ? resultOf(start, all, original, true, left, now) : null;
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
  const options = result.items.map((item): Suggested => ({
    label: item.label,
    displayLabel: item.label + item.signature,
    detail: item.detail,
    sign: item.kind,
    apply: accept(item),
  }));
  return resultOf(result.from, options, context.state.sliceDoc(result.from, context.pos), result.complete);
}

export const completeFrom = (source: Source, ...others: CompletionSource[]): Extension =>
  suggestions([(context) => complete(source, context), ...others], { interactionDelay: 0 });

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
  const doc = view.state.doc;
  const text = doc.toString();
  const found = await call("java.definition", cursor(tab, text, offset));
  if (!view.dom.isConnected || view.state.doc !== doc) return;
  const [first] = found;
  if (!first) {
    const rows = await rowsAt(tab, text, offset);
    return rows ? showTable(rows) : toast(t("editor.nothingHere"));
  }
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

/** ⌘U: the method that the one around the cursor overrides, or what its class is made from. */
export async function goToSuper(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const found = await call("java.overridden", cursor(tab, view.state.doc.toString(), offset));
  const [first] = found;
  if (!first) toast(t("editor.noSuper"));
  else if (found.length === 1) await openLocation(first);
  else set({ dialog: { kind: "locations", title: t("actions.superMethod"), locations: found } });
}

/** ⌥Space: what the name at the cursor stands for, or what implements it, without going there. */
export const peek = (implementations: boolean) => async (tab: Tab, view: EditorView, offset: number): Promise<void> => {
  const excerpts = await call("java.excerpts", { ...cursor(tab, view.state.doc.toString(), offset), implementations });
  if (excerpts.length === 0) return toast(t(implementations ? "editor.noImplementations" : "editor.nothingHere"));
  const at = view.coordsAtPos(offset);
  set({ dialog: { kind: "peek", x: at?.left ?? 80, y: (at?.bottom ?? 80) + 4, excerpts } });
};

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

/** Underlines what the mouse points at while Cmd or Ctrl is held. A click goes there. */
export const links = (tab: Tab, go = goToDefinition): Extension => {
  const held = (e: MouseEvent | KeyboardEvent) => (isMac ? e.metaKey : e.ctrlKey) && !e.altKey;
  const java = isJava(tab.path, tab.libraryType);
  let point: { x: number; y: number } | undefined;
  const clear = (view: EditorView) => {
    if (view.state.field(link).size > 0) view.dispatch({ effects: setLink.of(null) });
  };
  // posAtCoords rounds a click on the last half of a letter up to the
  // following punctuation. Resolve the actual character under the pointer.
  function hit(view: EditorView, at: { x: number; y: number }) {
    const found = view.posAndSideAtCoords(at);
    if (!found) return null;
    const pos = java && found.assoc < 0 ? Math.max(0, found.pos - 1) : found.pos;
    const word = view.state.wordAt(pos);
    if (java && (!word || pos >= word.to)) return null;
    return { pos, word };
  }
  function underline(view: EditorView) {
    const word = point && hit(view, point)?.word;
    if (!word) return clear(view);
    const current = view.state.field(link).iter();
    if (current.value === null || current.from !== word.from || current.to !== word.to)
      view.dispatch({ effects: setLink.of({ from: word.from, to: word.to }) });
  }
  return [
    link,
    EditorView.domEventHandlers({
      mousemove(e, view) {
        point = { x: e.clientX, y: e.clientY };
        if (held(e)) underline(view);
        else clear(view);
      },
      keydown(e, view) {
        if (!e.repeat && e.key === (isMac ? "Meta" : "Control") && held(e)) underline(view);
      },
      mousedown(e, view) {
        if (e.button !== 0 || !held(e)) return false;
        const target = hit(view, { x: e.clientX, y: e.clientY });
        if (!target) return false;
        e.preventDefault();
        clear(view);
        void go(tab, view, target.pos).catch(report);
        return true;
      },
      keyup: (e, view) => { if (!held(e)) clear(view); },
      blur: (_, view) => { point = undefined; clear(view); },
      mouseleave: (_, view) => { point = undefined; clear(view); },
    }),
  ];
};

/** Whether a place is in a string, where there can be a statement for MyBatis. */
const isInString = ({ state, pos }: CompletionContext) => /^(StringLiteral|TextBlock)$/.test(syntaxTree(state).resolveInner(pos, -1).name) && hasStatements(".java", state.doc.toString());

// Tab may arrive before the completion menu has loaded. Handle only exact
// abbreviations, never interfere with indentation or active snippet fields.
const abbreviations = new Set(["sout", "serr", "souf", "soutv", "fori", "itar", "iter", "ifn", "inn", "thr", "tryc", "psvm", "main", "psf", "psfi", "psfs"]);
function expand(tab: Tab, view: EditorView) {
  const { doc, selection } = view.state;
  if (hasNextSnippetField(view.state) || view.composing || !selection.main.empty || selection.ranges.length > 1) return false;
  const at = selection.main.head;
  replacing.add(view);
  try {
    if (acceptCompletion(view)) return true;
  } finally {
    replacing.delete(view);
  }
  const line = doc.lineAt(at);
  const match = /(?:^|[^\w$])([a-zA-Z][\w]{0,31})$/.exec(doc.sliceString(line.from, at));
  const key = match?.[1];
  if (!key || !(abbreviations.has(key) || get().settings.templates.some((t) => t.key === key)
    || match[0].startsWith(".") && /^(?:if|else|not|for|nn|null|notnull)$/.test(key))) return false;
  const current = () => view.dom.isConnected && doc === view.state.doc && view.state.selection.eq(selection) && view.hasFocus;
  void call("java.complete", cursor(tab, doc.toString(), at)).then((found) => {
    if (!current()) return;
    const item = found.items.find((i) => i.kind === "snippet" && i.label === key);
    if (!item) { indentMore(view); return; }
    closeCompletion(view);
    accept(item)(view, {label:key}, found.from, at);
  }, () => { if (current()) indentMore(view); });
  return true;
}

const completion = (tab: Tab): Extension => {
  if (tab.readOnly) return [];
  const statements = statementSource(tab);
  return [
    keymap.of([{ key: "Tab", run: (view) => expand(tab, view) }]),
    completeFrom((text, offset) => call("java.complete", cursor(tab, text, offset)), (context) => (isInString(context) ? statements(context) : null)),
  ];
};

export const javaSupport = (tab: Tab): Extension => [
  completion(tab), documentation(tab), links(tab), runButtons(tab), bulb(tab), emphasis, annotationSupport(tab),
  occurrences(tab), parameterInfo(tab), tab.comparison ? [] : [inlayHints(tab), sticky(tab)],
];
