import { expect, test } from "vitest";
import type { ClassGraph } from "./bindings/ClassGraph";
import { abbreviation, layout, neighborhood, VISIBLE_LIMIT } from "./classMap";

function fixture(count: number): ClassGraph {
  return {
    nodes: Array.from({ length: count }, (_, id) => ({
      name: "Service" + id, package: "app", test: false, kind: "class" as const,
      path: "/app/" + id, qualified: "app.Service" + id, module: "app", span: { line: 0, column: 0, endColumn: 1 },
    })),
    edges: Array.from({ length: count - 1 }, (_, i) => ({ from: i, to: i + 1, kind: "calls" as const, count: 1, sites: [] })),
    skippedFiles: 0,
  };
}

test("follows incoming and outgoing links and clips before positioning", () => {
  const graph = fixture(901);
  const ids = graph.nodes.map((_, i) => i);
  expect(neighborhood(ids, graph.edges, 400, "near").visible.sort()).toEqual([399, 400, 401]);
  expect(neighborhood(ids, graph.edges, 400, "far").visible.sort()).toEqual([398, 399, 400, 401, 402]);
  const overview = neighborhood(ids, graph.edges, 888, "all");
  expect(overview.visible).toHaveLength(VISIBLE_LIMIT);
  expect(overview.visible).toContain(888);
  expect(overview.clipped).toBe(true);
  expect(abbreviation("OrderServiceImpl")).toBe("osi");
});

test("layout is stable and leaves space for labels", () => {
  const graph = fixture(27);
  const slice = neighborhood(graph.nodes.map((_, i) => i), graph.edges, 0, "all");
  const result = layout(graph, slice);
  expect(result).toEqual(layout(graph, slice));
  for (const p of result.nodes) for (const q of result.nodes) {
    if (p.id === q.id) continue;
    expect(Math.abs(p.x - q.x) > (p.width + q.width) / 2 || Math.abs(p.y - q.y) > 65).toBe(true);
  }
});
