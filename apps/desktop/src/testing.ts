// Tests: how they went, and running them again.

import { create } from "zustand";
import type { Again } from "./bindings/Again";
import type { RunInfo } from "./bindings/RunInfo";
import type { TestNode } from "./bindings/TestNode";
import type { TestRequest } from "./bindings/TestRequest";
import type { TestState } from "./bindings/TestState";
import type { TestSummary } from "./bindings/TestSummary";
import { showRun } from "./debugging";
import { open, openLocation, saveBeforeLaunch } from "./editor/documents";
import { call } from "./host/api";
import { t } from "./i18n";
import { forgetRun, refreshConfigurations, stopAndWait } from "./running";
import { get, projectId, set, toast } from "./state";

/** The tests of a run. What is inside is changed in place, but the object is a new one then. */
export interface Tree {
  nodes: Map<number, TestNode>;
  children: Map<number, number[]>;
  summary: TestSummary;
}

/** What somebody has chosen to see of a tree. */
export interface TreeView {
  selected: number;
  /** Nodes that are not open or closed on their own accord. */
  open: ReadonlyMap<number, boolean>;
}

interface TestStore {
  trees: Record<number, Tree>;
  views: Record<number, TreeView>;
  /** How tests went the last time. A new object whenever something has changed. */
  last: { of: Map<string, TestState> };
}

const fresh = (): TestStore => ({ trees: {}, views: {}, last: { of: new Map() } });
export const useTests = create<TestStore>()(fresh);
const tests = useTests.getState;
export const resetTests = () => useTests.setState(fresh(), true);

const noView: TreeView = { selected: 0, open: new Map() };
export const viewOf = (store: TestStore, run: number): TreeView => store.views[run] ?? noView;

const testKey = (className: string, method: string) => `${className}#${method}`;
export const lastState = (className: string, method: string): TestState | undefined => tests().last.of.get(testKey(className, method));

export const isBad = (state: TestState) => state === "failed" || state === "broken";

/** Takes over what has changed. */
export function apply(tree: Tree, nodes: readonly TestNode[], last: Map<string, TestState>): void {
  for (const node of nodes) {
    if (!tree.nodes.has(node.id)) {
      const siblings = tree.children.get(node.parent);
      if (siblings) siblings.push(node.id);
      else tree.children.set(node.parent, [node.id]);
    }
    tree.nodes.set(node.id, node);
    const above = tree.nodes.get(node.parent);
    // One of many ways in which a method is called does not speak for it.
    const isPart = above?.className === node.className && above.method === node.method;
    if (node.className && !isPart && node.state !== "waiting") last.set(testKey(node.className, node.method), node.state);
  }
}

export function testsChanged(run: number, nodes: readonly TestNode[], summary: TestSummary): void {
  if (!get().runs.some((other) => other.id === run)) return;
  useTests.setState((s) => {
    const known = s.trees[run];
    const tree: Tree = { nodes: known?.nodes ?? new Map(), children: known?.children ?? new Map(), summary };
    apply(tree, nodes, s.last.of);
    const view = viewOf(s, run);
    // The first thing that goes wrong is what one wants to see.
    const wrong = view.selected === 0 ? nodes.find((node) => isBad(node.state) && !tree.children.has(node.id)) : undefined;
    return {
      trees: { ...s.trees, [run]: tree },
      last: { of: s.last.of },
      ...(wrong && { views: { ...s.views, [run]: { ...view, selected: wrong.id } } }),
    };
  });
}

/** Tells those who were not watching how it went. */
export function testsEnded(run: RunInfo): void {
  const { bottom, activeRun } = get();
  const summary = tests().trees[run.id]?.summary;
  if (!summary || summary.total === 0 || bottom === "debug" || (bottom === "run" && activeRun === run.id)) return;
  const { total, failed } = summary;
  const show = { label: t("tests.show"), run: () => showTestRun(run) };
  toast(failed > 0 ? t("tests.someFailed", { name: run.title, failed, total }) : t("tests.allPassed", { name: run.title, total }), failed > 0, show, "tests");
}

