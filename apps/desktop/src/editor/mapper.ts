// What the editor can do with the SQL of MyBatis, in mapper files and in
// annotations: its colours, what can come next, and what a name stands for.

import { clearSnippet, type CompletionContext, type CompletionResult, type CompletionSource, nextSnippetField, prevSnippetField, snippetKeymap, startCompletion } from "@codemirror/autocomplete";
import { syntaxTree } from "@codemirror/language";
import { EditorState, type Extension, Prec, RangeSet, StateEffect, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, hoverTooltip, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { call } from "../host/api";
import { extensionOf } from "../host/platform";
import { hasStatements, readMapper, tablesOf, useMappers } from "../mappers";
import { projectId, type Tab } from "../state";
import { sqlParser } from "./dialects";
import { coloursIn, type SqlParser } from "./embedded";
import { documentation, links } from "./java";
import { explainName, sqlSource } from "./sql";
import type { Sign } from "../signs";
import { type Suggested, suggestions } from "./suggest";
import { colours } from "./theme";

/** Its first tag comes after some comments at most. */
const START = 8000;
const isMapper = (doc: Text) => hasStatements(".xml", doc.sliceString(0, START));

const at = (tab: Tab, state: EditorState, offset: number) => ({ project: projectId(), path: tab.path, libraryType: null, text: state.doc.toString(), offset });

// ---- completion ----------------------------------------------------------------

/** What can come next in a statement, or in an attribute. */
export const statementSource = (tab: Tab): CompletionSource => sqlSource(({ state, pos }) => call("mapper.complete", at(tab, state, pos)), /[\p{L}\p{N}_$.'"`[{]/u);

let tags: Promise<{ ofMappers: CompletionSource; ofOthers: CompletionSource }> | undefined;

const loadTags = () => (tags ??= Promise.all([import("@codemirror/lang-xml"), import("./mapperTags")]).then(([{ completeFromSchema }, { mapperAttributes, mapperElements }]) => ({
  ofMappers: completeFromSchema(mapperElements, mapperAttributes), ofOthers: completeFromSchema([], []),
})));

const signs: Record<string, Sign> = { type: "snippet", property: "property" };

/** The attributes that a tag has already. */
function attributesAt(state: EditorState, pos: number): Set<string> {
  let node: ReturnType<typeof syntaxTree>["topNode"] | null = syntaxTree(state).resolveInner(pos, -1);
  while (node && !/Tag$/.test(node.name)) node = node.parent;
  const names = node?.getChildren("Attribute").map((attribute) => attribute.getChild("AttributeName")) ?? [];
  return new Set(names.flatMap((name) => (name && (pos < name.from || name.to < pos) ? [state.sliceDoc(name.from, name.to)] : [])));
}

/** Tags and attributes, and the values that are always the same. */
async function completeTags(context: CompletionContext): Promise<CompletionResult | null> {
  const { state, pos } = context;
  const { ofMappers, ofOthers } = await loadTags();
  const result = await (isMapper(state.doc) ? ofMappers : ofOthers)(context);
  // In the middle of a word, nobody wants to begin a tag.
  if (!result || (result.from === pos && /[\p{L}\p{N}_$.{"'`]$/u.test(state.sliceDoc(pos - 1, pos)))) return null;
  const known = result.options[0]?.type === "property" ? attributesAt(state, pos) : null;
  const options = result.options.filter((option) => !known?.has(option.label)).map((option): Suggested => ({ ...option, sign: signs[option.type ?? ""] ?? "value" }));
  return { ...result, options };
}

// ---- what a name stands for -------------------------------------------------------

const meanings = (tab: Tab): Extension =>
  hoverTooltip(
    async (view, pos) => {
      if (!tablesOf(tab.path)) return null;
      const found = await call("mapper.meaning", at(tab, view.state, pos)).catch(() => null);
      return found && { pos: found.from, end: found.to, above: true, create: () => ({ dom: explainName(found) }) };
    },
    { hoverTime: 450 },
  );

// ---- colours ----------------------------------------------------------------------

const isLoaded = StateEffect.define<SqlParser>();
const looks = new Map<string, Decoration>();

function markOf(look: string): Decoration {
  const known = looks.get(look) ?? Decoration.mark({ class: look });
  looks.set(look, known);
  return known;
}

/** Gives the SQL its colours, and finds out where its tables are known from. */
const reader = (tab: Tab): Extension => {
  const isJava = extensionOf(tab.path) === "java";
  const has = (doc: Text) => (isJava ? hasStatements(tab.path, doc.toString()) : isMapper(doc));
  const plugin = ViewPlugin.fromClass(
    class {
      marks: DecorationSet = Decoration.none;
      private parser: SqlParser | null = null;
      private kind: string | null = null;
      private hasSql: boolean;
      private isAlive = true;
      private readonly stop: () => void;

      constructor(private readonly view: EditorView) {
        this.hasSql = has(view.state.doc);
        this.stop = useMappers.subscribe((now, before) => {
          if (now.tables[tab.path] !== before.tables[tab.path]) this.load();
        });
        if (this.hasSql) this.begin();
      }

      private begin(): void {
        this.load();
        void readMapper(tab).catch(() => {});
      }

      /** Each database has words of its own. */
      private load(): void {
        const kind = tablesOf(tab.path)?.kind ?? "other";
        if (kind === this.kind || !this.hasSql) return;
        this.kind = kind;
        void sqlParser(kind).then((parser) => {
          if (this.isAlive && this.kind === kind) this.view.dispatch({ effects: isLoaded.of(parser) });
        });
      }

      update({ docChanged, viewportChanged, state, startState, transactions }: ViewUpdate): void {
        const loaded = transactions.flatMap((tr) => tr.effects).findLast((effect) => effect.is(isLoaded));
        if (loaded) this.parser = loaded.value as SqlParser;
        if (docChanged && has(state.doc) !== this.hasSql) {
          this.hasSql = !this.hasSql;
          if (this.hasSql) setTimeout(() => this.isAlive && this.begin());
        }
        if (docChanged || viewportChanged || loaded || syntaxTree(startState) !== syntaxTree(state)) this.marks = this.colour();
      }

      private colour(): DecorationSet {
        const { parser, hasSql, view } = this;
        if (!parser || !hasSql) return Decoration.none;
        return RangeSet.of(coloursIn(view.state, isJava, view.visibleRanges, parser, colours).map(({ from, to, look }) => markOf(look).range(from, to)));
      }

      destroy(): void {
        this.isAlive = false;
        this.stop();
      }
    },
    // Inside of the colours of the language around it, so that these count.
    { provide: (plugin) => Prec.highest(EditorView.decorations.of((view) => view.plugin(plugin)?.marks ?? Decoration.none)) },
  );
  return plugin;
};

/** Tab goes on to the next place to fill in, and shows what fits there. */
const places = snippetKeymap.of([
  { key: "Tab", run: (view) => nextSnippetField(view) && (startCompletion(view), true), shift: prevSnippetField },
  { key: "Escape", run: clearSnippet },
]);

const brackets = EditorState.languageData.of(() => [{ closeBrackets: { before: ")]}:;><'\"%" } }]);

/** The SQL in the annotations of an interface. */
export const annotationSupport = (tab: Tab): Extension => (tab.libraryType || tab.comparison ? [] : [reader(tab), meanings(tab)]);

/** Mapper files have SQL in them, and lead to the Java code they belong to. */
export const xmlSupport = (tab: Tab): Extension => {
  const statements = statementSource(tab);
  return [
    links(tab), brackets, places,
    tab.readOnly ? [] : suggestions([(context) => (isMapper(context.state.doc) ? statements(context) : null), completeTags]),
    tab.libraryType || tab.comparison ? [] : [reader(tab), meanings(tab), documentation(tab)],
  ];
};
