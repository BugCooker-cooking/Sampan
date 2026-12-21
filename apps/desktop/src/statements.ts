// Which statements of a file are meant, for where the cursor is.

import type { SqlStatement } from "./bindings/SqlStatement";

/** What has to be known of a text. The editor has it, and so do tests. */
export interface Lines {
  lines: number;
  line(number: number): { from: number; to: number; text: string; number: number };
  lineAt(offset: number): { from: number; to: number; text: string; number: number };
}

type Place = Pick<SqlStatement, "from" | "to">;

/**
 * The statement the cursor is in, or else one nearby: on the same line, or
 * right below the comment one is in. With only one in the file, it is that one.
 */
export function statementAt<S extends Place>(all: readonly S[], doc: Lines, offset: number): S | null {
  // The semicolon belongs to it, as far as a person is concerned.
  const around = all.findLast((s) => s.from <= offset && offset <= s.to + 1) ?? null;
  if (around) return around;
  const line = doc.lineAt(offset);
  const before = all.findLast((s) => s.to < offset);
  if (before && before.to >= line.from) return before;
  const after = all.find((s) => s.from > offset);
  if (after && isRightAbove(doc, line.number, doc.lineAt(after.from).number)) return after;
  return all.length === 1 ? (all[0] ?? null) : null;
}

/** Whether there is no empty line from one line to another. */
function isRightAbove(doc: Lines, from: number, to: number): boolean {
  for (let n = from; n < to; n++) if (!doc.line(n).text.trim()) return false;
  return true;
}

/** Those that begin on a line. */
export function statementsOn<S extends Place>(all: readonly S[], line: { from: number; to: number }): S[] {
  let low = 0;
  let high = all.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if ((all[middle]?.from ?? 0) < line.from) low = middle + 1;
    else high = middle;
  }
  const found: S[] = [];
  for (let i = low; i < all.length; i++) {
    const statement = all[i];
    if (!statement || statement.from > line.to) break;
    found.push(statement);
  }
  return found;
}

/** A statement in one line, for a list. */
export const inOneLine = (sql: string, longest = 300): string => {
  const text = sql.slice(0, longest * 4).replace(/\s+/g, " ").trim();
  return text.length > longest || sql.length > longest * 4 ? `${text.slice(0, longest)}…` : text;
};

/** How long something has taken, as short as it can be said. */
export function durationOf(micros: number): string {
  const ms = micros / 1000;
  if (ms < 1) return "<1 ms";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds < 10 ? seconds.toFixed(1) : Math.round(seconds)} s`;
  return `${Math.floor(seconds / 60)} min ${Math.round(seconds % 60)} s`;
}
