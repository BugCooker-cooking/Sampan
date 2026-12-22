// The panel with the classes above and below a class, or with the calls of a
// method, as deep as one opens it.

import { useEffect, useMemo, useState } from "react";
import { useActivity } from "../activity";
import type { Call } from "../bindings/Call";
import type { Location } from "../bindings/Location";
import type { Relative } from "../bindings/Relative";
import { open, openLocation } from "../editor/documents";
import { type CallView, callsOf, centreOn, reviewVersion, selectCalls, showReviewImpact, type TypeView, useHierarchy } from "../hierarchy";
import { baseName } from "../host/platform";
import { useT } from "../i18n";
import { ArrowRight, ChevronDown, ChevronRight, EndpointNode, HierarchyTool, Play, Refresh, Spinner, TestNode } from "../icons";
import { get, report, set, useStore } from "../state";
import { runRelated, runTests } from "../testing";
import { Empty, IconButton, Rows } from "./common";
import { Hide } from "./Hide";
import { Segments } from "./Modal";
import { DeclarationSign } from "./Structure";

export function Hierarchy() {
  const t = useT();
  const shown = useHierarchy((s) => s.shown);
  const typeView = useHierarchy((s) => s.typeView);
  const callView = useHierarchy((s) => s.callView);
  const root = useHierarchy((s) => s.root);
  const typeViews: [TypeView, string][] = [["all", t("hierarchy.all")], ["above", t("hierarchy.above")], ["below", t("hierarchy.below")]];
  const callViews: [CallView, string][] = [["callers", t("hierarchy.callers")], ["callees", t("hierarchy.callees")]];
  if (root?.item.kind === "method" && !root.location.libraryType) callViews.push(["impact", t("hierarchy.impact")]);
  return (
    <section className="panel hierarchy">
      <header className="panel-header">
        <h2>{t("panel.hierarchy")}</h2>
        {shown === "review" && <span className="run-status">{t("hierarchy.impact")}</span>}
        {shown === "types" && <Segments label={t("actions.typeHierarchy")} value={typeView} choices={typeViews} onChange={(next) => useHierarchy.setState({ typeView: next })} />}
        {shown === "calls" && <Segments label={t("actions.callHierarchy")} value={callView} choices={callViews} onChange={(next) => selectCalls(next)} />}
        <div className="tools"><Hide /></div>
      </header>
      {shown === "review" ? <Impact /> : shown === "types" ? <Types /> : shown === "calls" && callView === "impact" && root
        ? <Impact root={root.location} /> : shown === "calls" ? <Calls /> : <Empty icon={HierarchyTool}>{t("hierarchy.none")}</Empty>}
    </section>
  );
}

/** Goes there, but leaves the keys in the tree. */
const look = (location: Location) => void open({ path: location.path, libraryType: location.libraryType, span: location.span }, { calm: true }).catch(report);
const go = (location: Location) => void openLocation(location).catch(report);

const methodName = (at: Location) => `${at.container.split(".").at(-1)}.${at.title}`;

