import { expect, test } from "vitest";
import type { GitChange } from "./bindings/GitChange";
import type { GitChangeKind } from "./bindings/GitChangeKind";
import type { GitRepository } from "./bindings/GitRepository";
import { arrange, type Line } from "./changes";

const change = (path: string, kind: GitChangeKind = "modified"): GitChange => ({ path, kind, from: null, conflict: null });
const repository = (root: string, changes: GitChange[]): GitRepository => ({
  root, name: root, refs: "", trouble: null,
  status: { branch: "main", commit: null, upstream: null, operation: null, changes, ignored: [], stashes: 0 },
});
const draw = (lines: Line[]) => lines.map((line) => {
  if (line.kind === "repository") return line.repo.name;
  if (line.kind === "group") return `[${line.group} ${line.changes.length}]`;
  return `${"  ".repeat(line.depth)}${line.kind === "folder" ? `${line.name}/ ${line.changes.length}` : line.change.path}`;
});

const files = [change("README.md"), change("a/b/One.java"), change("a/b/c/Two.java"), change("x/y/z.txt", "untracked"), change("pom.xml", "conflict")];

test("what needs a decision comes first", () => {
  expect(draw(arrange([repository("/p", files)], new Set(), false))).toEqual([
    "[conflict 1]", "pom.xml", "[changed 3]", "README.md", "a/b/One.java", "a/b/c/Two.java", "[untracked 1]", "x/y/z.txt",
  ]);
});

test("folders without anything else are joined", () => {
  expect(draw(arrange([repository("/p", files)], new Set(["/p\nconflict"]), true))).toEqual([
    "[conflict 1]",
    "[changed 3]", "a/b/ 2", "  c/ 1", "    a/b/c/Two.java", "  a/b/One.java", "README.md",
    "[untracked 1]", "x/y/ 1", "  x/y/z.txt",
  ]);
});

test("several repositories have names", () => {
  const lines = arrange([repository("/p", [change("a")]), repository("/p/lib", [])], new Set(["/p\nchanged"]), false);
  expect(draw(lines)).toEqual(["/p", "[changed 1]", "/p/lib"]);
});
