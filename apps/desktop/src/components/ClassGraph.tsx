import { ArrowDownLeft, ArrowUpRight, ChevronRight, CodePage, Graph as GraphIcon, Maximize, Minus, PanelRight, Plus, Refresh, Search, Spinner } from "../icons";
import { useEffect, useMemo, useRef, useState } from "react";
import type { ClassGraph as Graph } from "../bindings/ClassGraph";
import type { ClassNode } from "../bindings/ClassNode";
import type { Relation } from "../bindings/Relation";
import { abbreviation, type Depth, layout, neighborhood, type Point } from "../classMap";
import { activeTab, open, saveAll } from "../editor/documents";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { explain, useT } from "../i18n";
import { projectId, report, useStore } from "../state";
import { Empty, IconButton, KindBadge } from "./common";
import { Segments } from "./Modal";

const relations: Relation[] = ["extends", "implements", "uses", "calls"];
const nodeKey = (n: ClassNode) => n.path + "#" + n.qualified;
const describe = (node: ClassNode) => node.qualified.slice(node.package ? node.package.length + 1 : 0);
const types: Record<string, string> = { interface: "I", class: "C", enum: "E", annotation: "@", record: "R" };
/** The height at the bottom that belongs to the list of relations. */
const LEGEND = 50;
const origin = { x: 0, y: 0 };

export default function ClassGraph() {
  const t = useT();
  const [graph, setGraph] = useState<Graph>();
  const [refresh, setRefresh] = useState(0);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(true);
  const active = useStore((s) => s.tool === "graph");
  const version = useStore((s) => s.filesVersion);
  const loading = useStore((s) => s.project?.loading);
  useEffect(() => {
    if (!active || loading) return;
    let live = true;
    const timer = setTimeout(() => {
      setBusy(true);
      setError("");
      void saveAll().then(() => call("project.graph", { project: projectId() })).then((data) => {
        if (live) setGraph(data);
      }, (e) => live && setError(explain(e))).finally(() => live && setBusy(false));
    }, graph ? 180 : 0);
    return () => { live = false; clearTimeout(timer); };
  }, [active, version, loading, refresh]);
  if (error) return <Empty icon={GraphIcon}>{error} <button className="link" onClick={() => setRefresh((v) => v + 1)}>{t("graph.reload")}</button></Empty>;
  if (!graph) return <Empty icon={Spinner} spin>{t("graph.busy")}</Empty>;
  if (!graph.nodes.length) return <Empty icon={GraphIcon}>{t("graph.empty")}</Empty>;
  return <Explorer graph={graph} busy={busy} reload={() => setRefresh((v) => v + 1)} />;
}