function Impact({ root }: { root?: Location }) {
  const t = useT();
  const revision = useStore((s) => s.project?.revision);
  const request = useHierarchy((s) => s.impact);
  const review = useActivity(() => request?.review && reviewVersion());
  const building = useStore((s) => s.building);
  const result = request?.result;
  if (result === undefined) return <Empty icon={Spinner} spin>{t("impact.loading")}</Empty>;
  const outdated = result?.outdated || revision !== request?.revision || review !== request?.review;
  const paths = result?.paths ?? [];
  const selection = paths.flatMap(({target, steps}) => target.kind === "test" && steps[0] ? [{path: steps[0].path, tests:[target.test]}] : []);
  const valid = () => get().project?.revision === request?.revision && (!review || review === reviewVersion());
  return <>
    <div className="impact-summary">
      {root ? <strong title={`${root.container}.${root.title}`}>{methodName(root)}</strong> : <strong>{t("review.source")}</strong>}
      {result && !outdated && <span>{t("impact.count", { count: paths.length })}</span>}
      {result?.partial && !outdated && <span className="impact-partial">{t("impact.partial")}</span>}
      {!outdated && selection.length > 0 && <button type="button" className="link run-related" disabled={building}
        onClick={() => void runRelated(selection, valid).catch(report)}><Play size={13} /> {t("review.run", {count:selection.length})}</button>}
      <IconButton icon={Refresh} label={t("tree.refresh")} onClick={() => root ? selectCalls("impact", true) : void showReviewImpact().catch(report)} />
    </div>
    {!result || outdated || !paths.length
      ? <Empty icon={HierarchyTool}>{t(!result ? "impact.failed" : outdated ? "impact.outdated" : root ? "impact.none" : "review.none")}</Empty>
      : <ol className="impact-paths" aria-label={t("hierarchy.impact")}>
        {paths.map(({ target, steps }, i) => {
          const first = steps[0]!;
          const label = target.kind === "endpoint" ? `${target.method} ${target.url}` : methodName(first);
          return <li key={i}>
            <div className="impact-target">
              {target.kind === "endpoint" ? <EndpointNode /> : <TestNode />}
              <button type="button" onClick={() => go(first)} title={label}>{label}</button>
              {target.kind === "test" && <IconButton icon={Play} label={t("tests.runNamed", { name: label })}
                onClick={() => void runTests({ path: first.path, tests: [target.test] }).catch(report)} />}
            </div>
            <div className="impact-chain">
              {steps.map((step, index) => index === 0 && target.kind === "test" ? null : (
                <span key={index}>
                  {index > 0 && <ArrowRight size={13} />}
                  <button type="button" title={`${step.container}.${step.title} · ${baseName(step.path)}:${step.span.line + 1}`}
                    onClick={() => go(step)}>{methodName(step)}</button>
                </span>
              ))}
            </div>
          </li>;
        })}
      </ol>}
  </>;
}

// ---- classes ---------------------------------------------------------------

interface TypeRow {
  key: string;
  node: Relative;
  depth: number;
  isOwn: boolean;
  hasMore: boolean;
}

/** The superclasses in a line, the own class and what is below it. Interfaces are only shown when one asks for what is above. */
function typeRows(own: Relative, above: Relative[], below: Relative[], view: TypeView, closed: ReadonlySet<string>): TypeRow[] {
  const rows: TypeRow[] = [];
  const add = (node: Relative, depth: number, children: Relative[], path: string, isOwn = false) => {
    const key = `${path}/${node.location.container}.${node.item.name}`;
    rows.push({ key, node, depth, isOwn, hasMore: children.length > 0 });
    if (!closed.has(key)) for (const child of children) add(child, depth + 1, child.children, key);
  };
  if (view === "above") add(own, 0, above, "", true);
  else if (view === "below") add(own, 0, below, "", true);
  else {
    const line: Relative[] = [];
    let next = own.item.kind === "interface" ? undefined : above.find((node) => node.item.kind !== "interface");
    while (next) {
      line.unshift(next);
      next = next.children.find((node) => node.item.kind !== "interface");
    }
    line.forEach((node, depth) => rows.push({ key: `^${depth}`, node, depth, isOwn: false, hasMore: false }));
    add(own, line.length, below, "", true);
  }
  return rows;
}

const toggled = (all: ReadonlySet<string>, key: string): ReadonlySet<string> => {
  const next = new Set(all);
  if (!next.delete(key)) next.add(key);
  return next;
};

