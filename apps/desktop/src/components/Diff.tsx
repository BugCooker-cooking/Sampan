// Two versions of a file next to each other. The right one can be edited if it
// is the file itself.

import { useEffect, useRef, useState } from "react";
import { type Chunk, getChunks, MergeView, unifiedMergeView } from "@codemirror/merge";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { ArrowDown, ArrowUp, ChevronLeft, ChevronRight, FoldVertical, SquarePen } from "lucide-react";
import { nextDifference } from "../editor/changes";
import { keepTab, kept, lend, open } from "../editor/documents";
import { extensionsFor, readingExtensions, withHistoryOf } from "../editor/setup";
import { showNextChange, useGit } from "../git";
import { call } from "../host/api";
import { useT } from "../i18n";
import { projectId, report, type Tab } from "../state";
import { IconButton, useFlag } from "./common";
import { Segments } from "./Modal";

const collapseUnchanged = { margin: 3, minSize: 6 };
/** Enough to find small differences in long files, and still quick. */
const diffConfig = { scanLimit: 800, timeout: 400 };

function arrow(label: string): HTMLElement {
  const button = document.createElement("button");
  button.className = "take-over";
  button.title = label;
  button.setAttribute("aria-label", label);
  button.textContent = "»";
  return button;
}

/** The text on the left side. `undefined` while it is being read, `null` if it cannot be shown. */
function useLeft(tab: Tab): string | null | undefined {
  const comparison = tab.comparison;
  const left = comparison?.left;
  const repo = comparison?.repo ?? "";
  // What was committed last changes with every commit.
  const head = useGit((s) => (left?.kind === "revision" && !/^[0-9a-f]{40}/.test(left.at) ? s.state?.repositories.find((r) => r.root === repo)?.status.commit : null));
  const [text, setText] = useState<string | null | undefined>(undefined);
  useEffect(() => {
    if (left?.kind !== "revision") return setText("");
    let current = true;
    call("git.text", { project: projectId(), repo, at: left.at, path: left.path }).then((found) => current && setText(found.missing ? "" : found.text), report);
    return () => void (current = false);
  }, [tab.id, head]);
  return text;
}

export function Diff({ tab }: { tab: Tab }) {
  const t = useT();
  const box = useRef<HTMLDivElement>(null);
  const [split, setSplit] = useFlag("diff.split", true);
  const [whole, setWhole] = useFlag("diff.whole", false);
  const [count, setCount] = useState(0);
  const left = useLeft(tab);
  const known = kept(tab.id);
  const isUnreadable = left === null || known?.unreadable === true;
  const isFile = tab.comparison?.right.kind === "file";
  const isEditable = isFile && !tab.readOnly;

  useEffect(() => {
    const now = kept(tab.id);
    const parent = box.current;
    if (left === undefined || left === null || !now || now.unreadable || !parent) return;
    const { state, language } = now;
    const text = state.doc.toString();
    const follow = EditorView.updateListener.of((update) => {
      const chunks = getChunks(update.state)?.chunks;
      if (chunks && chunks !== getChunks(update.startState)?.chunks) setCount(chunks.length);
    });
    const right = { doc: state.doc, selection: state.selection, extensions: [extensionsFor(tab, text, language), withHistoryOf(state), follow] };
    const collapse = whole ? undefined : collapseUnchanged;
    let chunks: readonly Chunk[];
    let destroy: () => void;
    let view: EditorView;
    if (split) {
      const merge = new MergeView({
        a: { doc: left, extensions: readingExtensions(left, language) }, b: right, parent, gutter: true, collapseUnchanged: collapse, diffConfig,
        ...(isEditable && { revertControls: "a-to-b" as const, renderRevertControl: () => arrow(t("diff.takeOver")) }),
      });
      ({ b: view, chunks } = merge);
      destroy = () => merge.destroy();
    } else {
      const unified = unifiedMergeView({ original: left, mergeControls: isEditable ? (kind, act) => {
        const button = arrow(t("diff.takeOver"));
        if (kind === "accept") button.hidden = true;
        button.textContent = t("git.rollback");
        button.addEventListener("mousedown", act);
        return button;
      } : false, collapseUnchanged: collapse, diffConfig });
      view = new EditorView({ parent, state: EditorState.create({ ...right, extensions: [right.extensions, unified] }) });
      chunks = getChunks(view.state)?.chunks ?? [];
      destroy = () => view.destroy();
    }
    setCount(chunks.length);
    const giveBack = lend(tab.id, view);
    // One wants to see the first difference, not the start of the file.
    const first = chunks[0];
    if (first && state.selection.main.head === 0) {
      const at = Math.min(first.fromB, view.state.doc.length);
      view.dispatch({ selection: { anchor: at } });
      requestAnimationFrame(() => view.dom.isConnected && view.dispatch({ effects: EditorView.scrollIntoView(at, { y: "center" }) }));
    }
    return () => {
      giveBack();
      destroy();
    };
  }, [tab.id, left, split, whole, isEditable]);

  const { comparison } = tab;
  if (!comparison) return null;
  return (
    <div className="diff">
      <div className="diff-bar">
        <div className="diff-sides"><span>{comparison.left.label}</span><span className="faint">→</span><span>{comparison.right.label}</span></div>
        <span className="run-status">{!isUnreadable && left !== undefined && (count === 0 ? t("diff.same") : t("diff.count", { count }))}</span>
        <div className="tools">
          <IconButton icon={ArrowUp} label={`${t("diff.previous")} ⇧F7`} disabled={count === 0} onClick={() => nextDifference(-1)} />
          <IconButton icon={ArrowDown} label={`${t("diff.next")} F7`} disabled={count === 0} onClick={() => nextDifference(1)} />
          <i />
          <IconButton icon={ChevronLeft} label={t("diff.previousFile")} onClick={() => void showNextChange(-1).catch(report)} />
          <IconButton icon={ChevronRight} label={t("diff.nextFile")} onClick={() => void showNextChange(1).catch(report)} />
          <i />
          <IconButton icon={FoldVertical} label={t("diff.onlyChanges")} active={!whole} onClick={() => setWhole(!whole)} />
          <IconButton icon={SquarePen} label={t("git.openFile")} disabled={comparison.right.kind === "nothing"} onClick={() => void open({ path: tab.path, libraryType: null }).catch(report)} />
          <Segments label={t("diff.layout")} value={split ? "split" : "unified"} choices={[["split", t("diff.split")], ["unified", t("diff.unified")]]} onChange={(v) => setSplit(v === "split")} />
        </div>
      </div>
      {isUnreadable && <p className="empty">{t("diff.unreadable")}</p>}
      <div ref={box} className={`diff-box ${split ? "split" : ""}`} hidden={isUnreadable} onDoubleClick={() => tab.preview && keepTab(tab.id)} />
    </div>
  );
}
