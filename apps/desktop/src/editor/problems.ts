// Marks mistakes in the text: syntax errors while typing, compiler errors
// after a build.

import { forEachDiagnostic, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { EditorState, type Extension, type Text } from "@codemirror/state";
import { type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { Span } from "../bindings/Span";
import { call } from "../host/api";
import { t } from "../i18n";
import { hasStatements, mapperProblem, useMappers } from "../mappers";
import { get, projectId, report, set, type Tab, useStore } from "../state";
import { CONFIG, configProblems, isConfig } from "./config";
import { isJava } from "./languages";

const COMPILER = "javac";
const MAPPER = "MyBatis";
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
  private mapperTimer: ReturnType<typeof setTimeout> | undefined;
  private stopMapper?: () => void;
  private request = 0;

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
      if (this.stopMapper && now.filesVersion !== before.filesVersion) this.scheduleMapper();
    });
  }

  update(update: ViewUpdate): void {
    if (update.docChanged) this.schedule();
  }

  destroy(): void {
    this.alive = false;
    clearTimeout(this.timer);
    clearTimeout(this.mapperTimer);
    this.stopMapper?.();
    this.unsubscribe();
  }

  private schedule(): void {
    const isChecked = isJava(this.tab.path, this.tab.libraryType) || isConfig(this.tab.path);
    if (!this.tab.libraryType && !this.tab.comparison && /\.(java|xml)$/i.test(this.tab.path)) this.scheduleMapper();
    if (!isChecked || this.tab.libraryType) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.check().catch(report), CHECK_DELAY);
  }

  private scheduleMapper() {
    const { path } = this.tab;
    const { doc } = this.view.state;
    const turn = ++this.request;
    clearTimeout(this.mapperTimer);
    this.mapperTimer = setTimeout(() => {
      // Most Java files are not mappers. Defer even the small prefix check until typing pauses.
      if (doc.length > 1024 * 1024 || !hasStatements(path, doc.sliceString(0, 64 * 1024))) {
        if (!this.stopMapper) return;
        this.show(false, undefined, []);
        this.stopMapper?.();
        this.stopMapper = undefined;
        return;
      }
      this.stopMapper ??= useMappers.subscribe((now, before) => {
        if (now.version !== before.version || now.tables[path] !== before.tables[path]) this.scheduleMapper();
      });
      void call("mapper.inspect", { project: projectId(), path, libraryType: null, text: doc.toString(), offset: 0 }).then((entries) => {
        if (!this.alive || turn !== this.request || this.view.state.doc !== doc) return;
        const problems: Diagnostic[] = entries.flatMap((entry) => entry.issues.map((issue): Diagnostic => ({
          from: issue.from, to: issue.to, message: mapperProblem(issue), source: MAPPER, severity: "warning",
        })));
        this.show(false, undefined, problems);
      }, () => {}); // A project may have closed while its file was being checked.
    }, 450);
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
  private show(compiled: boolean, config?: Diagnostic[], mapper?: Diagnostic[]): void {
    if (!this.alive) return;
    const { state } = this.view;
    const fromCompiler = compiled ? compilerProblems(state, this.tab) : [];
    const fromConfig = config ?? [];
    const fromMapper = mapper ?? [];
    // Since the last check the text may have moved. The marks moved along.
    forEachDiagnostic(state, (d, from, to) => {
      if (!compiled && d.source === COMPILER) fromCompiler.push({ ...d, from, to });
      if (!config && d.source === CONFIG) fromConfig.push({ ...d, from, to });
      if (!mapper && d.source === MAPPER) fromMapper.push({ ...d, from, to });
    });
    this.view.dispatch(setDiagnostics(state, [...syntaxProblems(state, this.tab), ...fromCompiler, ...fromConfig, ...fromMapper]));
  }
}

export const problemsFor = (tab: Tab): Extension => ViewPlugin.define((view) => new Problems(view, tab));