function Explorer({ graph, busy, reload }: { graph: Graph; busy: boolean; reload: () => void }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const [chosen, choose] = useState(() => {
    const tab = activeTab();
    const node = graph.nodes.find((node) => node.path === tab?.path);
    return node ? nodeKey(node) : "";
  });
  const [depth, setDepth] = useState<Depth>("all");
  const [query, setQuery] = useState("");
  const [module, setModule] = useState("");
  const [tests, setTests] = useState(true);
  const [details, setDetails] = useState(true);
  const [filter, setFilter] = useState<Relation | "">("");
  const [hover, setHover] = useState(-1);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState<Point>(origin);
  const [size, setSize] = useState({ width: 700, height: 600 });
  const drag = useRef<{ x: number; y: number; p: Point } | null>(null);
  const canvas = useRef<SVGSVGElement>(null);
  useEffect(() => {
    const svg = canvas.current;
    if (!svg) return;
    const observer = new ResizeObserver(([entry]) => {
      const rect = entry?.contentRect;
      if (rect && rect.width && rect.height) setSize({ width: rect.width, height: rect.height });
    });
    observer.observe(svg);
    return () => observer.disconnect();
  }, []);
  const modules = useMemo(() => [...new Set(graph.nodes.map((n) => n.module).filter(Boolean))].sort(), [graph]);
  const eligible = useMemo(() => graph.nodes.flatMap((n, i) => ((!module || n.module === module) && (tests || !n.test)) ? [i] : []), [graph, module, tests]);
  const edges = useMemo(() => {
    const ids = new Set(eligible);
    return graph.edges.filter((e) => ids.has(e.from) && ids.has(e.to) && (!filter || e.kind === filter));
  }, [graph, eligible, filter]);
  const focus = useMemo(() => {
    const index = eligible.find((i) => nodeKey(graph.nodes[i]!) === chosen);
    if (index !== undefined) return index;
    const counts = new Map<number, number>();
    for (const e of edges) for (const i of [e.from, e.to]) counts.set(i, (counts.get(i) ?? 0) + 1);
    return eligible.reduce((best, id) => (counts.get(id) ?? 0) > (counts.get(best) ?? -1) ? id : best, eligible[0] ?? -1);
  }, [chosen, edges, graph, eligible]);
  const current = graph.nodes[focus];
  const slice = useMemo(() => neighborhood(eligible, edges, focus, depth), [eligible, edges, depth, focus]);
  const map = useMemo(() => layout(graph, slice), [graph, slice]);
  const fit = () => { setZoom(1); setPan(origin); };
  const middle = { x: size.width / 2, y: (size.height - LEGEND) / 2 };
  const scale = Math.min(1.35, size.width / map.width, (size.height - LEGEND) / map.height) * zoom;
  const select = (id: number, center = false) => {
    const node = graph.nodes[id];
    if (!node) return;
    choose(nodeKey(node));
    setQuery("");
    setHover(-1);
    if (center || depth !== "all" || slice.clipped) fit();
  };
  const magnify = (factor: number, x = 0, y = 0) => {
    const next = Math.max(0.35, Math.min(7, zoom * factor));
    setPan({ x: x + (pan.x - x) * next / zoom, y: y + (pan.y - y) * next / zoom });
    setZoom(next);
  };
  const selected = hover >= 0 ? hover : focus;
  const linked = new Set([selected]);
  for (const edge of slice.connections) if (edge.from === selected || edge.to === selected) {
    linked.add(edge.from);
    linked.add(edge.to);
  }
  const hits = useMemo(() => {
    const s = query.trim().toLowerCase();
    if (!s) return [];
    const score = (n: ClassNode) => n.name.toLowerCase() === s ? 0 : abbreviation(n.name) === s ? 1 : n.name.toLowerCase().startsWith(s) ? 2 : n.qualified.toLowerCase().includes(s) ? 3 : 4;
    return eligible.map((i) => ({ i, score: score(graph.nodes[i]!) })).filter((item) => item.score < 4).sort((a, b) => a.score - b.score).slice(0, 40);
  }, [query, eligible, graph]);
  const jump = (id: number, span = graph.nodes[id]?.span) => {
    const node = graph.nodes[id];
    if (node) void open({ path: node.path, libraryType: null, span }).catch(report);
  };
  const adjacent = (incoming: boolean) => edges.filter((e) => (incoming ? e.to : e.from) === focus);
  const inspector = (incoming: boolean) => {
    const items = adjacent(incoming);
    if (!items.length) return null;
    return <div className="relations-group">
      <h4>{incoming ? <ArrowDownLeft /> : <ArrowUpRight />}{t(incoming ? "graph.in" : "graph.out")} <span>{items.length}</span></h4>
      {items.map((edge) => {
        const other = incoming ? edge.from : edge.to;
        const node = graph.nodes[other]!;
        return <div className="relation-item" key={other + edge.kind}>
          <button type="button" className="relation-name" onClick={() => select(other, true)} title={node.qualified}>
            <KindBadge kind={node.kind} /><span>{describe(node)}</span><ChevronRight />
          </button>
          <div className="relation-sites">
            <span className={`relation-${edge.kind}`}>{t(`graph.${edge.kind}`)}</span>
            {[...new Map(edge.sites.map((s) => [s.line, s])).values()].map((span) => (
              <button type="button" className="link mono" key={span.line} title={t("graph.line", { line: span.line + 1 })} onClick={() => jump(edge.from, span)}>L{span.line + 1}</button>
            ))}
            {edge.count > edge.sites.length && <small>+{edge.count - edge.sites.length}</small>}
          </div>
        </div>;
      })}
    </div>;
  };
  return <>
    <header className="work-toolbar graph-tools">
      <div className="graph-search">
        <label className="tool-search"><Search /><input type="search" placeholder={t("graph.search")} value={query} onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && hits[0]) select(hits[0].i, true);
            if (e.key === "Escape") setQuery("");
          }} /></label>
        {query.trim() && <div className="tool-list graph-hits">{!hits.length ? <p className="hint">{t("graph.noMatch")}</p> : hits.map(({ i }) => {
          const node = graph.nodes[i]!;
          return <button type="button" key={i} onClick={() => select(i, true)}><KindBadge kind={node.kind} /><span>{node.qualified}<small>{node.module}</small></span></button>;
        })}</div>}
      </div>
      <Segments label={t("graph.depth")} choices={[["all", t("graph.all")], ["near", t("graph.near")], ["far", t("graph.far")]]} value={depth} onChange={(value) => { setDepth(value); fit(); }} />
      <select className="text" value={module} aria-label={t("packages.modules")} onChange={(e) => { setModule(e.target.value); fit(); }}>
        <option value="">{t("graph.modules")}</option>
        {modules.map((name) => <option key={name}>{name}</option>)}
      </select>
      <label className="check"><input type="checkbox" checked={tests} onChange={(e) => { setTests(e.target.checked); fit(); }} />{t("graph.tests")}</label>
      <span className="space" />
      <IconButton icon={busy ? Spinner : Refresh} label={t("graph.reload")} onClick={reload} disabled={busy} />
      <IconButton icon={PanelRight} label={t("graph.inspect")} active={details} onClick={() => setDetails(!details)} />
    </header>
    <div className="graph-body">
      <div className="graph-stage">
        <svg ref={canvas} className="class-map" aria-label={t("graph.title")}
          onWheel={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            magnify(Math.exp(-e.deltaY * 0.0018), e.clientX - box.x - middle.x, e.clientY - box.y - middle.y);
          }}
          onPointerDown={(e) => {
            if (e.button !== 0 || (e.target as Element).closest(".class-node")) return;
            setQuery("");
            drag.current = { x: e.clientX, y: e.clientY, p: pan };
            e.currentTarget.setPointerCapture(e.pointerId);
          }}
          onPointerMove={(e) => {
            const start = drag.current;
            if (start) setPan({ x: start.p.x + e.clientX - start.x, y: start.p.y + e.clientY - start.y });
          }}
          onLostPointerCapture={() => { drag.current = null; }}>
          <defs>{relations.map((kind) => <marker key={kind} id={`arrow-${kind}`} className={`relation-${kind}`} markerWidth="7" markerHeight="7" refX="6" refY="3.5" orient="auto" markerUnits="userSpaceOnUse">
            <path d="M0 0 L7 3.5 L0 7 L1.8 3.5Z" fill="currentColor" /></marker>)}</defs>
          <g transform={`translate(${middle.x + pan.x},${middle.y + pan.y}) scale(${scale})`}>
            {slice.connections.map(({ from, to, kinds }) => {
              const a = map.points.get(from)!;
              const b = map.points.get(to)!;
              const angle = Math.atan2(b.y - a.y, b.x - a.x);
              const dx = Math.cos(angle);
              const dy = Math.sin(angle);
              const kind = kinds.find((k) => k !== "uses") ?? "uses";
              const on = from === selected || to === selected;
              return <line key={from + "-" + to} className={`class-edge relation-${kind} ${on ? "focused" : ""}`}
                x1={a.x + dx * (a.radius + 3)} y1={a.y + dy * (a.radius + 3)}
                x2={b.x - dx * (b.radius + 7)} y2={b.y - dy * (b.radius + 7)}
                stroke="currentColor" markerEnd={`url(#arrow-${kind})`} />;
            })}
            {map.nodes.map(({ id, x, y, radius }) => {
              const node = graph.nodes[id]!;
              const name = node.name.length > 24 ? node.name.slice(0, 21) + "…" : node.name;
              return <g key={id} transform={`translate(${x},${y})`} tabIndex={0} role="button" aria-label={node.qualified}
                className={`class-node type-${node.kind} ${focus === id ? "chosen" : ""} ${!linked.has(id) && hover >= 0 ? "dim" : ""}`}
                onPointerEnter={() => setHover(id)} onPointerLeave={() => setHover(-1)}
                onClick={() => select(id)} onDoubleClick={() => jump(id)}
                onKeyDown={(e) => { if (e.key === "Enter") jump(id); if (e.key === " ") { e.preventDefault(); select(id); } }}>
                <title>{node.qualified}</title>
                <circle r={radius + 5} className="halo" />
                <circle r={radius} className="dot" />
                <text y="4.2" className="node-symbol">{types[node.kind]}</text>
                <text y={radius + 20} className="node-label">{name}</text>
              </g>;
            })}
          </g>
        </svg>
        {!current && <Empty icon={GraphIcon}>{t("graph.empty")}</Empty>}
        <div className="graph-zoom">
          <IconButton icon={Minus} label={t("graph.zoomOut")} onClick={() => magnify(1 / 1.2)} />
          <span>{Math.round(zoom * 100)}%</span>
          <IconButton icon={Plus} label={t("graph.zoomIn")} onClick={() => magnify(1.2)} />
          <IconButton icon={Maximize} label={t("graph.fit")} onClick={fit} />
        </div>
        <div className="graph-legend" aria-label={t("graph.allRelations")}>
          {relations.map((kind) => <button key={kind} className={`relation-${kind}`} aria-pressed={filter === kind} onClick={() => { setFilter(filter === kind ? "" : kind); fit(); }}>
            <i />{t(`graph.${kind}`)}</button>)}
        </div>
      </div>
      {details && current && <aside className="graph-inspector">
        <div className="graph-summary">
          <h3><KindBadge kind={current.kind} />{describe(current)}</h3>
          <p title={relativePath(root, current.path)}>{current.package || current.module}</p>
          <button type="button" className="button" onClick={() => jump(focus)}><CodePage />{t("graph.jump")}</button>
        </div>
        {inspector(true)}{inspector(false)}
        {!adjacent(true).length && !adjacent(false).length && <p className="empty">{t("graph.emptyLinks")}</p>}
      </aside>}
    </div>
    <div className="work-foot">
      <span>{t("graph.count", { shown: map.nodes.length, total: eligible.length, edges: slice.connections.length })}</span>
      {graph.skippedFiles > 0 && <span className="warn">{t("graph.skipped", { count: graph.skippedFiles })}</span>}
      <span className="space" /><span>{t(slice.clipped ? "graph.truncated" : "graph.hint")}</span>
    </div>
  </>;
}
