// How the tests of a run went: a tree, and next to it what a test has said.

import { useEffect, useMemo, useRef, useState } from "react";
import { MergeView } from "@codemirror/merge";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import {
  ArrowDown, ArrowDownWideNarrow, ArrowUp, Ban, CheckCheck, ChevronDown, ChevronRight, ChevronsDownUp, ChevronsUpDown, Circle, CircleAlert, CircleCheck, CircleMinus, CircleSlash, CircleX, ListRestart, LoaderCircle,
} from "lucide-react";
import type { RunInfo } from "../bindings/RunInfo";
import type { TestComparison } from "../bindings/TestComparison";
import type { TestNode } from "../bindings/TestNode";
import type { TestState } from "../bindings/TestState";
import { readingLook } from "../editor/setup";
import { call } from "../host/api";
import { useT } from "../i18n";
import { projectId, report, set } from "../state";
import { changeView, isBad, nextFailure, openTest, rowsOf, runTestsAgain, seconds, type Tree, useTests, viewOf } from "../testing";
import { IconButton, Rows, Splitter, useFlag, useSize } from "./common";
import { RunOutput } from "./RunOutput";

export function TestStateIcon({ state, size = 14 }: { state: TestState; size?: number }) {
  switch (state) {
    case "running": return <LoaderCircle className="icon spin tone-blue" size={size} />;
    case "passed": return <CircleCheck className="icon tone-green" size={size} />;
    case "failed": return <CircleX className="icon tone-red" size={size} />;
    case "broken": return <CircleAlert className="icon tone-red" size={size} />;
    case "skipped": return <CircleSlash className="icon tone-plain" size={size} />;
    case "stopped": return <CircleMinus className="icon tone-plain" size={size} />;
    case "waiting": return <Circle className="icon tone-plain faded" size={size} />;
  }
}

/** The state of a whole run, as soon as it is over. */
export function TestRunIcon({ run }: { run: RunInfo }) {
  const failed = useTests((s) => s.trees[run.id]?.summary.failed ?? 0);
  return <TestStateIcon size={13} state={failed > 0 || (run.exitCode !== 0 && run.exitCode !== null) ? "failed" : run.exitCode === null ? "stopped" : "passed"} />;
}

/** The button that runs what has failed once more. */
export function FailedAgain({ run }: { run: RunInfo }) {
  const t = useT();
  const failed = useTests((s) => s.trees[run.id]?.summary.failed ?? 0);
  return <IconButton icon={ListRestart} label={t("tests.failedAgain")} disabled={failed === 0 || run.state !== "exited"} onClick={() => void runTestsAgain(run, { kind: "failed" }).catch(report)} />;
}

function Summary({ tree }: { tree: Tree }) {
  const t = useT();
  const { total, passed, failed, skipped, millis } = tree.summary;
  return (
    <span className="tests-summary">
      <b className="tone-green" hidden={passed === 0}><CircleCheck size={13} /> {t("tests.passed", { count: passed })}</b>
      <b className="tone-red" hidden={failed === 0}><CircleX size={13} /> {t("tests.failed", { count: failed })}</b>
      <b className="tone-plain" hidden={skipped === 0}><CircleSlash size={13} /> {t("tests.skipped", { count: skipped })}</b>
      <span className="faint">{t("tests.total", { total })} · {seconds(millis)}</span>
    </span>
  );
}

