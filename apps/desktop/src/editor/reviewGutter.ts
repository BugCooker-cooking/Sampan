import { RangeSet, StateEffect, StateField, type Extension } from "@codemirror/state";
import { GutterMarker, ViewPlugin, gutter } from "@codemirror/view";
import { reviewNext, useActivity } from "../activity";
import { call } from "../host/api";
import { t } from "../i18n";
import { get, projectId, report, type Tab, useStore } from "../state";

class ReviewMarker extends GutterMarker {
  override toDOM(): Node {
    const mark = document.createElement("span");
    mark.className = "review-mark";
    mark.title = t("review.gutter");
    return mark;
  }
}

const mark = new ReviewMarker();
const show = StateEffect.define<RangeSet<GutterMarker>>();
const marks = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(old, tr) {
    for (const effect of tr.effects) if (effect.is(show)) return effect.value;
    return tr.docChanged ? RangeSet.empty : old;
  },
});

/** The markers belong to the exact, saved file, independently of Git. Only a
 * mounted source editor asks for ranges, and only when that file changed. */
export function reviewGutter({ path, id }: Tab): Extension {
  return [marks, gutter({
    class: "cm-review-gutter",
    markers: (view) => view.state.field(marks),
    domEventHandlers: {
      mousedown(view, line) {
        let hit = false;
        view.state.field(marks).between(line.from, line.to, () => { hit = true; });
        if (hit) void reviewNext(path, 0, view.state.doc.lineAt(line.from).number).catch(report);
        return hit;
      },
    },
  }), ViewPlugin.define((view) => {
    let key: string | undefined;
    let alive = true;
    let waiting = false;
    const refresh = () => {
      waiting = false;
      if (!alive) return;
      const { current, seen } = useActivity.getState();
      const file = current?.files.find((f) => f.path === path);
      const tab = file && get().tabs.find((tab) => tab.id === id);
      const version = tab && !tab.dirty && !tab.trouble && tab.version;
      const next = file && current && version && file.kind !== "deleted" && seen[path] !== file.revision
        ? [current.session, file.revision, version].join("/") : "";
      if (key === next) return;
      key = next;
      if (view.state.field(marks).size) view.dispatch({ effects: show.of(RangeSet.empty) });
      if (!next || !file || !current || !version) return;
      const { doc } = view.state;
      void call("activity.lines", { project: projectId(), session: current.session, path, revision: file.revision, version })
        .then((hunks) => {
          if (!alive || key !== next || view.state.doc !== doc) return;
          const offsets = new Set(hunks.map((h) => doc.line(Math.min(h.after, doc.lines)).from));
          view.dispatch({ effects: show.of(RangeSet.of(Array.from(offsets, (at) => mark.range(at)))) });
        }, () => { /* The file may already have moved or been deleted. */ });
    };
    const later = () => {
      if (!waiting) queueMicrotask(refresh);
      waiting = true;
    };
    const untrack = useActivity.subscribe(later);
    const unwatch = useStore.subscribe((a, b) => {
      if (a.tabs !== b.tabs && useActivity.getState().current) later();
    });
    later();
    return { destroy() { alive = false; untrack(); unwatch(); } };
  })];
}