/** Asks for the trees of runs that were there before this window. */
export async function findTests(): Promise<void> {
  const project = projectId();
  for (const run of get().runs.filter((r) => r.tests)) {
    const tree = await call("tests.tree", { project, run: run.id }).catch(() => null);
    if (project !== projectId()) return;
    if (tree) testsChanged(run.id, tree.nodes, tree.summary);
  }
}

export function dropTests(run: number): void {
  useTests.setState((s) => {
    const { [run]: _tree, ...trees } = s.trees;
    const { [run]: _view, ...views } = s.views;
    return { trees, views };
  });
}

export const changeView = (run: number, change: Partial<TreeView>) =>
  useTests.setState((s) => ({ views: { ...s.views, [run]: { ...viewOf(s, run), ...change } } }));

// ---- the tree -----------------------------------------------------------------

export interface TestRow {
  node: TestNode;
  depth: number;
  /** `null` if there is nothing inside. */
  isOpen: boolean | null;
}

export interface Filter {
  passed: boolean;
  skipped: boolean;
  /** The slowest first. */
  byTime: boolean;
}

/** Small trees are open. Of large ones, only what has failed. */
const FEW = 40;

export function rowsOf(tree: Tree, opened: ReadonlyMap<number, boolean>, filter: Filter): TestRow[] {
  const rows: TestRow[] = [];
  const isHidden = ({ state }: TestNode) => (state === "passed" && !filter.passed) || (state === "skipped" && !filter.skipped);
  const add = (parent: number, depth: number) => {
    let nodes = (tree.children.get(parent) ?? []).flatMap((id) => tree.nodes.get(id) ?? []).filter((node) => !isHidden(node));
    if (filter.byTime) nodes = nodes.sort((a, b) => (b.millis ?? -1) - (a.millis ?? -1));
    for (const node of nodes) {
      const hasMore = tree.children.has(node.id);
      const isOpen = hasMore && (opened.get(node.id) ?? (tree.nodes.size <= FEW || node.state !== "passed" && node.state !== "skipped" && node.state !== "waiting"));
      rows.push({ node, depth, isOpen: hasMore ? isOpen : null });
      if (isOpen) add(node.id, depth + 1);
    }
  };
  add(0, 0);
  return rows;
}

/** Whether a node is another one or inside of it. 0 contains everything. */
export function isInside(run: number, node: number, other: number): boolean {
  const nodes = tests().trees[run]?.nodes;
  for (let at = node; at !== other; at = nodes?.get(at)?.parent ?? 0) if (at === 0) return false;
  return true;
}

/** The next test that has failed, from top to bottom. */
export function nextFailure(tree: Tree, from: number, by: 1 | -1): number | null {
  const found: number[] = [];
  const add = (parent: number) => {
    for (const id of tree.children.get(parent) ?? []) {
      const node = tree.nodes.get(id);
      const inside = tree.children.get(id);
      const isSource = node && isBad(node.state) && !inside?.some((child) => isBad(tree.nodes.get(child)?.state ?? "passed"));
      if (id === from || isSource) found.push(id);
      add(id);
    }
  };
  add(0);
  const at = found.indexOf(from);
  return (at < 0 ? found.at(by > 0 ? 0 : -1) : found[at + by]) ?? null;
}

// ---- running --------------------------------------------------------------------

/** How many runs of tests are kept besides the new one. */
const KEPT = 4;
const same = (a: TestRequest | null, b: TestRequest | null) => a !== null && JSON.stringify(a) === JSON.stringify(b);

function showTestRun(run: RunInfo): void {
  if (run.debug) {
    showRun(run.id);
    set({ bottom: "debug" });
  } else set({ activeRun: run.id, bottom: "run" });
}

