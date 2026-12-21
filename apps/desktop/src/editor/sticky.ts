// The class and the method one is in stay at the top of the editor when their
// first line is scrolled away. A click goes back to it.

import { syntaxTree } from "@codemirror/language";
import { EditorSelection, type Extension } from "@codemirror/state";
import { EditorView, type PluginValue, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { highlightTree } from "@lezer/highlight";
import type { OutlineItem } from "../bindings/OutlineItem";
import { enclosing, useOutlines } from "../outline";
import { get, type Tab, useStore } from "../state";
import { colours } from "./theme";

const MOST = 5;

/**
 * The lines to keep, counted from 0: those of the declarations around the first line that is not covered by them.
 * `lineAt(n)` is the line below `n` covered ones.
 */
export function stickyLines(items: readonly OutlineItem[], lineAt: (covered: number) => number): number[] {
  const lines: number[] = [];
  while (lines.length < MOST) {
    const line = lineAt(lines.length);
    // The last line of a declaration is only its brace, and takes its header along.
    const around = enclosing(items, line).filter((item) => item.span.line < line && item.lastLine > line);
    const next = around[lines.length];
    if (!next || lines.includes(next.span.line)) break;
    lines.push(next.span.line);
  }
  return lines;
}

class Sticky implements PluginValue {
  private readonly dom = document.createElement("div");
  private readonly stops: (() => void)[];
  private drawn = "";
  covered = 0;

  constructor(
    private readonly view: EditorView,
    private readonly tab: Tab,
  ) {
    this.dom.className = "cm-sticky";
    this.dom.addEventListener("mousedown", this.go);
    view.dom.append(this.dom);
    view.scrollDOM.addEventListener("scroll", this.measure, { passive: true });
    this.stops = [useOutlines.subscribe(this.measure), useStore.subscribe((now, before) => now.settings !== before.settings && this.measure())];
    this.measure();
  }

  update(update: ViewUpdate): void {
    if (update.docChanged || update.geometryChanged || syntaxTree(update.startState) !== syntaxTree(update.state)) this.measure();
  }

  destroy(): void {
    this.view.scrollDOM.removeEventListener("scroll", this.measure);
    for (const stop of this.stops) stop();
    this.dom.remove();
  }

  private readonly measure = () =>
    this.view.requestMeasure({
      key: this,
      read: (view) => {
        const { tab, items } = useOutlines.getState();
        const isWanted = get().settings.editor.stickyLines && tab === this.tab.id;
        const box = view.scrollDOM.getBoundingClientRect();
        const top = box.top - view.documentTop;
        const height = view.defaultLineHeight;
        const lineAt = (covered: number) => view.state.doc.lineAt(view.lineBlockAtHeight(Math.max(0, top + covered * height + 1)).from).number - 1;
        const { scrollLeft, offsetTop, offsetWidth, clientWidth } = view.scrollDOM;
        const left = view.contentDOM.getBoundingClientRect().left + scrollLeft - box.left;
        const numbers = view.dom.querySelector(".cm-lineNumbers")?.getBoundingClientRect().right ?? box.left;
        return { lines: isWanted && top > 0 ? stickyLines(items, lineAt) : [], height, left, numbers: numbers - box.left, shift: scrollLeft, offsetTop, bar: offsetWidth - clientWidth };
      },
      write: ({ lines, height, left, numbers, shift, offsetTop, bar }) => {
        this.covered = lines.length * height;
        this.dom.style.top = `${offsetTop}px`;
        this.dom.style.right = `${bar}px`;
        const { doc } = this.view.state;
        const texts = lines.map((line) => (line < doc.lines ? doc.line(line + 1).text : ""));
        const drawing = JSON.stringify([lines, texts, left, numbers, height]);
        for (const code of this.dom.querySelectorAll("code")) code.style.transform = `translateX(${-shift}px)`;
        if (drawing === this.drawn) return;
        this.drawn = drawing;
        this.dom.replaceChildren(...lines.filter((line) => line < doc.lines).map((line) => this.row(line, height, left, numbers, shift)));
      },
    });

  private row(line: number, height: number, left: number, numbers: number, shift: number): HTMLElement {
    const { state } = this.view;
    const { from, to, text } = state.doc.line(line + 1);
    const row = document.createElement("div");
    row.dataset.line = String(line);
    row.style.height = `${height}px`;
    row.style.lineHeight = `${height}px`;
    const number = row.appendChild(document.createElement("span"));
    number.style.width = `${numbers}px`;
    number.style.marginRight = `${left - numbers}px`;
    number.textContent = String(line + 1);
    const code = row.appendChild(document.createElement("div")).appendChild(document.createElement("code"));
    code.style.transform = `translateX(${-shift}px)`;
    let at = from;
    const add = (end: number, classes = "") => {
      if (end <= at) return;
      const part = document.createElement("span");
      part.className = classes;
      part.textContent = text.slice(at - from, end - from);
      code.append(part);
      at = end;
    };
    highlightTree(syntaxTree(state), colours, (start, end, classes) => {
      add(Math.min(start, to));
      add(Math.min(end, to), classes);
    }, from, to);
    add(to);
    return row;
  }

  private readonly go = (e: MouseEvent) => {
    e.preventDefault();
    const row = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-line]") : null;
    if (!row) return;
    const { from, text } = this.view.state.doc.line(Number(row.dataset.line) + 1);
    const at = from + text.search(/\S|$/);
    this.view.dispatch({ selection: EditorSelection.cursor(at), effects: EditorView.scrollIntoView(at, { y: "start", yMargin: this.covered + 40 }) });
    this.view.focus();
  };
}

export const sticky = (tab: Tab): Extension => {
  const plugin = ViewPlugin.define((view) => new Sticky(view, tab));
  // What is under them cannot be seen, so the cursor does not stop there.
  return [plugin, EditorView.scrollMargins.of((view) => ({ top: view.plugin(plugin)?.covered ?? 0 }))];
};