export function Tests({ run }: { run: RunInfo }) {
  const t = useT();
  const tree = useTests((s) => s.trees[run.id]);
  const { selected, open } = useTests((s) => viewOf(s, run.id));
  const [size, setSize] = useSize("tests.tree", 420);
  const [passed, setPassed] = useFlag("tests.passed", true);
  const [skipped, setSkipped] = useFlag("tests.skipped", true);
  const [byTime, setByTime] = useFlag("tests.byTime", false);
  const rows = useMemo(() => (tree ? rowsOf(tree, open, { passed, skipped, byTime }) : []), [tree, open, passed, skipped, byTime]);
  if (!tree) return <RunOutput id={run.id} />;

  const index = rows.findIndex(({ node }) => node.id === selected);
  const select = (id: number) => changeView(run.id, { selected: id });
  const toggle = (id: number, isOpen: boolean) => changeView(run.id, { open: new Map(open).set(id, isOpen) });
  const toggleAll = (isOpen: boolean) => changeView(run.id, { open: new Map([...tree.children.keys()].map((id) => [id, isOpen])) });
  const jump = (node: TestNode) => void openTest(run.id, node).catch(report);
  const toFailure = (by: 1 | -1) => {
    const next = nextFailure(tree, selected, by);
    if (next === null) return;
    const opened = new Map(open);
    for (let at = tree.nodes.get(next)?.parent ?? 0; at !== 0; at = tree.nodes.get(at)?.parent ?? 0) opened.set(at, true);
    changeView(run.id, { selected: next, open: opened });
  };
  const keyDown = (e: React.KeyboardEvent) => {
    const row = rows[index];
    const move = (to: number) => select(rows[Math.min(rows.length - 1, Math.max(0, to))]?.node.id ?? 0);
    if (e.key === "ArrowDown" && e.altKey && e.ctrlKey) toFailure(1);
    else if (e.key === "ArrowUp" && e.altKey && e.ctrlKey) toFailure(-1);
    else if (e.key === "ArrowDown") move(index + 1);
    else if (e.key === "ArrowUp") move(index - 1);
    else if (e.key === "ArrowRight" && row?.isOpen === false) toggle(row.node.id, true);
    else if (e.key === "ArrowRight" && row) move(index + 1);
    else if (e.key === "ArrowLeft" && row?.isOpen) toggle(row.node.id, false);
    else if (e.key === "ArrowLeft" && row) select(row.node.parent || row.node.id);
    else if ((e.key === "Enter" || e.key === "F4") && row) jump(row.node);
    else if (e.key === "Escape") select(0);
    else return;
    e.preventDefault();
  };
  const menu = (e: React.MouseEvent, node: TestNode) => {
    e.preventDefault();
    select(node.id);
    const again = (debug: boolean) => () => void runTestsAgain(run, { kind: "node", id: node.id }, debug).catch(report);
    set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: [
      { label: t("tests.runNamed", { name: node.name }), run: again(false) },
      { label: t("tests.debugNamed", { name: node.name }), run: again(true) },
      { label: t("tests.goToSource"), hint: "F4", separated: true, disabled: !node.className, run: () => jump({ ...node, place: null }) },
      { label: t("tests.goToFailure"), hint: "↵", disabled: !node.place, run: () => jump(node) },
      { label: t("tests.copyName"), separated: true, run: () => void navigator.clipboard.writeText(node.method ? `${node.className}#${node.method}` : node.className || node.name) },
    ] } });
  };

  const { total } = tree.summary;
  const share = (count: number) => ({ width: `${total === 0 ? 0 : (count / total) * 100}%` });
  const current = tree.nodes.get(selected);
  return (
    <div className="tests">
      <div className="tests-bar">
        <IconButton icon={CheckCheck} label={t("tests.showPassed")} active={passed} onClick={() => setPassed(!passed)} />
        <IconButton icon={Ban} label={t("tests.showSkipped")} active={skipped} onClick={() => setSkipped(!skipped)} />
        <IconButton icon={ArrowDownWideNarrow} label={t("tests.byTime")} active={byTime} onClick={() => setByTime(!byTime)} />
        <i />
        <IconButton icon={ChevronsUpDown} label={t("tests.openAll")} onClick={() => toggleAll(true)} />
        <IconButton icon={ChevronsDownUp} label={t("tests.closeAll")} onClick={() => toggleAll(false)} />
        <i />
        <IconButton icon={ArrowUp} label={t("tests.previousFailure")} disabled={tree.summary.failed === 0} onClick={() => toFailure(-1)} />
        <IconButton icon={ArrowDown} label={t("tests.nextFailure")} disabled={tree.summary.failed === 0} onClick={() => toFailure(1)} />
        <Summary tree={tree} />
      </div>
      <div className={`tests-progress ${run.state === "exited" ? "" : "busy"}`} role="progressbar" aria-valuemax={total} aria-valuenow={tree.summary.passed + tree.summary.failed + tree.summary.skipped}>
        <i className="bad" style={share(tree.summary.failed)} /><i className="good" style={share(tree.summary.passed)} /><i className="calm" style={share(tree.summary.skipped)} />
      </div>
      <div className="tests-body">
        <div className="tests-tree" style={{ width: size }}>
          <Rows
            items={rows} selected={index} tabIndex={0} onKeyDown={keyDown} role="tree"
            empty={<p className="empty">{t(tree.nodes.size > 0 ? "tests.allHidden" : run.state === "exited" ? "tests.none" : "tests.looking")}</p>}
            render={({ node, depth, isOpen }, _, style) => (
              <div
                key={node.id} role="treeitem" aria-selected={node.id === selected} aria-expanded={isOpen ?? undefined} className={`row ${node.id === selected ? "selected" : ""}`}
                style={{ ...style, paddingLeft: 6 + depth * 15 }} title={node.message || undefined}
                onClick={() => select(node.id)} onDoubleClick={() => jump(node)} onContextMenu={(e) => menu(e, node)}
              >
                <span className="chevron" onClick={(e) => { e.stopPropagation(); if (isOpen !== null) toggle(node.id, !isOpen); }}>{isOpen !== null && (isOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />)}</span>
                <TestStateIcon state={node.state} />
                <span className="name">{node.name}</span>
                {node.message && isOpen !== true && <span className={`said ${isBad(node.state) ? "bad" : ""}`}>{node.message.replace(/\s+/g, " ")}</span>}
                {node.millis !== null && <span className="time">{seconds(node.millis)}</span>}
              </div>
            )}
          />
        </div>
        <Splitter size={size} min={180} max={900} onChange={setSize} />
        <div className="tests-detail">
          {current?.isComparison && <Comparison key={`${run.id} ${selected}`} run={run.id} node={selected} />}
          <RunOutput id={run.id} node={selected} calm />
        </div>
      </div>
    </div>
  );
}

/** What was expected, and what came out instead. */
function Comparison({ run, node }: { run: number; node: number }) {
  const t = useT();
  const box = useRef<HTMLDivElement>(null);
  const [sides, setSides] = useState<TestComparison | null>(null);
  useEffect(() => {
    let current = true;
    call("tests.comparison", { project: projectId(), run, node }).then((found) => current && setSides(found), () => {});
    return () => void (current = false);
  }, [run, node]);
  useEffect(() => {
    if (!sides || !box.current) return;
    const side = (doc: string): { doc: string; extensions: Extension } => ({ doc, extensions: [readingLook, EditorState.readOnly.of(true), EditorView.lineWrapping] });
    const merge = new MergeView({ parent: box.current, a: side(sides.expected), b: side(sides.actual), gutter: false, collapseUnchanged: { margin: 2, minSize: 6 } });
    return () => merge.destroy();
  }, [sides]);
  if (!sides) return null;
  return (
    <div className="comparison">
      <div className="comparison-sides"><span>{t("tests.expected")}</span><span>{t("tests.actual")}</span></div>
      <div ref={box} className="comparison-box" />
    </div>
  );
}
