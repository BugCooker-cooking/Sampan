// Display the declarations from the Java outline beside the exact hunks
// shown by CodeMirror. Lines here, like the outline, start at zero.
import type { Chunk } from "@codemirror/merge";
import type { Text } from "@codemirror/state";
import type { OutlineItem } from "../bindings/OutlineItem";

export interface ReviewLink {
  label: string;
  kind: OutlineItem["kind"];
  line: number;
  deleted: boolean;
  declaration?: OutlineItem["span"];
}

export interface ChangedLines {
  first: number;
  last: number;
  target: number;
  deleted: boolean;
}

export function changedLines(chunks: readonly Chunk[], before: Text, after: Text): ChangedLines[] {
  const line = (doc: Text, offset: number) => doc.lineAt(Math.min(doc.length, offset)).number - 1;
  return chunks.map((chunk) => {
    const target = line(after, chunk.fromB);
    if (chunk.fromB === chunk.toB) return { first: line(before, chunk.fromA), last: line(before, chunk.endA), target, deleted: true };
    return { first: target, last: line(after, chunk.endB), target, deleted: false };
  });
}

/** One jump per declaration, in document order. A change inside a method
 * should lead to that method, without also listing its enclosing classes. */
export function reviewLinks(ranges: ChangedLines[], after: readonly OutlineItem[], before: readonly OutlineItem[]): ReviewLink[] {
  const links = new Map<string, ReviewLink>();
  const surviving = new Map<string, OutlineItem>();
  const hasDeletions = ranges.some((r) => r.deleted);
  function add(items: readonly OutlineItem[], deleted: boolean) {
    const changed = ranges.filter((r) => r.deleted === deleted);
    const owners: string[] = [];
    let index = 0;
    for (const item of items) {
      if ((index >= changed.length && (deleted || !hasDeletions)) || links.size >= 80) break;
      owners.length = item.depth;
      owners.push(item.name);
      const label = owners.join(".");
      if (!deleted && hasDeletions) surviving.set(label, item);
      while (changed[index] && changed[index]!.last < item.span.line) index++;
      const range = changed[index];
      if (!range || range.first > item.lastLine) continue;
      if (item.kind !== "method" && item.kind !== "field" && range.first > item.span.line) continue;
      // Removing a statement does not mean the whole method was removed.
      const other = surviving.get(label);
      const current = !deleted ? item : other && other.kind === item.kind &&
        other.span.line <= range.target && range.target <= other.lastLine ? other : undefined;
      if (!links.has(label)) links.set(label, {
        label, kind: item.kind, line: deleted ? range.target : Math.max(range.first, item.span.line),
        deleted: !current, declaration: current?.span,
      });
    }
  }
  add(after, false);
  add(before, true);
  return [...links.values()].sort((a, b) => a.line - b.line);
}
