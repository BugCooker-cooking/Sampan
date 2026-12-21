// Marks mistakes in the text: syntax errors while typing, compiler errors
// after a build.

import { forEachDiagnostic, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { EditorState, type Extension, type Text } from "@codemirror/state";
import { type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { Span } from "../bindings/Span";
import { call } from "../host/api";
import { t } from "../i18n";
import { get, report, set, type Tab, useStore } from "../state";
import { CONFIG, configProblems, isConfig } from "./config";
import { isJava } from "./languages";

const COMPILER = "javac";
const CHECK_DELAY = 250;

function range(doc: Text, span: Span): { from: number; to: number } {
  const line = doc.line(Math.min(span.line + 1, doc.lines));
  const from = Math.min(line.from + span.column, line.to);
  const to = Math.min(line.from + Math.max(span.endColumn, span.column + 1), line.to);
  return { from, to: Math.max(from, to) };
}

function compilerProblems(state: EditorState, tab: Tab): Diagnostic[] {
  return get()
    .problems.filter((p) => p.path === tab.path)
    .map((p) => ({ ...range(state.doc, p.span), severity: p.severity, message: p.message, source: COMPILER }));
}

function syntaxProblems(state: EditorState, tab: Tab): Diagnostic[] {
  return (get().syntax[tab.id] ?? []).map((issue) => ({
    ...range(state.doc, issue.span),
    severity: "error",
    message: issue.missing ? t("editor.expected", { token: issue.missing }) : t("editor.syntax"),
  }));
}

class Problems {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly unsubscribe: () => void;
  private alive = true;

  constructor(
    private readonly view: EditorView,
    private readonly tab: Tab,
  ) {
    // The view is still being put together here.
    queueMicrotask(() => this.show(true));
    this.schedule();
    this.unsubscribe = useStore.subscribe((now, before) => {
      if (now.problems !== before.problems) this.show(true);
      else if (now.syntax[tab.id] !== before.syntax[tab.id]) this.show(false);
    });
  }

  update(update: ViewUpdate): void {
    if (update.docChanged) this.schedule();
  }

  destroy(): void {
    this.alive = false;
    clearTimeout(this.timer);
    this.unsubscribe();
  }

  private schedule(): void {
    const isChecked = isJava(this.tab.path, this.tab.libraryType) || isConfig(this.tab.path);
    if (!isChecked || this.tab.libraryType) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check().catch(report), CHECK_DELAY);
  }

  private async check(): Promise<void> {
    const { doc } = this.view.state;
    if (isConfig(this.tab.path)) {
      const found = await configProblems(this.tab, doc);
      if (this.alive && this.view.state.doc === doc) this.show(false, found);
      return;
    }
    const issues = await call("java.syntax", { text: doc.toString() });
    // Meanwhile the text may have changed; another check is on its way then.
    if (this.alive && this.view.state.doc === doc && get().tabs.some((tab) => tab.id === this.tab.id)) {
      set((s) => ({ syntax: { ...s.syntax, [this.tab.id]: issues } }));
    }
  }

  /** Shows the problems, the new ones of the compiler or of a configuration file if there are. */
  private show(compiled: boolean, config?: Diagnostic[]): void {
    if (!this.alive) return;
    const { state } = this.view;
    const fromCompiler = compiled ? compilerProblems(state, this.tab) : [];
    const fromConfig = config ?? [];
    // Since the last check the text may have moved. The marks moved along.
    forEachDiagnostic(state, (d, from, to) => {
      if (!compiled && d.source === COMPILER) fromCompiler.push({ ...d, from, to });
      if (!config && d.source === CONFIG) fromConfig.push({ ...d, from, to });
    });
    this.view.dispatch(setDiagnostics(state, [...syntaxProblems(state, this.tab), ...fromCompiler, ...fromConfig]));
  }
}

export const problemsFor = (tab: Tab): Extension => ViewPlugin.define((view) => new Problems(view, tab));
