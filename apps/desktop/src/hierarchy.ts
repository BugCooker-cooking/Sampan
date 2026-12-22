// Who is above and below a type, and who calls whom. The panel keeps what was
// asked for last.

import type { EditorView } from "@codemirror/view";
import { create } from "zustand";
import { useActivity } from "./activity";
import { saveBeforeLaunch } from "./editor/documents";
import type { Call } from "./bindings/Call";
import type { Family } from "./bindings/Family";
import type { Impact } from "./bindings/Impact";
import type { Location } from "./bindings/Location";
import { call } from "./host/api";
import { cursorIn, get, projectId, report, set, type Tab } from "./state";

export type TypeView = "all" | "above" | "below";
export type CallView = "callers" | "callees" | "impact";

interface Hierarchy {
  shown: "types" | "calls" | "review" | null;
  family: Family | null;
  typeView: TypeView;
  /** The method the calls begin with. */
  root: Call | null;
  callView: CallView;
  impact: { revision: number; review?: string; result?: Impact | null } | null;
}

const initial: Hierarchy = { shown: null, family: null, typeView: "all", root: null, callView: "callers", impact: null };
export const useHierarchy = create<Hierarchy>()(() => initial);
export const resetHierarchy = () => useHierarchy.setState(initial);

const spotOf = ({ path, libraryType, span }: Location) => ({ project: projectId(), path, libraryType, span });

const showFamily = (family: Family) => {
  useHierarchy.setState({ shown: "types", family });
  set({ bottom: "hierarchy", focused: "hierarchy" });
};

/** ⌃H: the classes above and below the one at the cursor, or the one around it. */
export async function showTypes(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const project = projectId();
  const family = await call("java.family", cursorIn(tab, view.state.doc.toString(), offset));
  if (project === projectId()) showFamily(family);
}

/** The same for another class of the tree. */
export async function centreOn(location: Location) {
  const project = projectId();
  const family = await call("java.familyOf", spotOf(location));
  if (project === projectId()) showFamily(family);
}

/** ⌃⌥H: who calls the method at the cursor, or the one around it. */
export async function showCalls(tab: Tab, view: EditorView, offset: number, impact = false): Promise<void> {
  const project = projectId();
  const root = await call("java.callable", cursorIn(tab, view.state.doc.toString(), offset));
  if (project !== projectId()) return;
  const previous = useHierarchy.getState().callView;
  useHierarchy.setState({ shown: "calls", root, impact: null, callView: previous === "impact" ? "callers" : previous });
  set({ bottom: "hierarchy", focused: "hierarchy" });
  if (impact) selectCalls("impact");
}

/** Run the project scan only on request, never when a panel remounts. */
export function selectCalls(callView: CallView, refresh = false) {
  const { root, impact } = useHierarchy.getState();
  useHierarchy.setState({ callView });
  if (callView !== "impact" || !root || (impact && !refresh)) return;
  const request = { revision: get().project?.revision ?? 0 };
  useHierarchy.setState({ impact: request });
  void call("java.impact", { ...spotOf(root.location), title: root.location.title }).then((result) => {
    if (useHierarchy.getState().impact === request) useHierarchy.setState({ impact: { ...request, result } });
  }, (e) => {
    if (useHierarchy.getState().impact !== request) return;
    useHierarchy.setState({ impact: { ...request, result: null } });
    report(e);
  });
}

export function reviewVersion() {
  const state = useActivity.getState().current;
  return state && [state.session, ...state.files.map((f) => f.revision)].join("/");
}

export async function showReviewImpact() {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  const state = useActivity.getState().current;
  if (!state) return;
  const request = { revision: get().project?.revision ?? 0, review: reviewVersion()! };
  useHierarchy.setState({ shown: "review", impact: request });
  set({ bottom: "hierarchy", focused: "hierarchy" });
  try {
    const result = await call("activity.impact", { project, session: state.session, revision: state.revision });
    if (useHierarchy.getState().impact === request) useHierarchy.setState({ impact: { ...request, result } });
  } catch (e) {
    if (useHierarchy.getState().impact !== request) return;
    useHierarchy.setState({ impact: { ...request, result: null } });
    report(e);
  }
}

export const callsOf = (location: Location, view: CallView): Promise<Call[]> =>
  call(view === "callers" ? "java.callers" : "java.callees", spotOf(location));