async function start(debug: boolean, begin: (debug: boolean) => Promise<RunInfo>): Promise<void> {
  const run = await begin(debug);
  if (run.project !== projectId()) return;
  const old = get().runs.filter((other) => other.tests && other.id !== run.id && other.state === "exited");
  const isSame = (other: RunInfo) => same(other.tests, run.tests) || (run.config !== null && other.config === run.config);
  const surplus = old.filter((other) => !isSame(other)).slice(0, -KEPT);
  for (const other of old) if (isSame(other) || surplus.includes(other)) forgetRun(other.id);
  showTestRun(run);
  // Tests from the gutter have a configuration now, and it is the chosen one.
  await refreshConfigurations();
}

const stopSame = (request: TestRequest) =>
  Promise.all(get().runs.filter((run) => run.state !== "exited" && same(run.tests, request)).map((run) => stopAndWait(run.id)));

let launchingRelated = false;
export async function runRelated(selection: TestRequest[], current: () => boolean): Promise<void> {
  if (launchingRelated || !selection.length) return;
  launchingRelated = true;
  try {
    const project = projectId();
    if (!await saveBeforeLaunch(project)) return;
    if (!current()) return toast(t("impact.outdated"), true);
    await start(false, () => call("tests.related", { project, selection }));
  } finally {
    launchingRelated = false;
  }
}

export async function runTests(request: TestRequest, debug = false): Promise<void> {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  await stopSame(request);
  if (project !== projectId()) return;
  await start(debug, (debug) => call("tests.run", { project, ...request, debug }));
}

export async function runTestsAgain(run: RunInfo, what: Again, debug = run.debug): Promise<void> {
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  if (what.kind !== "node") await stopSame(run.tests!);
  if (project !== projectId()) return;
  await start(debug, (debug) => call("tests.again", { project, run: run.id, what, debug }));
}

/** Runs the tests of a file, or all in a folder. */
export async function runPath(path: string, isFolder: boolean, debug: boolean): Promise<void> {
  if (isFolder) return runTests({ path, tests: [] }, debug);
  const project = projectId();
  if (!await saveBeforeLaunch(project)) return;
  const { text } = await call("fs.read", { project, path });
  const marks = await call("tests.marks", { project, path, text });
  if (project !== projectId()) return;
  const classes = marks.filter((mark) => mark.method === "");
  // Classes inside of others are run with them.
  const outer = classes.filter((mark) => !classes.some((other) => other !== mark && mark.className.startsWith(`${other.className}$`)));
  if (outer.length === 0) return toast(t("error.noTests"));
  await runTests({ path, tests: outer.map(({ className }) => ({ className, method: "", params: "" })) }, debug);
}

/** Goes to the line that has failed, or else to the test. */
export async function openTest(run: number, node: TestNode): Promise<void> {
  if (node.place) {
    const { path, line } = node.place;
    return open({ path, libraryType: null, span: { line, column: 0, endColumn: 0 } });
  }
  if (node.className) await openLocation(await call("tests.source", { project: projectId(), run, node: node.id }));
}

// ---- classes and their tests ------------------------------------------------------

export async function goToTest(path: string): Promise<void> {
  const { isTest, found, proposal } = await call("tests.counterpart", { project: projectId(), path });
  const create = proposal && { label: t("tests.create"), run: () => set({ dialog: { kind: "newTest", path, proposal } }) };
  const [first] = found;
  if (!first) {
    if (create) create.run();
    else toast(t("tests.noSubject"));
  } else if (found.length === 1) await openLocation(first);
  else set({ dialog: { kind: "locations", title: t(isTest ? "tests.subjects" : "tests.testsOf"), locations: found, extra: create ?? undefined } });
}

export const seconds = (millis: number): string => {
  if (millis < 1000) return `${millis} ms`;
  if (millis < 60_000) return `${(millis / 1000).toFixed(millis < 10_000 ? 2 : 1)} s`;
  return `${Math.floor(millis / 60_000)} min ${Math.round((millis % 60_000) / 1000)} s`;
};
