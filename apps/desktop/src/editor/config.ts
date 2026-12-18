// What the editor can do with Spring Boot's configuration files: keys and
// values to choose from, what a key means, and where it is read.

import { autocompletion, type Completion, type CompletionContext, type CompletionResult, pickedCompletion, startCompletion } from "@codemirror/autocomplete";
import type { Diagnostic } from "@codemirror/lint";
import type { Extension, Text } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import type { ConfigItem } from "../bindings/ConfigItem";
import type { ConfigProblem } from "../bindings/ConfigProblem";
import { call } from "../host/api";
import { type Key, t } from "../i18n";
import { projectId, type Tab } from "../state";
import { describe, documentation, links } from "./java";

/** The files Spring Boot reads its configuration from. */
export function isConfig(path: string): boolean {
  const name = path.split(/[\\/]/).pop() ?? "";
  return /^(application|bootstrap)(-.*)?\.(ya?ml|properties)$/.test(name);
}

const at = (tab: Tab, text: string, offset: number) => ({ project: projectId(), path: tab.path, libraryType: null, text, offset });

// ---- completion ------------------------------------------------------------

interface Option extends Completion {
  item: ConfigItem;
}

/** Puts a key or a value in. A key may belong into keys further up or down. */
function accept(item: ConfigItem, asked: number) {
  return (view: EditorView, completion: Completion, from: number, to: number) => {
    const { state } = view;
    const line = state.doc.lineAt(from);
    // The rest of a word after the cursor is replaced too.
    const end = to + (/^[\w.-]*/.exec(state.sliceDoc(to, line.to))?.[0].length ?? 0);
    const annotations = pickedCompletion.of(completion);
    if (!item.elsewhere) {
      view.dispatch({ changes: { from, to: end, insert: item.insert }, selection: { anchor: from + item.cursor }, annotations, userEvent: "input.complete" });
    } else {
      // Since the question, what was typed may have grown.
      const where = item.elsewhere.at > from ? item.elsewhere.at + (to - asked) : item.elsewhere.at;
      // The line it was typed on goes, unless there is more on it. The last
      // line stays, empty, so that the file still ends with a line break.
      const rest = state.sliceDoc(line.from, from) + state.sliceDoc(end, line.to);
      const removed =
        rest.trim() !== "" ? { from, to: end }
        : line.number < state.doc.lines ? { from: line.from, to: line.to + 1 }
        : { from: line.from, to: line.to };
      const changes = state.changes([removed, { from: where, insert: item.elsewhere.text }]);
      view.dispatch({ changes, selection: { anchor: changes.mapPos(where, -1) + item.cursor }, annotations, userEvent: "input.complete", scrollIntoView: true });
    }
    if (item.hasValues) setTimeout(() => startCompletion(view), 0);
  };
}

function info(item: ConfigItem): HTMLElement | null {
  if (!item.description && item.defaultValue === null && item.deprecated === null) return null;
  const signature = item.detail ? `${item.label}: ${item.detail}` : item.label;
  return describe({ signature, container: "", doc: item.description, defaultValue: item.defaultValue, deprecated: item.deprecated });
}

async function complete(tab: Tab, context: CompletionContext): Promise<CompletionResult | null> {
  const word = context.matchBefore(/[\w.[\]-]*/);
  const before = context.state.sliceDoc(context.state.doc.lineAt(context.pos).from, context.pos);
  const asked = context.explicit || (word !== null && word.from < word.to) || /[:=]\s*$|^\s*-\s+$/.test(before);
  if (!asked) return null;
  const text = context.state.doc.toString();
  const result = await call("config.complete", at(tab, text, context.pos)).catch(() => null);
  if (!result || context.aborted || result.items.length === 0) return null;
  const options: Option[] = result.items.map((item) => ({
    label: item.label,
    detail: item.detail,
    info: () => info(item),
    // As in IDEA, what should not be used any more comes last.
    section: item.deprecated === null ? undefined : deprecated(),
    apply: accept(item, context.pos),
    item,
  }));
  return { from: result.from, options, validFor: /^[\w.[\]-]*$/ };
}

const deprecated = () => ({ name: t("config.deprecated"), rank: 1 });

const completion = (tab: Tab): Extension =>
  autocompletion({
    override: [(context) => complete(tab, context)],
    icons: false,
    activateOnTypingDelay: 60,
    maxRenderedOptions: 80,
    optionClass: (option) => ((option as Option).item.deprecated === null ? "" : "cm-deprecated"),
    addToOptions: [
      {
        position: 10,
        render: (option) => {
          const { kind } = (option as Option).item;
          const badge = document.createElement("span");
          badge.className = `badge badge-${kind === "key" ? "property" : "value"}`;
          badge.textContent = kind === "key" ? "k" : "=";
          return badge;
        },
      },
    ],
  });

// ---- problems --------------------------------------------------------------

const messages: Record<ConfigProblem["kind"], [Key, Key?]> = {
  duplicate: ["config.duplicate"],
  unknown: ["config.unknown"],
  deprecated: ["config.isDeprecated", "config.isDeprecatedFor"],
  removed: ["config.removed", "config.removedFor"],
  notBoolean: ["config.notBoolean"],
  notNumber: ["config.notNumber"],
  notOneOf: ["config.notOneOf"],
};

/** Where the problems of configuration files come from, as the tooltip says. */
export const CONFIG = "Spring Boot";

export async function configProblems(tab: Tab, doc: Text): Promise<Diagnostic[]> {
  const problems = await call("config.problems", at(tab, doc.toString(), 0));
  return problems.map((p) => {
    const line = doc.line(Math.min(p.span.line + 1, doc.lines));
    const from = Math.min(line.from + p.span.column, line.to);
    const to = Math.min(line.from + Math.max(p.span.endColumn, p.span.column + 1), line.to);
    const [plain, withDetail] = messages[p.kind];
    const message = t(p.detail && withDetail ? withDetail : plain, { name: p.name, detail: p.detail });
    const isOld = p.kind === "deprecated" || p.kind === "removed";
    return { from, to: Math.max(from, to), severity: p.isError ? "error" : "warning", message, source: CONFIG, markClass: isOld ? "cm-deprecated" : undefined };
  });
}

export const configSupport = (tab: Tab): Extension => [tab.readOnly ? [] : completion(tab), documentation(tab), links(tab)];
