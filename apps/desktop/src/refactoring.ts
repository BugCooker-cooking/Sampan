// Changes to many files at once, and the way back.

import type { Text } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import type { Done } from "./bindings/Done";
import type { ExtraKind } from "./bindings/ExtraKind";
import type { RenameStart } from "./bindings/RenameStart";
import { activeTab, docOf, isRewriting, rewrite, saveAll } from "./editor/documents";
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
export async function perform(job: () => Promise<Done>, text: (done: Done) => string): Promise<Done> {
  const done = await rewrite(job);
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
  steps = steps.filter((step) => step.undo !== undo);
  try {
    await rewrite(() => call("changes.undo", { project: projectId(), undo }));
    toast(t("refactor.undone"), false, null, "refactoring");
  } catch (e) {
    if (!(e instanceof HostFailure) || (e.code !== "conflict" && e.code !== "gone")) throw e;
    toast(t("refactor.cannotUndo"), true, null, "refactoring");
  }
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