function Types() {
  const t = useT();
  const family = useHierarchy((s) => s.family);
  const view = useHierarchy((s) => s.typeView);
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = useState<string | null>(null);
  useEffect(() => {
    setClosed(new Set());
    setChosen(null);
  }, [family]);
  const rows = useMemo(() => (family ? typeRows(family.own, family.above, family.below, view, closed) : []), [family, view, closed]);
  const selected = rows.findIndex((row) => (chosen ? row.key === chosen : row.isOwn));
  return (
    <Rows
      items={rows} selected={selected} tabIndex={0} role="tree"
      onKeyDown={keysFor(rows, selected, (row) => {
        setChosen(row.key);
        look(row.node.location);
      }, (row) => go(row.node.location), (row, isOpen) => row.hasMore && closed.has(row.key) === isOpen && setClosed((all) => toggled(all, row.key)))}
      render={(row, i, style) => (
        <div
          key={row.key} className={`row ${i === selected ? "selected" : ""} ${row.isOwn ? "own" : ""}`} style={{ ...style, paddingLeft: 8 + row.depth * 16 }} title={`${row.node.location.container}.${row.node.item.name}`}
          onClick={() => {
            setChosen(row.key);
            look(row.node.location);
          }}
          onDoubleClick={() => go(row.node.location)}
          onContextMenu={(e) => {
            e.preventDefault();
            setChosen(row.key);
            set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: [
              { label: t("hierarchy.open"), run: () => go(row.node.location) },
              { label: t("hierarchy.centre"), disabled: row.isOwn, run: () => void centreOn(row.node.location).catch(report) },
            ] } });
          }}
        >
          <Chevron isOpen={!closed.has(row.key)} hasMore={row.hasMore} onClick={() => setClosed((all) => toggled(all, row.key))} />
          <DeclarationSign item={row.node.item} />
          <span className="name">{row.node.item.name}</span>
          <span className="detail faint">{row.node.location.container}</span>
        </div>
      )}
    />
  );
}

function Chevron({ isOpen, hasMore, onClick }: { isOpen: boolean; hasMore: boolean; onClick: () => void }) {
  return (
    <span
      className="chevron"
      onClick={(e) => {
        e.stopPropagation();
        if (hasMore) onClick();
      }}
    >
      {hasMore && (isOpen ? <ChevronDown /> : <ChevronRight />)}
    </span>
  );
}

/** The arrows walk through a tree, left and right close and open it, and Enter goes there. */
const keysFor = <R,>(rows: readonly R[], selected: number, choose: (row: R) => void, enter: (row: R) => void, fold: (row: R, isOpen: boolean) => unknown) => (e: React.KeyboardEvent) => {
  const row = rows[selected];
  const next = e.key === "ArrowDown" ? rows[selected + 1] : e.key === "ArrowUp" ? rows[selected - 1] : undefined;
  if (next) choose(next);
  else if (e.key === "Enter" && row) enter(row);
  else if (e.key === "ArrowRight" && row) fold(row, true);
  else if (e.key === "ArrowLeft" && row) fold(row, false);
  else if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  e.preventDefault();
};

// ---- calls -------------------------------------------------------------------

interface CallNode {
  key: string;
  call: Call;
  depth: number;
  /** It is above itself: the method calls itself in the end. */
  isRepeated: boolean;
}

const idOf = ({ path, libraryType, span }: Location) => `${path}!${libraryType ?? ""}:${span.line}:${span.column}`;

