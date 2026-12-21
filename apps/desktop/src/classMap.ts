// Deterministic placement for a small interactive slice of a larger graph.
// Keep file order and class identity separate from coordinates. Filtering
// happens before layout so drawing work never grows with the whole project.

import type { ClassEdge } from "./bindings/ClassEdge";
import type { ClassGraph } from "./bindings/ClassGraph";
import type { Relation } from "./bindings/Relation";

export type Depth = "all" | "near" | "far";
export interface Point { x: number; y: number }
export interface Vertex extends Point { id: number; width: number; radius: number }
export interface Connection { from: number; to: number; kinds: Relation[] }
export const VISIBLE_LIMIT = 80;

export function neighborhood(ids: number[], edges: ClassEdge[], focus: number, depth: Depth) {
  const eligible = new Set(ids);
  const links = new Map<number, Set<number>>();
  const add = (a: number, b: number) => {
    const set = links.get(a) ?? new Set<number>();
    set.add(b);
    links.set(a, set);
  };
  for (const e of edges) {
    if (!eligible.has(e.from) || !eligible.has(e.to)) continue;
    add(e.from, e.to);
    add(e.to, e.from);
  }
  const degree = (id: number) => links.get(id)?.size ?? 0;
  const rank = (a: number, b: number) => degree(b) - degree(a) || a - b;
  const candidates = new Set<number>();
  if (eligible.has(focus)) candidates.add(focus);
  if (depth === "all") {
    for (const id of [...ids].sort(rank)) candidates.add(id);
  } else {
    let group = [focus];
    for (let n = 0; n < (depth === "near" ? 1 : 2); n++) {
      const next = new Set<number>();
      for (const id of group) for (const other of links.get(id) ?? []) if (!candidates.has(other)) next.add(other);
      group = [...next].sort(rank);
      group.forEach((id) => candidates.add(id));
    }
  }
  const visible = [...candidates].slice(0, VISIBLE_LIMIT);
  if (depth === "all") visible.sort(rank);
  const included = new Set(visible);
  const pairs = new Map<string, Connection>();
  for (const { from, to, kind } of edges) {
    if (!included.has(from) || !included.has(to)) continue;
    const key = from + "/" + to;
    const edge = pairs.get(key) ?? { from, to, kinds: [] as Relation[] };
    if (!edge.kinds.includes(kind)) edge.kinds.push(kind);
    pairs.set(key, edge);
  }
  return { visible, connections: [...pairs.values()], degree, clipped: candidates.size > VISIBLE_LIMIT };
}

export function layout(graph: ClassGraph, slice: ReturnType<typeof neighborhood>) {
  const { visible, connections, degree } = slice;
  const points = new Map<number, Vertex>();
  const size = new Map<number, number>();
  const nodes = visible.map((id, i) => {
    const angle = i * 2.399963;
    const d = Math.sqrt(i) * 106;
    const width = Math.max(64, Math.min(190, (graph.nodes[id]?.name.length ?? 0) * 7.8 + 26));
    const radius = 12 + Math.min(8, Math.round(Math.sqrt(degree(id)) * 2.5));
    const point = { id, radius, width, x: d * Math.cos(angle), y: d * Math.sin(angle) * 0.75 };
    points.set(id, point);
    size.set(id, 1 + Math.sqrt(degree(id)) * 0.3);
    return point;
  });
  // Attraction along links and repulsion between nodes, followed by a
  // short collision pass with no springs so labels have room to breathe.
  for (let tick = 0; tick < 155; tick++) {
    const alpha = Math.max(0, 1 - tick / 130);
    if (alpha) {
      for (const p of nodes) {
        p.x *= 1 - 0.024 * alpha;
        p.y *= 1 - 0.033 * alpha;
      }
      for (const { from, to } of connections) {
        const a = points.get(from)!;
        const b = points.get(to)!;
        const dx = b.x - a.x;
        const dy = b.y - a.y;
        const d = Math.max(0.1, Math.hypot(dx, dy));
        const force = ((d - 165) / d) * 0.075 * alpha;
        a.x += dx * force / size.get(from)!;
        a.y += dy * force / size.get(from)!;
        b.x -= dx * force / size.get(to)!;
        b.y -= dy * force / size.get(to)!;
      }
    }
    for (let i = 0; i < nodes.length; i++) {
      const a = nodes[i]!;
      for (let j = i + 1; j < nodes.length; j++) {
        const b = nodes[j]!;
        const dx = b.x - a.x || 0.001;
        const dy = b.y - a.y || 0.001;
        const d = Math.max(2, Math.hypot(dx, dy));
        const force = Math.min(0.3, 1000 / (d * d * d)) * 36 * alpha;
        const gapX = (a.width + b.width) / 2 + 15 - Math.abs(dx);
        const gapY = 89 - Math.abs(dy);
        let x = dx * Math.min(0.3, force);
        let y = dy * Math.min(0.3, force);
        if (gapX > 0 && gapY > 0) {
          if (gapX < gapY) x += Math.sign(dx) * gapX * 0.51;
          else y += Math.sign(dy) * gapY * 0.51;
        }
        a.x -= x;
        b.x += x;
        a.y -= y;
        b.y += y;
      }
    }
  }
  const left = Math.min(0, ...nodes.map((p) => p.x - p.width / 2)) - 33;
  const right = Math.max(0, ...nodes.map((p) => p.x + p.width / 2)) + 33;
  const top = Math.min(0, ...nodes.map((p) => p.y - p.radius)) - 44;
  const bottom = Math.max(0, ...nodes.map((p) => p.y + p.radius)) + 62;
  const center = { x: (left + right) / 2, y: (bottom + top) / 2 };
  for (const point of points.values()) {
    point.x -= center.x;
    point.y -= center.y;
  }
  return { nodes, points, width: right - left, height: bottom - top };
}

export function abbreviation(name: string) {
  return Array.from(name).filter((c) => /[A-Z0-9]/.test(c)).join("").toLowerCase();
}
