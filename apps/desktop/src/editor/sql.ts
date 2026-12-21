// What the editor can do with SQL: run the statements in it, say what can come
// next, and what a name stands for.

import { type Completion, type CompletionContext, type CompletionSource, pickedCompletion } from "@codemirror/autocomplete";
import { indentUnit, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, RangeSetBuilder } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, gutter, GutterMarker, hoverTooltip, MatchDecorator, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { SqlCompletions } from "../bindings/SqlCompletions";
import type { SqlMeaning } from "../bindings/SqlMeaning";
import type { SqlSuggestion } from "../bindings/SqlSuggestion";
import type { SuggestionKind } from "../bindings/SuggestionKind";
import { openRows } from "../databaseMenus";
import { useDatabase } from "../database";
import { call } from "../host/api";
import { isMac } from "../host/platform";
import { t } from "../i18n";
import { kindOf, readTarget, runSql, type Source, targetOf, useSql } from "../sqlRuns";
import { projectId, report, type Tab, toast } from "../state";
import { statementAt, statementsOn } from "../statements";
import { dialect, hasPlaces, sqlColours } from "./dialects";
import { describe, links } from "./java";
import { runIcon } from "./runButtons";
import { setStatements, sqlMarks } from "./sqlMarks";
import type { Sign } from "../signs";
import { type Suggested, suggestions } from "./suggest";

/** Longer texts are no longer taken apart. */
const MOST = 4_000_000;
/** In longer ones, only the statements around the cursor are sent. */
const LONG = 100_000;

export const sourceIn = (state: EditorState): Source => {
  const { from, to, head } = state.selection.main;
  return { doc: state.doc, selection: { from, to, head } };
};

/** A part of the text that is enough to understand the place. */
function around(state: EditorState, pos: number): { text: string; start: number } {
  const { doc } = state;
  if (doc.length <= LONG) return { text: doc.toString(), start: 0 };
  const { statements } = state.field(sqlMarks);
  const before = statements.findLastIndex((s) => s.from < pos);
  const start = statements[Math.max(0, before - 1)]?.from ?? Math.max(0, pos - LONG);
  const end = statements[before + 2]?.to ?? Math.min(doc.length, pos + LONG);
  return { text: doc.sliceString(start, Math.max(end, pos)), start };
}

const cursor = (tab: Tab, text: string, offset: number) => {
  const target = targetOf(tab.path);
  return { project: projectId(), source: target?.source ?? "", schema: target?.schema ?? "", kind: kindOf(tab.path), text, offset };
};

// ---- completion ----------------------------------------------------------------

const signOf: Record<SuggestionKind, Sign> = {
  word: "keyword", function: "function", schema: "schema", table: "table", view: "view", column: "column", alias: "variable", condition: "condition", value: "value",
  parameter: "parameter", class: "class", method: "method", property: "property", fragment: "snippet",
};

/** Puts a suggestion in, for the whole word it was asked for. If it has several lines, they begin below the first one. */
const accept = (item: SqlSuggestion, rest: number) => (view: EditorView, completion: Completion, from: number, to: number) => {
  const { state } = view;
  const line = state.doc.lineAt(from);
  const margin = /^\s*/.exec(line.text)?.[0] ?? "";
  const moved = (text: string) => text.replace(/\n(\t*)/g, (_, deeper: string) => `\n${margin}${state.facet(indentUnit).repeat(deeper.length)}`);
  // No blanks stay behind at the end of a line.
  const start = item.insert.startsWith("\n") ? line.from + line.text.slice(0, from - line.from).trimEnd().length : from;
  view.dispatch({
    changes: { from: start, to: Math.min(state.doc.length, to + rest), insert: moved(item.insert) },
    selection: { anchor: start + moved(item.insert.slice(0, item.cursor)).length }, annotations: pickedCompletion.of(completion), userEvent: "input.complete", scrollIntoView: true,
  });
};

/** `isSorted`: the host has left out what does not fit, and knows the order. */
type Asked = (context: CompletionContext) => Promise<(SqlCompletions & { isSorted?: boolean }) | null>;

