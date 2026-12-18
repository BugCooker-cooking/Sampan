// The buttons next to the code that run a class or a test, and show how the
// test went the last time.

import { type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { EditorView, gutter, GutterMarker, ViewPlugin } from "@codemirror/view";
import type { RunTarget } from "../bindings/RunTarget";
import type { TestMark } from "../bindings/TestMark";
import type { TestState } from "../bindings/TestState";
import { call } from "../host/api";
import { t } from "../i18n";
import { chooseTarget, runTarget } from "../running";
import { get, type MenuItem, projectId, report, set, type Tab, toast, useStore } from "../state";
import { lastState, runTests, useTests } from "../testing";
import { bulbMarkers, clickBulb } from "./bulb";
import { isFromDisk } from "./documents";

const REFRESH_DELAY = 350;

const shapes: Record<string, string> = {
  play: '<path d="M4.5 2.8v10.4l8.5-5.2z" fill="currentColor"/>',
  all: '<path d="M2 3.2v9.6l6.6-4.8z M8.4 3.2v9.6l6.6-4.8z" fill="currentColor"/>',
  passed: '<circle cx="8" cy="8" r="6" fill="currentColor"/><path d="M5.2 8.2l2 2 3.7-4.2" fill="none" stroke="var(--editor)" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>',
  failed: '<circle cx="8" cy="8" r="6" fill="currentColor"/><path d="M8 4.7v4M8 11.2v.1" fill="none" stroke="var(--editor)" stroke-width="1.7" stroke-linecap="round"/>',
  skipped: '<circle cx="8" cy="8" r="5.3" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M4.4 11.6l7.2-7.2" stroke="currentColor" stroke-width="1.4"/>',
  running: '<circle cx="8" cy="8" r="5.3" fill="none" stroke="currentColor" stroke-width="1.6" stroke-dasharray="20 14"/>',
};

const looks: Partial<Record<TestState, string>> = { passed: "passed", failed: "failed", broken: "failed", skipped: "skipped", running: "running" };

interface Place {
  target?: RunTarget;
  test?: TestMark;
}

class RunMarker extends GutterMarker {
  private readonly key: string;

  constructor(
    readonly place: Place,
    private readonly look: string,
  ) {
    super();
    this.key = `${look} ${place.target?.mainClass} ${place.test?.className} ${place.test?.method} ${place.test?.params}`;
  }

  override eq(other: RunMarker): boolean {
    return other.key === this.key;
  }

  override toDOM(): Node {
    const icon = document.createElement("span");
    icon.className = `run-marker ${this.look}`;
    const name = this.place.test?.name ?? this.place.target?.name ?? "";
    icon.title = t("tests.runNamed", { name });
    const svg = (shape: string) => `<svg viewBox="0 0 16 16" width="16" height="16">${shapes[shape]}</svg>`;
    const idle = this.place.test && !this.place.test.method ? "all" : "play";
    // Over a result, the mouse shows what a click is for.
    icon.innerHTML = this.look === "idle" ? svg(idle) : svg(this.look) + svg(idle);
    return icon;
  }
}

/** Both are for this version of the text. */
const setTests = StateEffect.define<readonly TestMark[]>();
const refreshed = StateEffect.define<null>();

interface Buttons {
  /** Tests with the start of their line. */
  tests: readonly { at: number; mark: TestMark }[];
  markers: RangeSet<RunMarker>;
}

const buttonsOf = (tab: Tab) => {
  const build = (doc: { lines: number; line: (n: number) => { from: number } }, tests: Buttons["tests"]): Buttons => {
    const places = new Map<number, Place>();
    for (const target of get().targets) {
      if (target.path === tab.path && target.line < doc.lines) places.set(doc.line(target.line + 1).from, { target });
    }
    for (const { at, mark } of tests) places.set(at, { ...places.get(at), test: mark });
    const markers = [...places].map(([at, place]) => {
      const state = place.test && lastState(place.test.className, place.test.method);
      return new RunMarker(place, (state && looks[state]) ?? "idle").range(at);
    });
    return { tests, markers: RangeSet.of(markers, true) };
  };
  return StateField.define<Buttons>({
    create: (state) => build(state.doc, []),
    update(now, tr) {
      let next = now;
      if (tr.docChanged) next = { tests: now.tests.map(({ at, mark }) => ({ at: tr.changes.mapPos(at, 1), mark })), markers: now.markers.map(tr.changes) };
      for (const effect of tr.effects) {
        if (effect.is(refreshed)) next = build(tr.newDoc, next.tests);
        if (!effect.is(setTests)) continue;
        const { doc } = tr.state;
        next = build(doc, effect.value.filter((mark) => mark.line < doc.lines).map((mark) => ({ at: doc.line(mark.line + 1).from, mark })));
      }
      return next;
    },
    provide: (field) =>
      gutter({
        class: "cm-run-gutter",
        // The light bulb shares the place, on lines without a button.
        markers: (view) => {
          const { markers } = view.state.field(field);
          const taken = (line: number) => {
            let found = false;
            markers.between(line, line, () => void (found = true));
            return found;
          };
          return [markers, bulbMarkers(view, taken)];
        },
        domEventHandlers: {
          mousedown(view, line, event) {
            let place: Place | undefined;
            view.state.field(field).markers.between(line.from, line.from, (_from, _to, marker) => void (place = marker.place));
            if (!place) {
              if (!clickBulb(tab, view, line.from)) return false;
              event.preventDefault();
              return true;
            }
            event.preventDefault();
            const box = (event.target as Element).closest(".cm-gutterElement")?.getBoundingClientRect();
            set({ dialog: { kind: "menu", x: box?.left ?? (event as MouseEvent).clientX, y: (box?.bottom ?? (event as MouseEvent).clientY) + 2, items: runMenu(tab, place) } });
            return true;
          },
        },
      }),
  });
};

const requestOf = (tab: Tab, { className, method, params }: TestMark) => ({ path: tab.path, tests: [{ className, method, params }] });

function runMenu(tab: Tab, { test, target }: Place): MenuItem[] {
  const items: MenuItem[] = [];
  if (test) {
    const name = test.method ? `${test.name}()` : test.name;
    const go = (debug: boolean) => () => void runTests(requestOf(tab, test), debug).catch(report);
    items.push({ label: t("tests.runNamed", { name }), action: "runHere", run: go(false) }, { label: t("tests.debugNamed", { name }), action: "debugHere", run: go(true) });
  }
  if (target) {
    const go = (debug: boolean) => () => void runTarget(target, debug).catch(report);
    items.push(
      { label: t("tests.runNamed", { name: target.name }), action: test ? undefined : "runHere", separated: test !== undefined, run: go(false) },
      { label: t("tests.debugNamed", { name: target.name }), action: test ? undefined : "debugHere", run: go(true) },
      { label: t("configs.modify"), separated: true, run: () => void chooseTarget(target).then((id) => set({ dialog: { kind: "configurations", focus: id } }), report) },
    );
  }
  return items;
}

/** Runs the test around the cursor, or else the program in this file. */
export async function runHere(tab: Tab, view: EditorView, offset: number, debug: boolean): Promise<void> {
  const marks = tab.libraryType ? [] : await call("tests.marks", { project: projectId(), path: tab.path, text: view.state.doc.toString() });
  const line = view.state.doc.lineAt(offset).number - 1;
  // Those inside come after what they are in.
  const test = marks.filter((mark) => mark.from <= line && line <= mark.to).at(-1) ?? marks[0];
  if (test) return runTests(requestOf(tab, test), debug);
  const target = get().targets.find((other) => other.path === tab.path);
  if (target) return runTarget(target, debug);
  toast(t("tests.nothingHere"));
}

export function runButtons(tab: Tab): Extension {
  if (tab.libraryType || tab.comparison) return [];
  const field = buttonsOf(tab);
  const plugin = ViewPlugin.define((view) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let alive = true;
    const ask = async () => {
      const { doc } = view.state;
      const project = projectId();
      const marks = await call("tests.marks", { project, path: tab.path, text: doc.toString() }).catch(() => null);
      if (alive && marks && view.state.doc === doc) view.dispatch({ effects: setTests.of(marks) });
    };
    const later = (delay: number) => {
      clearTimeout(timer);
      timer = setTimeout(() => void ask(), delay);
    };
    later(0);
    const refresh = () => view.dispatch({ effects: refreshed.of(null) });
    const unsubscribe = [
      useStore.subscribe((now, before) => {
        if (now.targets !== before.targets) refresh();
        if (now.project !== before.project && now.project && !now.project.loading) later(0);
        if (now.settings.language !== before.settings.language) refresh();
      }),
      useTests.subscribe((now, before) => {
        if (now.last !== before.last) refresh();
      }),
    ];
    return {
      update(update) {
        if (update.docChanged) later(update.transactions.some(isFromDisk) ? 0 : REFRESH_DELAY);
      },
      destroy() {
        alive = false;
        clearTimeout(timer);
        unsubscribe.forEach((stop) => stop());
      },
    };
  });
  return [field, plugin];
}
