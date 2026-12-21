// The strip at the right edge of the editor: where in the file the mistakes,
// the marked names and what was searched for are, and above it how many
// mistakes there are. A click goes there.

import { getSearchQuery, searchPanelOpen } from "@codemirror/search";
import { EditorSelection, type Extension } from "@codemirror/state";
import { EditorView, type PluginValue, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { shortcut } from "../shortcuts";
import { t } from "../i18n";
import { ChevronDown, ChevronUp, CircleCheck, CircleX, TriangleAlert } from "../icons";
import { type State, type Tab, useStore } from "../state";
import { hasNewOccurrences, occurrencesOf } from "./occurrences";
import { diagnosticsOf, nextProblem } from "./tips";

/** More would only be one broad stripe. */
const MOST = 600;

/** What is drawn above the others where they meet comes last. */
const ORDER = ["use", "write", "found", "warning", "error"] as const;
type Look = (typeof ORDER)[number];

export interface Mark {
  at: number;
  look: Look;
  text?: string;
}

export interface Placed extends Mark {
  y: number;
}

/** One mark for each height, the most important one, and the important ones last. */
export function visible(marks: readonly Placed[]): Placed[] {
  const best = new Map<number, Placed>();
  for (const mark of marks) {
    const known = best.get(mark.y);
    if (!known || ORDER.indexOf(mark.look) > ORDER.indexOf(known.look)) best.set(mark.y, mark);
  }
  return [...best.values()].sort((a, b) => ORDER.indexOf(a.look) - ORDER.indexOf(b.look) || a.y - b.y);
}

const isBusy = ({ building, project }: State) => building || project?.loading === true;

class Stripe implements PluginValue {
  private readonly strip = document.createElement("div");
  private readonly badge = document.createElement("div");
  private marks: Mark[] = [];
  private drawn = "";
  private readonly unsubscribe: () => void;
  private readonly observer: ResizeObserver;

  constructor(
    private readonly view: EditorView,
    private readonly tab: Tab,
  ) {
    this.strip.className = "cm-stripe";
    this.badge.className = "cm-inspections";
    this.strip.addEventListener("mousedown", this.go);
    this.badge.addEventListener("mousedown", this.turn);
    view.dom.append(this.strip, this.badge);
    this.observer = new ResizeObserver(() => this.place());
    this.observer.observe(view.scrollDOM);
    this.unsubscribe = useStore.subscribe((now, before) => {
      if (isBusy(now) !== isBusy(before)) this.count();
    });
    this.collect();
  }

  update(update: ViewUpdate): void {
    const hasNews = update.docChanged || hasNewOccurrences(update) || update.transactions.some((tr) => tr.effects.length > 0);
    if (hasNews) this.collect();
    else if (update.geometryChanged) this.place();
  }

  destroy(): void {
    this.observer.disconnect();
    this.unsubscribe();
    this.strip.remove();
    this.badge.remove();
  }

  private collect(): void {
    const { state } = this.view;
    const marks: Mark[] = occurrencesOf(this.view).map(({ from, isWrite }) => ({ at: from, look: isWrite ? "write" : "use" }));
    const query = getSearchQuery(state);
    if (searchPanelOpen(state) && query.valid && query.search) {
      const matches = query.getCursor(state);
      for (let next = matches.next(); !next.done && marks.length < MOST; next = matches.next()) marks.push({ at: next.value.from, look: "found" });
    }
    for (const { from, severity, message } of diagnosticsOf(this.view)) {
      marks.push({ at: from, look: severity === "error" ? "error" : "warning", text: message });
    }
    this.marks = marks;
    this.place();
    this.count();
  }

  private place(): void {
    this.view.requestMeasure({
      key: this,
      read: (view) => {
        const { scrollDOM } = view;
        const { scrollHeight, clientHeight, offsetTop } = scrollDOM;
        // A text that fits has its marks beside its lines.
        const scale = scrollHeight > clientHeight ? clientHeight / scrollHeight : 1;
        const top = view.documentTop - scrollDOM.getBoundingClientRect().top + scrollDOM.scrollTop + view.defaultLineHeight / 2;
        const { length } = view.state.doc;
        const marks = this.marks.map((mark) => ({ ...mark, y: Math.round((top + view.lineBlockAt(Math.min(mark.at, length)).top) * scale) }));
        return { marks: visible(marks), offsetTop, clientHeight, bar: scrollDOM.offsetWidth - scrollDOM.clientWidth };
      },
      write: ({ marks, offsetTop, clientHeight, bar }) => {
        this.strip.style.top = `${offsetTop}px`;
        this.strip.style.height = `${clientHeight}px`;
        this.badge.style.top = `${offsetTop + 5}px`;
        this.badge.style.right = `${Math.max(bar, 10) + 5}px`;
        this.draw(marks);
      },
    });
  }

  private draw(marks: Placed[]): void {
    const drawing = marks.map(({ y, look, at }) => `${y}${look}${at}`).join();
    if (drawing === this.drawn) return;
    this.drawn = drawing;
    this.strip.replaceChildren(...marks.map(({ y, look, at, text }) => {
      const mark = document.createElement("i");
      mark.className = look;
      mark.style.top = `${y - 1}px`;
      mark.dataset.at = String(at);
      if (text) mark.title = text;
      return mark;
    }));
  }

  private count(): void {
    const all = diagnosticsOf(this.view);
    const errors = all.filter((d) => d.severity === "error").length;
    const warnings = all.length - errors;
    const busy = isBusy(useStore.getState());
    const part = (look: string, icon: string, text = "") => `<span class="${look}">${icon}${text}</span>`;
    const counts = (errors ? part("bad", CircleX.markup(14), String(errors)) : "") + (warnings ? part("warn", TriangleAlert.markup(14), String(warnings)) : "");
    const arrows = `<button type="button" data-step="-1">${ChevronUp.markup(14)}</button><button type="button" data-step="1">${ChevronDown.markup(14)}</button>`;
    const isJudged = !this.tab.libraryType && !this.tab.readOnly;
    this.badge.innerHTML = counts ? counts + arrows : isJudged ? part(busy ? "busy" : "good", CircleCheck.markup(14)) : "";
    this.badge.title = counts ? t("problems.inFile", { errors, warnings }) : t(busy ? "problems.checking" : "problems.noneInFile");
    for (const button of this.badge.querySelectorAll<HTMLElement>("[data-step]")) {
      const id = button.dataset.step === "1" ? "nextProblem" : "previousProblem";
      button.title = `${t(`actions.${id}`)} ${shortcut(id)}`;
    }
  }

  private readonly turn = (e: MouseEvent) => {
    e.preventDefault();
    const button = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-step]") : null;
    nextProblem(this.view, button?.dataset.step === "-1" ? -1 : 1, shortcut("showActions"));
  };

  private readonly go = (e: MouseEvent) => {
    const at = e.target instanceof HTMLElement ? e.target.dataset.at : undefined;
    if (at === undefined) return;
    e.preventDefault();
    const place = Math.min(Number(at), this.view.state.doc.length);
    this.view.dispatch({ selection: EditorSelection.cursor(place), effects: EditorView.scrollIntoView(place, { y: "center" }) });
    this.view.focus();
  };
}

export const stripe = (tab: Tab): Extension => ViewPlugin.define((view) => new Stripe(view, tab));