/** Suggestions of the host for SQL, behind the signs that make one look for something. */
export const sqlSource = (asked: Asked, signs = /[\p{L}\p{N}_$.'"`[]/u): CompletionSource => async (context) => {
  const before = context.state.sliceDoc(Math.max(0, context.pos - 1), context.pos);
  if (!context.explicit && !signs.test(before)) return null;
  const result = await asked(context).catch(() => null);
  if (!result || context.aborted || result.items.length === 0) return null;
  const rest = Math.max(0, result.to - context.pos);
  const typed = context.state.sliceDoc(result.from, context.pos);
  // With `on i`, the condition that begins with `i` is of more use than `i`.
  const isThere = (item: SqlSuggestion) => item.kind === "alias" && item.insert === typed;
  const options = result.items.map((item, i): Suggested => ({
    label: item.label, detail: [item.detail, item.comment].filter(Boolean).join("  "), boost: isThere(item) ? -99 : item.rank, apply: accept(item, rest), sign: signOf[item.kind],
    // Columns stay in the order of their table, instead of that of the alphabet.
    sortText: String(i).padStart(4, "0"),
  }));
  if (result.isSorted) {
    const letters = typed.toLowerCase();
    return { from: result.from, options, filter: false, getMatch: ({ label }) => (label.toLowerCase().startsWith(letters) ? [0, typed.length] : []) };
  }
  const aliases = new Set(result.items.flatMap((item) => (item.kind === "alias" && item.insert !== typed ? [item.insert] : [])));
  return { from: result.from, options, validFor: (text) => !result.isCut && !aliases.has(text) && /^[\p{L}\p{N}_$]*$/u.test(text) };
};

export const sqlCompletion = (asked: Asked): Extension => suggestions([sqlSource(asked)]);

const completion = (tab: Tab): Extension =>
  sqlCompletion(async ({ state, pos }) => {
    const { text, start } = around(state, pos);
    const found = await call("database.complete", cursor(tab, text, pos - start));
    return { ...found, from: found.from + start, to: found.to + start };
  });

// ---- what a name stands for -------------------------------------------------------

async function meaningAt(tab: Tab, state: EditorState, pos: number): Promise<SqlMeaning | null> {
  if (!targetOf(tab.path)) return null;
  const { text, start } = around(state, pos);
  const found = await call("database.meaning", cursor(tab, text, pos - start));
  return found && { ...found, from: found.from + start, to: found.to + start };
}

/** A column in one line, or a table with all of its columns. */
export function explainName({ schema, table, column }: SqlMeaning): HTMLElement {
  const typeOf = (c: typeof table.columns[number]) => `${c.typeName}${c.nullable ? "" : " NOT NULL"}`;
  const place = schema ? `${schema}.${table.name}` : table.name;
  if (column) {
    return describe({ signature: `${column.name}  ${typeOf(column)}`, container: place + (table.comment ? `  ${table.comment}` : ""), doc: column.comment, defaultValue: column.default, deprecated: null });
  }
  const dom = describe({ signature: place, container: "", doc: table.comment, defaultValue: null, deprecated: null });
  const list = document.createElement("table");
  list.className = "sql-columns";
  for (const one of table.columns.slice(0, 40)) {
    const row = list.insertRow();
    for (const text of [one.name, typeOf(one), one.comment]) row.insertCell().textContent = text;
    row.className = one.key ? "key" : "";
  }
  if (table.columns.length > 40) list.insertRow().insertCell().textContent = "…";
  dom.append(list);
  return dom;
}

const meanings = (tab: Tab): Extension =>
  hoverTooltip(
    async (view, pos) => {
      const found = await meaningAt(tab, view.state, pos).catch(() => null);
      return found && { pos: found.from, end: found.to, above: true, create: () => ({ dom: explainName(found) }) };
    },
    { hoverTime: 450 },
  );

/** Shows the rows of the table that a name stands for, or belongs to. */
export async function goToTable(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const target = targetOf(tab.path);
  const found = await meaningAt(tab, view.state, offset);
  if (target && found) return openRows({ source: target.source, schema: found.schema, name: found.table.name });
  toast(t(useDatabase.getState().list?.sources.some((s) => s.id === target?.source && s.connection) ? "editor.nothingHere" : "sql.notConnected"));
}

// ---- the statements ------------------------------------------------------------------

class RunButton extends GutterMarker {
  constructor(
    private readonly look: string,
    private readonly count: number,
    private readonly trouble: string,
  ) {
    super();
  }

  override eq(other: RunButton): boolean {
    return other.look === this.look && other.count === this.count && other.trouble === this.trouble;
  }

  override toDOM(): Node {
    return runIcon(this.look, this.count > 1 ? "all" : "play", this.trouble || (this.count > 1 ? t("sql.runThese", { count: this.count }) : `${t("sql.run")} ${isMac ? "⌘⏎" : "Ctrl+Enter"}`));
  }
}

const buttons = (tab: Tab): Extension =>
  gutter({
    class: "cm-run-gutter",
    lineMarker(view, line) {
      const { statements, runs } = view.state.field(sqlMarks);
      const here = statementsOn(statements, line);
      const [first, last] = [here[0], here.at(-1)];
      if (!first || !last) return null;
      const ran = runs.filter((run) => run.from < last.to && first.from < run.to);
      const shown = ran.find((run) => run.look === "running") ?? ran.find((run) => run.look === "failed") ?? ran[0];
      return new RunButton(shown?.look ?? "idle", here.length, shown?.trouble ?? "");
    },
    lineMarkerChange: (update) => update.startState.field(sqlMarks) !== update.state.field(sqlMarks),
    domEventHandlers: {
      mousedown(view, line, event) {
        const here = statementsOn(view.state.field(sqlMarks).statements, line);
        if (here.length === 0 || (event as MouseEvent).button !== 0) return false;
        event.preventDefault();
        void runSql(tab, sourceIn(view.state), here).catch(report);
        return true;
      },
    },
  });

const currentLine = Decoration.line({ class: "cm-statement" });

/** Marks the lines of the statement that the cursor is in, which is the one that would be run. */
const current = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = this.mark(view);
    }

    update(update: ViewUpdate): void {
      const { docChanged, selectionSet, viewportChanged, startState, state, view } = update;
      if (docChanged || selectionSet || viewportChanged || startState.field(sqlMarks) !== state.field(sqlMarks)) this.decorations = this.mark(view);
    }

    private mark({ state, visibleRanges }: EditorView): DecorationSet {
      const { statements } = state.field(sqlMarks);
      const { main } = state.selection;
      const statement = statements.length > 1 && main.empty ? statementAt(statements, state.doc, main.head) : null;
      if (!statement) return Decoration.none;
      const builder = new RangeSetBuilder<Decoration>();
      let done = -1;
      for (const { from, to } of visibleRanges) {
        for (let at = Math.max(from, statement.from, done); at <= Math.min(to, statement.to); at = done) {
          const line = state.doc.lineAt(at);
          if (line.from >= done) builder.add(line.from, line.from, currentLine);
          done = line.to + 1;
        }
      }
      return builder.finish();
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

const place = Decoration.mark({ class: "cm-place" });

/** Open places, as the host finds them: `?`, `:name`, `#{name}` and `${name}`. In `a::int` there is none. */
const places = new MatchDecorator({
  regexp: /([:\w]?)(:[A-Za-z_]\w*|[#$]\{[^}\n]*\}|\?)/g,
  decorate(add, from, to, match, { state }) {
    const isPart = match[1] !== "" && match[2]?.startsWith(":");
    const start = from + (match[1]?.length ?? 0);
    if (!isPart && !/String|Comment|Quoted/.test(syntaxTree(state).resolveInner(start, 1).name)) add(start, to, place);
  },
});

const openPlaces = ViewPlugin.define((view) => ({
  decorations: places.createDeco(view),
  update(update: ViewUpdate) {
    const isParsed = syntaxTree(update.startState) !== syntaxTree(update.state);
    this.decorations = isParsed && !update.docChanged ? places.createDeco(update.view) : places.updateDeco(update, this.decorations);
  },
}), { decorations: (plugin) => plugin.decorations });

const wrong = Decoration.mark({ class: "cm-lintRange-error" });

/** Underlines what the database did not understand, and says what it had to say about it. */
const troubles: Extension = [
  EditorView.decorations.compute([sqlMarks], (state) => {
    const places = state.field(sqlMarks).runs.flatMap((run) => (run.wrong && run.wrong.from < run.wrong.to ? [wrong.range(run.wrong.from, run.wrong.to)] : []));
    return Decoration.set(places, true);
  }),
  hoverTooltip((view, pos) => {
    const run = view.state.field(sqlMarks).runs.find(({ wrong: at }) => at && at.from <= pos && pos <= at.to);
    if (!run?.wrong) return null;
    const dom = document.createElement("div");
    dom.className = "cm-diagnostic cm-diagnostic-error";
    dom.textContent = run.trouble;
    return { pos: run.wrong.from, end: run.wrong.to, above: true, create: () => ({ dom }) };
  }),
];

/** Keeps the statements and the colours in step with the text and its database. */
const reader = (tab: Tab): Extension =>
  ViewPlugin.define((view) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let isAlive = true;
    let kind = kindOf(tab.path);
    const read = async () => {
      const { doc } = view.state;
      kind = kindOf(tab.path);
      const text = doc.toString();
      const colours = await sqlColours(kind, hasPlaces(text));
      if (!isAlive) return;
      if (dialect.get(view.state) !== colours) view.dispatch({ effects: dialect.reconfigure(colours) });
      if (doc.length > MOST) return;
      const statements = await call("database.statements", { project: projectId(), text, kind }).catch(() => null);
      if (isAlive && statements && view.state.doc === doc) view.dispatch({ effects: setStatements.of(statements) });
    };
    const later = (delay: number) => {
      clearTimeout(timer);
      timer = setTimeout(() => void read(), delay);
    };
    const look = () => {
      if (kindOf(tab.path) !== kind) later(0);
    };
    later(0);
    void readTarget(tab.path).catch(report);
    const stops = [useSql.subscribe((now, before) => now.targets !== before.targets && look()), useDatabase.subscribe((now, before) => now.list !== before.list && look())];
    return {
      update(update) {
        if (update.docChanged) later(update.state.doc.length > LONG ? 500 : 120);
      },
      destroy() {
        isAlive = false;
        clearTimeout(timer);
        stops.forEach((stop) => stop());
      },
    };
  });

export const sqlSupport = (tab: Tab): Extension => [sqlMarks, reader(tab), buttons(tab), current, openPlaces, troubles, tab.readOnly ? [] : completion(tab), meanings(tab), links(tab, goToTable)];
