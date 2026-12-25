// Two versions of a file next to each other. The right one can be edited if it
// is the file itself.

import { useEffect, useMemo, useRef, useState } from "react";
import { type Chunk, getChunks, MergeView, unifiedMergeView } from "@codemirror/merge";
import { EditorState, Text } from "@codemirror/state";
import type { ActivityRoute } from "../bindings/ActivityRoute";
import type { OutlineItem } from "../bindings/OutlineItem";
import { EditorView } from "@codemirror/view";
import { ArrowDown, ArrowUp, ChevronLeft, ChevronRight, EditFile, FoldLines, HierarchyTool, Search } from "../icons";
import { reviewNext, useActivity } from "../activity";
import { nextDifference } from "../editor/changes";
import { activate, editor, keepTab, kept, lend, mergeConflict, open, reveal } from "../editor/documents";
import { findUsages } from "../editor/java";
import { type ChangedLines, changedLines, reviewLinks } from "../editor/review";
import { extensionsFor, readingExtensions, withHistoryOf } from "../editor/setup";
import { showNextChange, useGit } from "../git";
import { showCalls } from "../hierarchy";
import { call, HostFailure } from "../host/api";
import { useT } from "../i18n";
import { useOutline } from "../outline";
import { get, projectId, report, type Tab, toast } from "../state";
import { IconButton, KindBadge, useFlag } from "./common";
import { Segments } from "./Modal";
import { ReviewFile } from "./ReviewActions";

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
  return comparison?.snapshot ? kept(tab.id)?.original : text;
}

function ChangedDeclarations({ ranges, original, current, routes = [] }: {
  ranges: ChangedLines[]; original: string; current?: Tab; routes?: ActivityRoute[];
}) {
  const t = useT();
  const after = useOutline();
  const [before, setBefore] = useState<OutlineItem[]>([]);
  const deleted = ranges.some((r) => r.deleted);
  useEffect(() => {
    if (!deleted) return;
    let live = true;
    void call("java.outline", { text: original }).then((items) => { if (live) setBefore(items); }, report);
    return () => { live = false; };
  }, [deleted, original]);
  const items = useMemo(() => reviewLinks(ranges, after, before), [ranges, after, before]);
  if (!items.length && !routes.length) return null;
  const inspect = async (tab: Tab, span: OutlineItem["span"], impact = false) => {
    // A stopped session is frozen. Check that the project still has this
    // declaration at this exact location before asking the Java index.
    const view = editor();
    if (!view || get().active !== tab.id) return;
    const disk = await call("fs.read", { project: projectId(), path: tab.path }).catch((e: unknown) => {
      if (!(e instanceof HostFailure && e.code === "notFound")) throw e;
    });
    if (editor() !== view || get().active !== tab.id) return;
    const { doc } = view.state;
    if (disk?.text !== doc.toString()) return toast(t("activity.outdated"), true);
    const offset = doc.line(span.line + 1).from + span.column;
    if (impact) await showCalls(tab, view, offset, true);
    else await findUsages(tab, view, offset);
  };
  return (
    <nav className="review-symbols" aria-label={t("activity.declarations")}>
      {routes.map(({ kind, method, url, handler, line }) => {
        const label = `${t(`activity.${kind}`)} · ${method} ${url} · ${handler}`;
        return <div key={`${method} ${url}`}>
          <button type="button" className={`review-route mark-${kind}`} aria-label={label} title={label}
            onClick={() => reveal({ line: line - 1, column: 0, endColumn: 0 })}>
            <strong>{kind === "added" ? "+" : kind === "deleted" ? "−" : "~"} {method}</strong><span>{url}</span>
          </button>
        </div>;
      })}
      {items.map(({ label, kind, line, deleted, declaration }) =>
        <div key={label}>
          <button type="button" title={label} className={deleted ? "removed" : ""}
            onClick={() => reveal({ line, column: 0, endColumn: 0 })}>
            <KindBadge kind={kind} size={14} /><span>{label}</span>
          </button>
          {current && declaration && <IconButton icon={Search} label={t("activity.usages", { name: label })}
            onClick={() => void inspect(current, declaration).catch(report)} />}
          {current && declaration && kind === "method" && <IconButton icon={HierarchyTool} label={t("activity.impact", { name: label })}
            onClick={() => void inspect(current, declaration, true).catch(report)} />}
        </div>
      )}
    </nav>
  );
}

