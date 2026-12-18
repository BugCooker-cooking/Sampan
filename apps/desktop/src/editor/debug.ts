// Breakpoints in the place of line numbers, the line where a program has
// stopped, and the values next to the code.

import { type ChangeDesc, type EditorState, type Extension, MapMode, RangeSet, StateEffect, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, gutterLineClass, GutterMarker, lineNumberMarkers, lineNumbers, ViewPlugin, WidgetType } from "@codemirror/view";
import type { Breakpoint } from "../bindings/Breakpoint";
import { activeSession, changeBreakpoint, type DebugStore, debug, type Shown, toggleBreakpoint, useDebug } from "../debugging";
import { t } from "../i18n";
import { get, report, set, type Tab } from "../state";
import { isFromDisk } from "./documents";

// ---- breakpoints -------------------------------------------------------------

interface Mark {
  id: number;
  /** The first character of the code in its line. */
  at: number;
  look: string;
  title: string;
}

function codeIn(doc: Text, at: number): { from: number; to: number } | null {
  const line = doc.lineAt(at);
  const start = line.text.search(/\S/);
  return start < 0 ? null : { from: line.from + start, to: line.from + line.text.trimEnd().length };
}

/** Where the code of a line is after a change. `null` if it was deleted. */
export function follow(at: number, before: Text, after: Text, changes: ChangeDesc): number | null {
  const code = codeIn(before, at);
  if (!code) return null;
  const from = changes.mapPos(code.from, 1);
  if (from < changes.mapPos(code.to, -1)) return from;
  // Something else was written in its place, or the whole line is gone.
  const line = before.lineAt(at);
  const isThere = changes.mapPos(line.from, -1, MapMode.TrackBefore) !== null && changes.mapPos(line.to, 1, MapMode.TrackAfter) !== null;
  return isThere ? (codeIn(after, changes.mapPos(code.to, -1))?.from ?? null) : null;
}

const setMarks = StateEffect.define<readonly Mark[]>();

const marks = StateField.define<readonly Mark[]>({
  create: () => [],
  update(now, tr) {
    let next = now;
    if (tr.docChanged && next.length > 0) {
      next = next.flatMap((mark) => {
        const at = follow(mark.at, tr.startState.doc, tr.newDoc, tr.changes);
        return at === null ? [] : [{ ...mark, at }];
      });
    }
    for (const effect of tr.effects) if (effect.is(setMarks)) next = effect.value;
    return next;
  },
  provide: (field) =>
    lineNumberMarkers.compute([field], (state) => {
      const byLine = new Map(state.field(field).map((mark) => [state.doc.lineAt(mark.at).from, new BreakpointMarker(mark.look, mark.title)]));
      return RangeSet.of([...byLine].map(([from, marker]) => marker.range(from)), true);
    }),
});

class BreakpointMarker extends GutterMarker {
  constructor(
    private readonly look: string,
    private readonly title: string,
  ) {
    super();
  }

  override eq(other: BreakpointMarker): boolean {
    return other.look === this.look && other.title === this.title;
  }

  override toDOM(): Node {
    const dot = document.createElement("span");
    dot.className = this.look;
    dot.title = this.title;
    return dot;
  }
}

/** The classes that make a breakpoint look like what it does. */
export function lookOf(b: Breakpoint, { settings, ...store }: DebugStore = debug()): string {
  const status = activeSession({ settings, ...store })?.state.status;
  const isLost = status && !status.ended && b.enabled && !settings.muted && !status.bound.includes(b.id);
  return [
    "breakpoint", `on-${b.kind}`, !b.enabled && "disabled", settings.muted && "muted", b.halt === "nothing" && "quiet",
    (b.condition || b.fromHit > 1) && "conditional", isLost && "unbound",
  ].filter(Boolean).join(" ");
}

function titleOf(b: Breakpoint): string {
  const facts = [
    t(`breakpoint.${b.kind}`),
    b.condition && `${t("breakpoint.condition")}: ${b.condition}`,
    b.log && `${t("breakpoint.log")}: ${b.log}`,
    b.fromHit > 1 && t("breakpoint.fromHitShort", { count: b.fromHit }),
  ];
  return facts.filter(Boolean).join("\n");
}

const isIn = (tab: Tab) => (b: Breakpoint) => b.path === tab.path && b.libraryType === tab.libraryType;

/** The breakpoints of a file. Lines that were not saved yet, only we know. */
function marksOf(tab: Tab, state: EditorState, known: readonly Mark[]): Mark[] {
  const isDirty = get().tabs.find((other) => other.id === tab.id)?.dirty;
  return debug().settings.breakpoints.filter(isIn(tab)).map((b) => {
    const line = state.doc.line(Math.min(b.line + 1, state.doc.lines));
    const moved = isDirty ? known.find((mark) => mark.id === b.id)?.at : undefined;
    return { id: b.id, at: moved ?? codeIn(state.doc, line.from)?.from ?? line.from, look: lookOf(b), title: titleOf(b) };
  });
}

/** The breakpoints that are left in a text, and their lines. */
export function breakpointLines(state: EditorState): [number, number][] | null {
  return state.field(marks, false)?.map(({ id, at }) => [id, state.doc.lineAt(at).number - 1]) ?? null;
}

const markAt = (view: EditorView, from: number) => {
  const line = view.state.doc.lineAt(from);
  return view.state.field(marks).find((mark) => mark.at >= line.from && mark.at <= line.to);
};

