// Changes to many files at once, and the way back.

import type { Text } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import type { Done } from "./bindings/Done";
import type { ExtraKind } from "./bindings/ExtraKind";
import type { RevisionRequest } from "./bindings/RevisionRequest";
import type { RenameStart } from "./bindings/RenameStart";
import { activeTab, docOf, isRewriting, rewrite, saveAll } from "./editor/documents";
import { isJava } from "./editor/languages";
import { call, HostFailure } from "./host/api";
import { t } from "./i18n";
import { get, projectId, report, set, type Tab, toast } from "./state";

/** What can be taken back as a whole, and how the open files looked afterwards. */
interface Step {
  undo: number;
  after: Map<string, Text>;
}

/** As many as the host remembers. */
const REMEMBERED = 20;
let steps: Step[] = [];

export const resetRefactoring = () => void (steps = []);

/** Does something to many files. The undo key takes it back as a whole. */
export async function perform(job: () => Promise<Done>, text: (done: Done) => string, onCreated?: (done: Done) => Promise<void>): Promise<Done> {
  const done = await rewrite(job);
  if (onCreated) await onCreated(done).catch(report);
  const after = new Map<string, Text>();
  for (const tab of get().tabs) {
    const doc = docOf(tab.id);
    if (doc && !tab.comparison && done.files.includes(tab.path)) after.set(tab.path, doc);
  }
  steps = [...steps, { undo: done.undo, after }].slice(-REMEMBERED);
  toast(text(done), false, { label: t("refactor.undo"), run: () => void takeBack(done.undo).catch(report) }, "refactoring");
  return done;
}

async function takeBack(undo: number): Promise<void> {
  if (isRewriting()) return;
  const forget = () => { steps = steps.filter((step) => step.undo !== undo); };
  try {
    await rewrite(() => call("changes.undo", { project: projectId(), undo }));
    forget();
    toast(t("refactor.undone"), false, null, "refactoring");
  } catch (e) {
    if (!(e instanceof HostFailure) || (e.code !== "conflict" && e.code !== "gone")) throw e;
    if (e.code === "gone") forget();
    toast(t("refactor.cannotUndo"), true, e.code === "conflict" ? { label: t("revise.retry"), run: () => void takeBack(undo).catch(report) } : null, "refactoring");
  }
}

export async function undoLastChange() {
  const last = steps.at(-1);
  if (last) await takeBack(last.undo);
  else toast(t("revise.nothing"));
}

/** For the undo key: whether the last thing that happened to this file was a refactoring. */
export function undoRefactoring(view: EditorView): boolean {
  if (isRewriting()) return true;
  const last = steps.at(-1);
  const tab = activeTab();
  if (!last || !tab || !last.after.get(tab.path)?.eq(view.state.doc)) return false;
  void takeBack(last.undo).catch(report);
  return true;
}

// ---- other names -----------------------------------------------------------

/** Asks for another name for what is at a place, next to it. */
export async function startRename(tab: Tab, view: EditorView, offset: number): Promise<void> {
  const at = view.coordsAtPos(offset);
  await renameAt(tab.path, tab.libraryType, view.state.doc.toString(), offset, at ? { x: at.left, y: at.bottom } : null);
}

export async function renameAt(path: string, libraryType: string | null, text: string, offset: number, place: { x: number; y: number } | null): Promise<void> {
  await saveAll();
  let start: RenameStart;
  try {
    start = await call("rename.start", { project: projectId(), path, libraryType, text, offset });
  } catch (e) {
    if (e instanceof HostFailure && (e.code === "inLibrary" || e.code === "noName" || e.code === "loading")) return toast(t(`rename.${e.code}`, { name: e.message }));
    throw e;
  }
  set({ dialog: { kind: "rename", start, ...(place ?? { x: innerWidth / 2 - 220, y: innerHeight / 4 }) } });
}

export async function applyRename({ id, name: old }: RenameStart, name: string, extras: ExtraKind[], places: number): Promise<void> {
  await perform(
    () => call("rename.apply", { project: projectId(), id, name, extras }),
    (done) => t("rename.done", { old, name, count: places, files: done.files.length }),
  );
}

export const startRevision = (mode: RevisionRequest["kind"]) => async (tab: Tab, view: EditorView) => {
  if (tab.readOnly || tab.libraryType || tab.comparison) return toast(t("code.readOnly"));
  if (!isJava(tab.path, null)) return toast(t("code.onlyJava"));
  await reviseAt(mode, tab.path, view.state.doc.toString(), view.state.selection.main.head);
};

export async function reviseAt(mode: RevisionRequest["kind"], path: string, text: string, offset: number) {
  const cursor = { project: projectId(), path, text, offset, libraryType: null };
  await saveAll();
  if (cursor.project !== projectId()) return;
  try {
    const target = await call("refactor.inspect", cursor);
    if (mode === "signature" && target.kind !== "method") return toast(t("revise.method"));
    if (mode === "move" && target.kind !== "type") return toast(t("revise.type"));
    if (cursor.project === projectId() && !get().dialog) set({ dialog: { kind: "revise", cursor, mode, target } });
  } catch (e) {
    if (e instanceof HostFailure && e.code === "noName") return toast(t("revise.noName"));
    throw e;
  }
}

export async function findUnused(path: string | null) {
  const project = projectId();
  if (!project) return;
  await saveAll();
  if (projectId() !== project) return;
  const locations = await call("refactor.unused", { project, path });
  if (projectId() !== project || get().dialog) return;
  if (!locations.length) return toast(t("revise.none"));
  set({ dialog: { kind: "locations", title: t("revise.results", { count: locations.length }), locations } });
}
