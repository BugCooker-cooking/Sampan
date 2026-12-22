// The buttons next to the code that run a class or a test, and show how the
// test went the last time.

import { type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { EditorView, gutter, GutterMarker, ViewPlugin } from "@codemirror/view";
import type { RunMarkers } from "../bindings/RunMarkers";
import type { SpringMark } from "../bindings/SpringMark";
import { openSpring } from "../spring";
import type { RunTarget } from "../bindings/RunTarget";
import type { TestMark } from "../bindings/TestMark";
import type { TestState } from "../bindings/TestState";
import { call } from "../host/api";
import { t } from "../i18n";
import { CircleCheck, CircleSlash, CircleX, Globe, type Icon, Play, PlayAll, Spinner } from "../icons";
import { fileTarget, runFile } from "../runChoices";
import { chooseTarget, runTarget } from "../running";
import { changeTab, get, type MenuItem, projectId, report, set, type Tab, toast, useStore } from "../state";
import { lastState, runTests, useTests } from "../testing";
import { bulbMarkers, clickBulb } from "./bulb";
import { isFromDisk } from "./documents";

const REFRESH_DELAY = 350;

const shapes: Record<string, Icon> = { play: Play, all: PlayAll, passed: CircleCheck, failed: CircleX, skipped: CircleSlash, running: Spinner };

/** The icon of a button that runs something. Over a result, the mouse shows what a click is for. */
export function runIcon(look: string, idle: "play" | "all", title: string): HTMLElement {
  const icon = document.createElement("span");
  icon.className = `run-marker ${look}`;
  icon.title = title;
  const svg = (shape: string) => shapes[shape]?.markup() ?? "";
  icon.innerHTML = look === "idle" ? svg(idle) : svg(look) + svg(idle);
  return icon;
}

const looks: Partial<Record<TestState, string>> = { passed: "passed", failed: "failed", broken: "failed", skipped: "skipped", running: "running" };

interface Place {
  target?: RunTarget;
  test?: TestMark;
  routes?: SpringMark[];
}

class RunMarker extends GutterMarker {
  private readonly key: string;

  constructor(
    readonly place: Place,
    private readonly look: string,
  ) {
    super();
    this.key = `${look} ${place.target?.mainClass} ${place.test?.className} ${place.test?.method} ${place.test?.params} ${place.routes?.map((r) => r.method + r.url).join(" ")}`;
  }

  override eq(other: RunMarker): boolean {
    return other.key === this.key;
  }

  override toDOM(): Node {
    if (this.place.routes) {
      const marker = document.createElement("span");
      marker.className = "spring-marker tone-blue";
      marker.title = t("spring.here") + " · " + this.place.routes.map((r) => r.method + " " + r.url).join(", ");
      marker.innerHTML = Globe.markup();
      return marker;
    }
    const name = this.place.test?.name ?? this.place.target?.name ?? "";
    return runIcon(this.look, this.place.test && !this.place.test.method ? "all" : "play", t("tests.runNamed", { name }));
  }
}

/** Both are for this version of the text. */
const setMarkers = StateEffect.define<RunMarkers>();
const refreshed = StateEffect.define<null>();

const buttonsOf = (tab: Tab) => {
  const marker = (at: number, place: Place) => {
    const state = place.test && lastState(place.test.className, place.test.method);
    return new RunMarker(place, (state && looks[state]) ?? "idle").range(at);
  };
  return StateField.define<RangeSet<RunMarker>>({
    create: () => RangeSet.empty,
    update(now, tr) {
      let next = now.map(tr.changes);
      for (const effect of tr.effects) {
        if (!effect.is(setMarkers) && !effect.is(refreshed)) continue;
        const places = new Map<number, Place>();
        if (effect.is(setMarkers)) {
          const add = (line: number, place: Place) => {
            if (line >= tr.newDoc.lines) return;
            const at = tr.newDoc.line(line + 1).from;
            places.set(at, { ...places.get(at), ...place });
          };
          for (const target of effect.value.targets) add(target.line, { target });
          for (const test of effect.value.tests) add(test.line, { test });
          for (const route of effect.value.routes ?? []) {
            if (route.line >= tr.newDoc.lines) continue;
            const line = tr.newDoc.line(route.line + 1).from;
            const place = places.get(line);
            if (!place) places.set(line, { routes: [route] });
            else place.routes?.push(route);
          }
        } else {
          next.between(0, tr.newDoc.length, (at, _end, m) => void places.set(at, m.place));
        }
        next = RangeSet.of([...places].map(([at, place]) => marker(at, place)), true);
      }
      return next;
    },
    provide: (field) =>
      gutter({
        class: "cm-run-gutter",
        // The light bulb shares the place, on lines without a button.
        markers: (view) => {
          const markers = view.state.field(field);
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
            view.state.field(field).between(line.from, line.from, (_from, _to, marker) => void (place = marker.place));
            if (!place) {
              if (!clickBulb(tab, view, line.from)) return false;
              event.preventDefault();
              return true;
            }
            event.preventDefault();
            const box = (event.target as Element).closest(".cm-gutterElement")?.getBoundingClientRect();
            const items = place.routes?.map((r) => {
              const label = r.method + " " + r.url;
              return { label, run: () => openSpring({ path: tab.path, page: "routes", line: view.state.doc.lineAt(line.from).number - 1, route: label }) };
            });
            if (items?.length === 1) {
              items[0]!.run();
              return true;
            }
            set({ dialog: { kind: "menu", x: box?.left ?? (event as MouseEvent).clientX, y: (box?.bottom ?? (event as MouseEvent).clientY) + 2, items: items ?? runMenu(tab, place) } });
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
      { label: t("configs.modify"), separated: true, run: () => void chooseTarget(target).then((id) => { if (id) set({ dialog: { kind: "configurations", focus: id } }); }, report) },
    );
  }
  return items;
}

/** Runs the test around the cursor, or else the program in this file. */
export async function runHere(tab: Tab, view: EditorView, offset: number, debug: boolean): Promise<void> {
  if (runFile(get())?.id !== tab.id) return;
  const { doc } = view.state;
  const project = projectId();
  const { tests: marks, targets } = await call("run.markers", { project, path: tab.path, text: doc.toString() });
  if (project !== projectId() || view.state.doc !== doc || runFile(get())?.id !== tab.id) return;
  const line = doc.lineAt(offset).number - 1;
  const target = fileTarget(targets, tab.path, line);
  if (target?.line === line) return runTarget(target, debug);
  // Those inside come after what they are in.
  const test = marks.filter((mark) => mark.from <= line && line <= mark.to).at(-1) ?? marks[0];
  if (test) return runTests(requestOf(tab, test), debug);
  if (target) return runTarget(target, debug);
  toast(t("tests.nothingHere"));
}

export function runButtons(tab: Tab): Extension {
  if (tab.libraryType || tab.comparison) return [];
  const field = buttonsOf(tab);
  const plugin = ViewPlugin.define((view) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let request = 0;
    const ask = async (id: number) => {
      const { doc } = view.state;
      const project = projectId();
      const marks = await call("run.markers", { project, path: tab.path, text: doc.toString() }).catch(() => null);
      if (id !== request || !marks || view.state.doc !== doc || project !== projectId()) return;
      const current = get().tabs.find((other) => other.id === tab.id);
      if (current && JSON.stringify(current.runTargets ?? []) !== JSON.stringify(marks.targets)) {
        changeTab(tab.id, { runTargets: marks.targets });
      }
      view.dispatch({ effects: setMarkers.of(marks) });
    };
    const later = (delay: number) => {
      clearTimeout(timer);
      const id = ++request;
      timer = setTimeout(() => void ask(id), delay);
    };
    later(0);
    const refresh = () => view.dispatch({ effects: refreshed.of(null) });
    const unsubscribe = [
      useStore.subscribe((now, before) => {
        if (now.project !== before.project && now.project && !now.project.loading) later(0);
        if (now.settings.language !== before.settings.language) refresh();
        if (now.settings.disabledPlugins.includes("spring") !== before.settings.disabledPlugins.includes("spring")) later(0);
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
        request++;
        clearTimeout(timer);
        unsubscribe.forEach((stop) => stop());
      },
    };
  });
  return [field, plugin];
}