const gutter = lineNumbers({
  domEventHandlers: {
    mousedown(view, line, event) {
      const { button, clientX: x, clientY: y } = event as MouseEvent;
      const mark = markAt(view, line.from);
      const number = view.state.doc.lineAt(line.from).number - 1;
      if (button === 0) void toggleBreakpoint(number, { x, y }).catch(report);
      else if (button === 1 && mark) {
        const enabled = debug().settings.breakpoints.find((b) => b.id === mark.id)?.enabled;
        void changeBreakpoint(mark.id, { enabled: !enabled }).catch(report);
      }
      return true;
    },
    contextmenu(view, line, event) {
      const { clientX: x, clientY: y } = event as MouseEvent;
      event.preventDefault();
      const ask = () => {
        const mark = markAt(view, line.from);
        if (mark) set({ dialog: { kind: "breakpoint", id: mark.id, x, y } });
        return mark !== undefined;
      };
      if (!ask()) void toggleBreakpoint(view.state.doc.lineAt(line.from).number - 1).then(ask).catch(report);
      return true;
    },
  },
});

// ---- the place where the program is --------------------------------------------

interface Execution {
  decorations: DecorationSet;
  gutter: RangeSet<GutterMarker>;
}

const nowhere: Execution = { decorations: Decoration.none, gutter: RangeSet.empty };
const setExecution = StateEffect.define<{ line: number; top: boolean; values: readonly Shown[] } | null>();

class StopMarker extends GutterMarker {
  constructor(override readonly elementClass: string) {
    super();
  }
}

const [stopMarker, callMarker] = [new StopMarker("cm-stop-gutter"), new StopMarker("cm-call-gutter")];
const [stopLine, callLine] = [Decoration.line({ class: "cm-stop-line" }), Decoration.line({ class: "cm-call-line" })];

class InlineValues extends WidgetType {
  constructor(private readonly values: readonly Shown[]) {
    super();
  }

  override eq(other: InlineValues): boolean {
    return JSON.stringify(other.values) === JSON.stringify(this.values);
  }

  override toDOM(): HTMLElement {
    const box = document.createElement("span");
    box.className = "cm-values";
    for (const { name, text, changed } of this.values) {
      const value = document.createElement("span");
      if (changed) value.className = "changed";
      value.textContent = `${name}: ${text}`;
      box.append(value);
    }
    return box;
  }

  override ignoreEvent(): boolean {
    return false;
  }
}

const execution = StateField.define<Execution>({
  create: () => nowhere,
  update(now, tr) {
    let next = now;
    if (tr.docChanged && now !== nowhere) next = { decorations: now.decorations.map(tr.changes), gutter: now.gutter.map(tr.changes) };
    for (const effect of tr.effects) {
      if (!effect.is(setExecution)) continue;
      if (!effect.value) {
        next = nowhere;
        continue;
      }
      const { line, top, values } = effect.value;
      const { doc } = tr.state;
      const lineFrom = (number: number) => doc.line(Math.min(number + 1, doc.lines));
      const byLine = new Map<number, Shown[]>();
      for (const value of values) byLine.set(value.line, [...(byLine.get(value.line) ?? []), value]);
      next = {
        decorations: Decoration.set([
          (top ? stopLine : callLine).range(lineFrom(line).from),
          ...[...byLine].map(([number, list]) => Decoration.widget({ widget: new InlineValues(list), side: 1 }).range(lineFrom(number).to)),
        ], true),
        gutter: RangeSet.of([(top ? stopMarker : callMarker).range(lineFrom(line).from)]),
      };
    }
    return next;
  },
  provide: (field) => [
    EditorView.decorations.from(field, (value) => value.decorations),
    gutterLineClass.from(field, (value) => value.gutter),
  ],
});

/** What the editor of a file has to show of the program that has stopped. */
function executionIn(tab: Tab, store: DebugStore) {
  const session = activeSession(store);
  const place = session?.place;
  if (!place || place.path !== tab.path || place.libraryType !== tab.libraryType) return null;
  return { line: place.span.line, top: session.frame === 0, values: session.inline };
}

const inStep = (tab: Tab) =>
  ViewPlugin.define((view) => {
    let alive = true;
    let shown = "null";
    const showMarks = () => {
      if (alive) view.dispatch({ effects: setMarks.of(marksOf(tab, view.state, view.state.field(marks))) });
    };
    const showExecution = () => {
      const next = executionIn(tab, debug());
      const key = JSON.stringify(next);
      if (!alive || key === shown) return;
      shown = key;
      view.dispatch({ effects: setExecution.of(next) });
    };
    // The view is still being put together here.
    queueMicrotask(() => {
      showMarks();
      showExecution();
    });
    const bound = (s: DebugStore) => activeSession(s)?.state.status.bound.join();
    const unsubscribe = useDebug.subscribe((now, before) => {
      if (now.settings !== before.settings || bound(now) !== bound(before) || now.active !== before.active) showMarks();
      showExecution();
    });
    return {
      update(update) {
        // The host has followed the breakpoints through this change.
        if (update.docChanged && update.transactions.some(isFromDisk)) queueMicrotask(showMarks);
      },
      destroy() {
        alive = false;
        unsubscribe();
      },
    };
  });

export const debugSupport = (tab: Tab): Extension => [
  marks.init((state) => marksOf(tab, state, [])),
  execution,
  gutter,
  inStep(tab),
  EditorView.editorAttributes.of({ class: "cm-breakable" }),
];
