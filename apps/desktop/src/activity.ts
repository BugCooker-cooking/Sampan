// The UI follows the latest edit until the user takes over. Pausing the
// editor never stops recording or changes the focus of a running terminal.
import { useEffect, useState } from "react";
import { create } from "zustand";
import { currentReviews, isNewer, latest, nextFile, reviewed } from "./activityModel";
import type { Activity } from "./bindings/Activity";
import type { ActivityFile } from "./bindings/ActivityFile";
import type { ActivityKind } from "./bindings/ActivityKind";
import type { ActivityLocation } from "./bindings/ActivityLocation";
import type { AgentPrograms } from "./bindings/AgentPrograms";
import type { SharedLocation } from "./bindings/SharedLocation";
import { launchTerminal } from "./consoles";
import { activeTab, compare, editor, isRewriting, open, pruneReviews, saveAll } from "./editor/documents";
import { call, HostFailure } from "./host/api";
import { t } from "./i18n";
import { get, projectId, report, set, type Tab, toast, useStore } from "./state";
import { enabled } from "./tools";

interface Tracking {
  current: Activity | null;
  lastSession: number;
  following: boolean;
  pending: boolean;
  seen: Record<string, number>;
}

const initial: Tracking = { current: null, lastSession: 0, following: true, pending: false, seen: {} };
export const useActivity = create<Tracking>()(() => initial);
const tracking = useActivity.getState;
const update = useActivity.setState;

/** Only the launcher and settings need the installed CLI paths. */
export function useAgentPrograms(visible = true) {
  const [found, setFound] = useState<AgentPrograms>();
  const project = useStore((s) => s.project?.id);
  const { codex, claude } = useStore((s) => s.settings.agents.programs);
  useEffect(() => {
    setFound(undefined);
    if (!project || !visible) return;
    let live = true;
    void call("activity.clients", { project }).then((result) => {
      if (live) setFound(result);
    }, (e) => { if (live) report(e); });
    return () => { live = false; };
  }, [project, visible, codex, claude]);
  return found;
}

let navigation = 0;
export function resetActivity() {
  navigation++;
  update(initial);
}

export function receiveActivity(project: number, session: number, state: Activity | null, restore = false) {
  const { lastSession, current, seen, following } = tracking();
  if (projectId() !== project || !isNewer(lastSession, current, session, state)) return;
  const fresh = lastSession !== session;
  const reset = fresh || !state;
  const edits = !reset && (state.files.length !== current?.files.length || state.files[0]?.revision !== current?.files[0]?.revision);
  if (reset) navigation++;
  update({
    lastSession: session, current: state, following: reset ? !restore && !get().settings.agents.startPaused : following,
    seen: reset ? {} : edits ? currentReviews(seen, state.files) : seen,
  });
  if (current && (reset || edits)) {
    pruneReviews(current.session, fresh || !state ? null : new Set(state.files.map((file) => file.path)));
  }
  // A CLI may exit before either the filesystem notification or our
  // debounced jump. Its final scan still deserves the same preview.
  if (!state) return;
  const target = latest(state, fresh ? 0 : current?.revision);
  if (target && !restore && tracking().following) follow(target);
}

export async function restoreActivity(project: number) {
  const state = await call("activity.status", { project });
  if (state) receiveActivity(project, state.session, state, true);
}

export async function startActivity(kind: ActivityKind) {
  const project = projectId();
  if (!project || !enabled("activity") || tracking().pending) return;
  set({ right: "activity" });
  if (tracking().current?.running) return;
  update({ pending: true });
  try {
    await saveAll();
    if (project !== projectId()) return;
    const unsaved = get().tabs.find((tab) => tab.dirty);
    if (unsaved) return toast(t("editor.cannotClose", { name: unsaved.title }), true);
    const start = async () => {
      const state = await call("activity.start", { project, kind });
      receiveActivity(project, state.session, state);
      return state;
    };
    if (kind === "watch") await start();
    else await launchTerminal(async () => (await start()).terminal!, t(`activity.${kind}`));
  } catch (e) {
    if (e instanceof HostFailure && e.code === "notFound" && (kind === "claude" || kind === "codex")) {
      toast(t("activity.missing", { command: kind }), true);
    } else report(e);
  } finally {
    if (project === projectId()) update({ pending: false });
  }
}

export async function stopActivity(clear = false) {
  const project = projectId();
  const session = tracking().current?.session;
  if (!session || tracking().pending) return;
  navigation++;
  update({ pending: true, following: false });
  try {
    const state = await call(clear ? "activity.clear" : "activity.stop", { project, session });
    receiveActivity(project, session, state);
  } catch (e) {
    report(e);
  } finally {
    if (project === projectId()) update({ pending: false });
  }
}

