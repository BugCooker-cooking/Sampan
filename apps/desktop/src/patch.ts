// What a change does to a text: the new text, and the lines worth showing
// before somebody decides to make it.

import type { TextEdit } from "./bindings/TextEdit";

/** The edits are in order and count UTF-16 units of the old text, as in JavaScript. */
export function applyEdits(text: string, edits: readonly TextEdit[]): string {
  let out = "";
  let at = 0;
  for (const edit of edits) {
    out += text.slice(at, edit.from) + edit.text;
    at = edit.to;
  }
  return out + text.slice(at);
}

export interface PreviewLine {
  kind: "same" | "removed" | "added" | "gap";
  text: string;
}

const lineStart = (text: string, at: number) => text.lastIndexOf("\n", at - 1) + 1;

function lineEnd(text: string, at: number): number {
  const end = text.indexOf("\n", at);
  return end < 0 ? text.length : end;
}

/** Lines that are the same in both, in order. Short lists only. */
function lineDiff(old: string[], now: string[]): PreviewLine[] {
  const [n, m] = [old.length, now.length];
  // How many lines from `i` and `j` on stay the same, at most.
  const common = new Int32Array((n + 1) * (m + 1));
  const at = (i: number, j: number) => common[i * (m + 1) + j] ?? 0;
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) common[i * (m + 1) + j] = old[i] === now[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
  }
  const out: PreviewLine[] = [];
  let [i, j] = [0, 0];
  while (i < n || j < m) {
    if (i < n && j < m && old[i] === now[j]) {
      out.push({ kind: "same", text: old[i] ?? "" });
      [i, j] = [i + 1, j + 1];
    } else if (i < n && (j === m || at(i + 1, j) >= at(i, j + 1))) out.push({ kind: "removed", text: old[i++] ?? "" });
    else out.push({ kind: "added", text: now[j++] ?? "" });
  }
  return out;
}

/** Edits that are close together are shown in one piece. */
const NEAR = 3;
/** Beyond that, a part is too long to compare line by line. */
const LONG = 400;

/**
 * The lines around the edits: what goes, what comes, and `context` lines
 * that stay. Parts far apart are separated by a gap.
 */
export function previewLines(text: string, edits: readonly TextEdit[], context = 1): PreviewLine[] {
  if (edits.length === 0) return [];
  // Groups of edits with the lines they touch, in the old text.
  const groups: { from: number; to: number; edits: TextEdit[] }[] = [];
  for (const edit of edits) {
    const from = lineStart(text, edit.from);
    const to = lineEnd(text, edit.to);
    const last = groups.at(-1);
    const between = last ? text.slice(last.to, from).split("\n").length - 1 : 0;
    if (last && between <= NEAR) {
      last.to = Math.max(last.to, to);
      last.edits.push(edit);
    } else groups.push({ from, to, edits: [edit] });
  }
  const out: PreviewLine[] = [];
  const gap = () => out.at(-1)?.kind !== "gap" && out.push({ kind: "gap", text: "" });
  for (const group of groups) {
    const before = text.slice(group.from, group.to);
    const shifted = group.edits.map((edit) => ({ ...edit, from: edit.from - group.from, to: edit.to - group.from }));
    const after = applyEdits(before, shifted);
    const [old, now] = [before.split("\n"), after.split("\n")];
    const same = (line: string) => ({ kind: "same" as const, text: line });
    // Lines before and after the group, as context.
    const head = text.slice(0, group.from).split("\n").slice(0, -1).slice(-context);
    const tail = group.to < text.length ? text.slice(group.to + 1).split("\n").slice(0, context) : [];
    const lines = [
      ...head.map(same),
      ...(old.length + now.length > LONG
        ? [...old.map((line) => ({ kind: "removed" as const, text: line })), ...now.map((line) => ({ kind: "added" as const, text: line }))]
        : lineDiff(old, now)),
      ...tail.map(same),
    ];
    const changed = lines.map((line, i) => (line.kind === "same" ? -1 : i)).filter((i) => i >= 0);
    // What stays the same is only worth showing next to what changes.
    const near = (i: number) => changed.some((c) => Math.abs(c - i) <= context);
    if (out.length > 0) gap();
    lines.forEach((line, i) => (line.kind !== "same" || near(i) ? out.push(line) : gap()));
  }
  return trimEmpty(out);
}

/** Context that is empty says nothing. */
function trimEmpty(lines: PreviewLine[]): PreviewLine[] {
  const isEmpty = (line: PreviewLine | undefined) => line !== undefined && (line.kind === "gap" || (line.kind === "same" && line.text.trim() === ""));
  let [from, to] = [0, lines.length];
  while (from < to && isEmpty(lines[from])) from++;
  while (to > from && isEmpty(lines[to - 1])) to--;
  return lines.slice(from, to);
}

/** The lines a new file starts with. */
export const newFileLines = (edits: readonly TextEdit[]): PreviewLine[] =>
  applyEdits("", edits).replace(/\n$/, "").split("\n").map((text) => ({ kind: "added", text }));

/** Takes away the indentation that all lines have in common, so that the code starts on the left. */
export function dedent(lines: PreviewLine[]): PreviewLine[] {
  const indents = lines.filter((line) => line.kind !== "gap" && line.text.trim() !== "").map((line) => /^[ \t]*/.exec(line.text)?.[0].length ?? 0);
  const common = indents.length > 0 ? Math.min(...indents) : 0;
  return common === 0 ? lines : lines.map((line) => ({ ...line, text: line.text.slice(Math.min(common, /^[ \t]*/.exec(line.text)?.[0].length ?? 0)) }));
}
