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
import type { AgentSettings } from "./bindings/AgentSettings";
import type { SharedLocation } from "./bindings/SharedLocation";
import { compactMode, useCompanion } from "./companion";
import { launchTerminal } from "./consoles";
import { activeTab, compare, editor, isRewriting, open, pruneReviews, saveBeforeLaunch } from "./editor/documents";
import { call, HostFailure } from "./host/api";
import { t } from "./i18n";
import { get, projectId, report, set, type Tab, toast, useStore } from "./state";
import { enabled } from "./tools";
import { writeNote } from "./waiting/note";

interface Tracking {
  current: Activity | null;
  lastSession: number;
  following: boolean;
  pending: boolean;
  /** A launch choice for this open project. Never changes a CLI config file. */
  projectEdits: boolean;
  seen: Record<string, number>;
}

const initial: Tracking = { current: null, lastSession: 0, following: true, pending: false, projectEdits: true, seen: {} };
export const useActivity = create<Tracking>()(() => initial);
const tracking = useActivity.getState;
const update = useActivity.setState;

// The path lookup and the launcher both read the settings on the host.
// Publish an immediate edit, but serialize writes and never inspect the old
// executable while the new path is still on its way to the host.
type AgentSave = { agents: AgentSettings; ok: boolean };
let savingAgents: Promise<AgentSave> | undefined;

export function changeAgents(edit: (current: AgentSettings) => AgentSettings) {
  const previous = savingAgents ?? Promise.resolve({ agents: get().settings.agents, ok: true });
  const save = previous.then(async ({ agents }) => {
    try {
      const saved = await call("settings.agents", { agents: edit(agents) });
      return { agents: saved.agents, ok: true };
    } catch (e) {
      report(e);
      return { agents, ok: false };
    }
  });
  savingAgents = save;
  set(({ settings }) => ({ settings: { ...settings, agents: edit(settings.agents) } }));
  void save.then(({ agents }) => {
    if (savingAgents !== save) return;
    savingAgents = undefined;
    set(({ settings }) => ({ settings: { ...settings, agents } }));
  });
}

async function settledAgents() {
  let ok = true;
  while (savingAgents) {
    if (!(await savingAgents).ok) ok = false;
  }
  return ok;
}

/** Only the launcher and settings need the installed CLI paths. */
export function useAgentPrograms(visible = true) {
  const [found, setFound] = useState<AgentPrograms>();
  const project = useStore((s) => s.project?.id);
  const { codex, claude } = useStore((s) => s.settings.agents.programs);
  useEffect(() => {
    setFound(undefined);
    if (!project || !visible) return;
    let live = true;
    const check = async () => {
      if (savingAgents) await settledAgents();
      if (!live) return;
      const result = await call("activity.clients", { project });
      if (live) setFound(result);
    };
    void check().catch((e) => { if (live) report(e); });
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
    seen: reset ? Object.fromEntries((state?.files ?? []).filter((f) => f.reviewed).map((f) => [f.path, f.revision]))
      : edits ? currentReviews(seen, state.files) : seen,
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

/** `prompt` is the first message for the agent. If it cannot be handed over it is kept as a note. */
export async function startActivity(kind: ActivityKind, prompt = "") {
  const project = projectId();
  if (!project || !enabled("activity") || tracking().pending) return;
  const projectEdits = kind === "codex" || kind === "claude" ? tracking().projectEdits : undefined;
  set({ right: "activity" });
  if (tracking().current?.running) return;
  update({ pending: true });
  try {
    if (projectEdits !== undefined && savingAgents && !await settledAgents()) return;
    if (!await saveBeforeLaunch(project)) return;
    const start = async () => {
      const state = await call("activity.start", { project, kind, projectEdits, prompt: prompt || undefined });
      if (prompt && !state.prompted) {
        writeNote(get().project?.root ?? "", prompt);
        toast(t("start.notHanded", { agent: t(`activity.${kind}`) }));
      }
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
    // A companion can display the shell while the editor is hidden. Keep
    // recording, but never replace that editor's preview in the background.
    if (compactMode(useCompanion.getState().mode)) return false;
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

async function review(state: Activity, file: ActivityFile, wanted?: () => boolean, requestedLine?: number) {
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
    snapshot: { kind: "activity", session, revision, line: requestedLine ?? line },
  }, path, { texts: result, calm: !!wanted, wanted: valid });
}

export async function reviewNext(path: string, direction: -1 | 0 | 1, line?: number) {
  setFollowing(false);
  const state = tracking().current;
  if (!state) return;
  const file = nextFile(state.files, path, direction);
  const request = navigation;
  if (file) await review(state, file, () => request === navigation, line);
}

export function markReviewed(file: ActivityFile) {
  const { seen, current } = tracking();
  if (!current) return;
  const mark = !reviewed(seen, file);
  update({ seen: { ...seen, [file.path]: mark ? file.revision : 0 } });
  void call("activity.reviewed", { project: projectId(), session: current.session, path: file.path, revision: file.revision, reviewed: mark })
    .catch((e) => { if (!(e instanceof HostFailure && e.code === "gone")) report(e); });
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