function Calls() {
  const t = useT();
  const root = useHierarchy((s) => s.root);
  const view = useHierarchy((s) => s.callView);
  /** What was found below each node that was opened. `null` is on its way. */
  const [found, setFound] = useState<ReadonlyMap<string, Call[] | null>>(new Map());
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = useState("");

  const unfold = (key: string, call: Call) => {
    setOpened((all) => new Set(all).add(key));
    if (found.has(key)) return;
    setFound((all) => new Map(all).set(key, null));
    callsOf(call.location, view).then((calls) => setFound((all) => new Map(all).set(key, calls)), (e: unknown) => {
      setFound((all) => new Map(all).set(key, []));
      report(e);
    });
  };
  useEffect(() => {
    let isAlive = true;
    setFound(new Map([["", null]]));
    setOpened(new Set([""]));
    setChosen("");
    if (root) {
      callsOf(root.location, view).then((calls) => isAlive && setFound(new Map([["", calls]])), (e: unknown) => {
        if (isAlive) setFound(new Map([["", []]]));
        report(e);
      });
    }
    return () => void (isAlive = false);
  }, [root, view]);

  const rows = useMemo(() => {
    const out: CallNode[] = [];
    const add = (call: Call, key: string, depth: number, above: string[]) => {
      const id = idOf(call.location);
      const isRepeated = above.includes(id);
      out.push({ key, call, depth, isRepeated });
      if (opened.has(key) && !isRepeated) found.get(key)?.forEach((next, i) => add(next, `${key}/${i}`, depth + 1, [...above, id]));
    };
    if (root) add(root, "", 0, []);
    return out;
  }, [root, found, opened]);
  const selected = Math.max(0, rows.findIndex((row) => row.key === chosen));
  const sites = rows[selected]?.call.sites ?? [];
  /** A call is shown where it is written, not where the method begins. */
  const placeOf = (row: CallNode): Location => {
    const [site] = row.call.sites;
    return site && view === "callers" ? { ...row.call.location, span: site.span } : row.call.location;
  };
  const fold = (row: CallNode, isOpen: boolean) => {
    if (isOpen && !row.isRepeated) unfold(row.key, row.call);
    else setOpened((all) => new Set([...all].filter((key) => key !== row.key)));
  };
  const isEmpty = found.get("")?.length === 0;
  return (
    <div className="calls">
      <Rows
        items={rows} selected={selected} tabIndex={0} role="tree"
        onKeyDown={keysFor(rows, selected, (row) => {
          setChosen(row.key);
          look(placeOf(row));
        }, (row) => go(placeOf(row)), fold)}
        render={(row, i, style) => {
          const isWaiting = opened.has(row.key) && found.get(row.key) === null;
          const hasMore = !row.isRepeated && found.get(row.key)?.length !== 0;
          return (
            <div
              key={row.key} className={`row ${i === selected ? "selected" : ""} ${row.isRepeated ? "repeated" : ""} ${row.depth === 0 ? "own" : ""}`} style={{ ...style, paddingLeft: 8 + row.depth * 16 }}
              title={`${row.call.location.container}.${row.call.item.name}`}
              onClick={() => {
                setChosen(row.key);
                look(placeOf(row));
              }}
              onDoubleClick={() => go(placeOf(row))}
            >
              {isWaiting ? <span className="chevron"><Spinner className="spin" /></span> : <Chevron isOpen={opened.has(row.key)} hasMore={hasMore} onClick={() => fold(row, !opened.has(row.key))} />}
              <DeclarationSign item={row.call.item} />
              <span className="name">{row.call.item.name}</span>
              <span className="detail faint">{row.call.location.container}</span>
              {row.call.sites.length > 1 && <span className="count">{row.call.sites.length}</span>}
            </div>
          );
        }}
      />
      <div className="call-sites">
        {isEmpty ? <Empty icon={HierarchyTool}>{t(view === "callers" ? "hierarchy.noCallers" : "hierarchy.noCallees")}</Empty> : (
          <Rows
            items={sites}
            render={(site, i, style) => (
              <div key={i} className="row match" style={{ ...style, paddingLeft: 12 }} title={site.path} onClick={() => void open({ path: site.path, libraryType: null, span: site.span }).catch(report)}>
                <span className="line-number">{site.span.line + 1}</span>
                <code>{site.lineText.slice(0, site.start)}<mark>{site.lineText.slice(site.start, site.end)}</mark>{site.lineText.slice(site.end)}</code>
                <span className="detail faint">{baseName(site.path)}</span>
              </div>
            )}
          />
        )}
      </div>
    </div>
  );
}