export function Diff({ tab }: { tab: Tab }) {
  const t = useT();
  const box = useRef<HTMLDivElement>(null);
  const snapshot = tab.comparison?.snapshot;
  const [split, setSplit] = useFlag(snapshot ? "diff.snapshotSplit" : "diff.split", !snapshot);
  const [whole, setWhole] = useFlag("diff.whole", false);
  const [count, setCount] = useState(0);
  const left = useLeft(tab);
  const [ranges, setRanges] = useState<ChangedLines[]>([]);
  const session = useActivity((s) => s.current);
  const tracked = snapshot?.kind === "activity" && session?.session === snapshot.session;
  const file = tracked && session.files.find((file) => file.path === tab.path);
  const newer = file && file.revision !== snapshot.revision;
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
    const wrap = snapshot ? EditorView.lineWrapping : [];
    const right = { doc: state.doc, selection: state.selection, extensions: [extensionsFor(tab, text, language), withHistoryOf(state), follow, wrap] };
    const collapse = whole ? undefined : collapseUnchanged;
    let chunks: readonly Chunk[];
    let destroy: () => void;
    let view: EditorView;
    if (split) {
      const merge = new MergeView({
        a: { doc: left, extensions: [readingExtensions(left, language), wrap] }, b: right, parent, gutter: true, collapseUnchanged: collapse, diffConfig,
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
    if (snapshot && tab.path.endsWith(".java")) setRanges(changedLines(chunks, Text.of(left.split("\n")), state.doc));
    const giveBack = lend(tab.id, view);
    // One wants to see the first difference, not the start of the file.
    const target = snapshot && "line" in snapshot ? view.state.doc.line(Math.min(snapshot.line, view.state.doc.lines)).from : 0;
    const first = chunks.find((chunk) => chunk.endB >= target) ?? chunks.at(-1);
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
  const next = (dir: 1 | -1) => void (tracked ? reviewNext(tab.path, dir) : showNextChange(dir)).catch(report);
  const openFile = () => {
    if (snapshot?.kind === "conflict" && get().tabs.some((other) => other.id === snapshot.source)) return activate(snapshot.source);
    const line = snapshot && "line" in snapshot ? snapshot.line - 1 : undefined;
    void open({ path: tab.path, libraryType: null, span: line === undefined ? undefined : { line, column: 0, endColumn: 0 } }).catch(report);
  };
  return (
    <div className={`diff${snapshot ? " snapshot" : ""}`}>
      <div className="diff-bar">
        <div className="diff-sides"><span>{comparison.left.label}</span><span className="faint">→</span><span>{comparison.right.label}</span></div>
        {tracked && !file && <span className="run-status">{t("review.done")}</span>}
        {newer && <button type="button" className="link" onClick={() => void reviewNext(tab.path, 0).catch(report)}>{t("activity.latest")}</button>}
        {snapshot?.kind === "conflict" && known?.merge && (
          <button type="button" className="link" onClick={() => void mergeConflict(tab).catch(report)}>
            {t(snapshot.merging ? "editor.applyMerge" : "editor.previewMerge")}
          </button>
        )}
        <span className="run-status">{!isUnreadable && left !== undefined && (count === 0 ? t("diff.same") : t("diff.count", { count }))}</span>
        <div className="tools">
          <IconButton icon={ArrowUp} label={`${t("diff.previous")} ⇧F7`} disabled={count === 0} onClick={() => nextDifference(-1)} />
          <IconButton icon={ArrowDown} label={`${t("diff.next")} F7`} disabled={count === 0} onClick={() => nextDifference(1)} />
          <i />
          {(!snapshot || (tracked && session.files.length > 1)) && <>
            <IconButton icon={ChevronLeft} label={t("diff.previousFile")} onClick={() => next(-1)} />
            <IconButton icon={ChevronRight} label={t("diff.nextFile")} onClick={() => next(1)} />
            <i />
          </>}
          <IconButton icon={FoldLines} label={t("diff.onlyChanges")} active={!whole} onClick={() => setWhole(!whole)} />
          <IconButton icon={EditFile} label={t(snapshot?.kind === "conflict" ? "editor.returnToMine" : "git.openFile")} disabled={comparison.right.kind === "nothing"} onClick={openFile} />
          <Segments label={t("diff.layout")} value={split ? "split" : "unified"} choices={[["split", t("diff.split")], ["unified", t("diff.unified")]]} onChange={(v) => setSplit(v === "split")} />
        </div>
      </div>
      {ranges.length > 0 && left !== undefined && left !== null && <ChangedDeclarations ranges={ranges} original={left} routes={known?.routes}
        current={file && !newer && file.kind !== "deleted" ? tab : undefined} />}
      {isUnreadable && <p className="empty">{t("diff.unreadable")}</p>}
      <div ref={box} className={`diff-box ${split ? "split" : ""}`} hidden={isUnreadable} onDoubleClick={() => tab.preview && keepTab(tab.id)} />
      {file && !newer && <ReviewFile state={session} file={file} tab={tab} />}
    </div>
  );
}
