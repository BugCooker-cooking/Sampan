// Words between the code that are not in the file: the names of parameters,
// the types of `var`, and what each line of a chain of calls returns.

import { type Extension, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import type { Hint } from "../bindings/Hint";
import type { HintKind } from "../bindings/HintKind";
import { call } from "../host/api";
import { cursorIn, get, type Tab, useStore } from "../state";

const DELAY = 450;

const setHints = StateEffect.define<readonly Hint[]>();

class Word extends WidgetType {
  constructor(
    private readonly text: string,
    private readonly kind: HintKind,
  ) {
    super();
  }

  override eq(other: Word): boolean {
    return other.text === this.text && other.kind === this.kind;
  }

  override toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = `cm-hint ${this.kind}`;
    dom.textContent = this.text;
    return dom;
  }

  override ignoreEvent(): boolean {
    return false;
  }
}

const field = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    // A refactoring can reorder arguments. Mapping an old parameter label
    // through that diff briefly assigns it to the wrong argument.
    let next = tr.isUserEvent("reload") ? Decoration.none : marks.map(tr.changes);
    for (const effect of tr.effects) {
      if (!effect.is(setHints)) continue;
      const { length } = tr.state.doc;
      next = Decoration.set(effect.value.filter((h) => h.offset <= length).map((h) =>
        // The name of a parameter belongs to what follows, a type to what is before.
        Decoration.widget({ widget: new Word(h.text, h.kind), side: h.kind === "parameter" ? -1 : 1 }).range(h.offset)), true);
    }
    return next;
  },
  provide: (self) => EditorView.decorations.from(self),
});

const isWanted = ({ kind }: Hint): boolean => {
  const { parameterHints, typeHints, chainHints } = get().settings.editor;
  return { parameter: parameterHints, type: typeHints, chain: chainHints }[kind];
};

class Follower {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private found: readonly Hint[] = [];
  private isAlive = true;
  private readonly unsubscribe: () => void;

  constructor(
    private readonly view: EditorView,
    private readonly tab: Tab,
  ) {
    this.schedule(0);
    this.unsubscribe = useStore.subscribe((now, before) => {
      if (now.settings.editor !== before.settings.editor) this.show();
      // Before the libraries are read, little is known of any type.
      else if (before.project?.loading && !now.project?.loading) this.schedule(0);
    });
  }

  update(update: ViewUpdate): void {
    if (update.docChanged) {
      this.found = [];
      this.schedule(update.transactions.some((tr) => tr.isUserEvent("reload")) ? 0 : DELAY);
    }
  }

  destroy(): void {
    this.isAlive = false;
    clearTimeout(this.timer);
    this.unsubscribe();
  }

  private schedule(delay: number): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.ask(), delay);
  }

  private async ask(): Promise<void> {
    const { doc } = this.view.state;
    const found = await call("java.hints", cursorIn(this.tab, doc.toString(), 0)).catch(() => null);
    if (!found || !this.isAlive || this.view.state.doc !== doc) return;
    this.found = found;
    this.show();
  }

  private show(): void {
    if (this.isAlive) this.view.dispatch({ effects: setHints.of(this.found.filter(isWanted)) });
  }
}

export const inlayHints = (tab: Tab): Extension => [field, ViewPlugin.define((view) => new Follower(view, tab))];