export function setFollowing(following: boolean) {
  navigation++;
  update({ following });
  const { current } = tracking();
  const target = current?.running && latest(current);
  if (following && target) follow(target);
}

export function pauseForEditor() {
  if (tracking().current && tracking().following) setFollowing(false);
}

function follow(target: ActivityFile | ActivityLocation) {
  const state = tracking().current;
  if (!state) return;
  const request = ++navigation;
  const canFollow = () => {
    const { tool, dialog, right, bottom, activeTerminal } = get();
    const tab = activeTab();
    const visible = right === "activity" || (state.terminal !== null && bottom === "terminal" && activeTerminal === state.terminal);
    return request === navigation && latestVersion(state.session, target) && visible && !tool && !dialog &&
      !tab?.dirty && !tab?.trouble && !isRewriting() && !editor()?.hasFocus;
  };
  // Coalesce bursts. Recheck after loading the file and its language.
  setTimeout(() => {
    if (!canFollow()) return;
    const jump = "kind" in target
      ? review(state, target, canFollow)
      : showLocation(target, canFollow);
    void jump.catch((e: unknown) => {
      if (canFollow() && !(e instanceof HostFailure && (e.code === "gone" || e.code === "notFound"))) report(e);
    });
  }, 100);
}

function latestVersion(session: number, target: ActivityFile | ActivityLocation) {
  const { current } = tracking();
  if (!current || current.session !== session) return false;
  return "kind" in target
    ? current.files.some((file) => file.path === target.path && file.revision === target.revision)
    : current.location?.revision === target.revision;
}

export function showLocation(at: { path: string; line: number; column?: number }, wanted?: () => boolean) {
  if (!wanted) setFollowing(false);
  const column = (at.column ?? 1) - 1;
  return open({ path: at.path, libraryType: null, span: { line: at.line - 1, column, endColumn: column } },
    { calm: !!wanted, remember: !wanted, preview: !!wanted, wanted });
}

async function review(state: Activity, file: ActivityFile, wanted?: () => boolean) {
  const project = projectId();
  const { session } = state;
  const { path } = file;
  const result = await call("activity.diff", { project, session, path });
  const valid = () => project === projectId() && latestVersion(session, result.file) && (!wanted || wanted());
  if (!valid()) return;
  const { kind, revision, line } = result.file;
  await compare({
    repo: "", left: { kind: "snapshot", label: t(kind === "added" ? "diff.noFile" : "activity.before") },
    right: kind === "deleted" ? { kind: "nothing", label: t("diff.deleted") } : { kind: "snapshot", label: t("activity.after") },
    snapshot: { kind: "activity", session, revision, line },
  }, path, { texts: result, calm: !!wanted, wanted: valid });
}

export async function reviewNext(path: string, direction: -1 | 0 | 1) {
  setFollowing(false);
  const state = tracking().current;
  if (!state) return;
  const file = nextFile(state.files, path, direction);
  const request = navigation;
  if (file) await review(state, file, () => request === navigation);
}

export function markReviewed(file: ActivityFile) {
  const { seen } = tracking();
  update({ seen: { ...seen, [file.path]: reviewed(seen, file) ? 0 : file.revision } });
}

/** The agent receives no buffer contents. A location is shared only on request. */
export function shareable(tab: Tab | undefined, root?: string): tab is Tab {
  if (!tab || !root || tab.libraryType || tab.comparison || tab.table || tab.bundle || tab.trouble) return false;
  return tab.path.startsWith(root) && (/[\\/]$/.test(root) || /^[\\/]/.test(tab.path.slice(root.length)));
}

export function currentLocation(): SharedLocation | null {
  const tab = activeTab();
  const view = editor();
  const root = get().project?.root;
  if (!view || !shareable(tab, root)) return null;
  const { doc, selection } = view.state;
  const { from, to } = selection.main;
  return { path: tab.path, startLine: doc.lineAt(from).number, endLine: doc.lineAt(Math.max(from, to - 1)).number };
}

export async function shareLocation(clear = false) {
  const project = projectId();
  const session = tracking().current?.session;
  const location = clear ? null : currentLocation();
  if (!session || (!location && !clear)) return;
  const state = await call("activity.share", { project, session, location });
  receiveActivity(project, session, state);
  if (project === projectId() && !clear) set({ right: "activity" });
}
