import type { IBuffer, IBufferLine } from "@xterm/xterm";

export interface Match { column: number; row: number; length: number }
export interface Matches { hits: Match[]; more: boolean }

interface Row {
  line: IBufferLine;
  row: number;
  text: string;
  start: number;
  cells?: number[];
}

// xterm.select counts cells, while a JS match is measured in UTF-16 code units.
// Allocate an offset table only for rows that actually matched and need it.
function column(row: Row, offset: number): number {
  if (!/[^ -~]/.test(row.text)) return offset;
  if (!row.cells) {
    row.cells = [];
    for (let x = 0; x < row.line.length && row.cells.length < row.text.length; x++) {
      const cell = row.line.getCell(x);
      if (!cell?.getWidth()) continue;
      const size = cell.getChars().length || 1;
      for (let i = 0; i < size; i++) row.cells.push(x);
    }
  }
  return row.cells[offset]!;
}

/** Search from the latest output back. Soft wraps don't insert newlines. */
export function findInTerminal(buffer: Pick<IBuffer, "length" | "getLine">, cols: number, query: string, matchCase: boolean, limit = 2000): Matches {
  const hits: Match[] = [];
  if (!query) return { hits, more: false };
  const literal = query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(literal, matchCase ? "gu" : "giu");
  for (let end = buffer.length - 1; end >= 0;) {
    let first = end;
    // A single line can wrap across the entire scrollback. Bound the temporary
    // text and cell tables, and read just enough overlap to finish a match.
    while (first > 0 && end - first < 63 && buffer.getLine(first)?.isWrapped) first--;
    const rows: Row[] = [];
    let logical = "";
    let owned = 0;
    for (let y = first; y <= end || logical.length - owned < query.length - 1; y++) {
      const line = buffer.getLine(y);
      if (!line || (y > end && !line.isWrapped)) break;
      // A wide character that moved to the next row can leave one empty cell.
      const next = buffer.getLine(y + 1);
      const tail = next?.isWrapped ? line.getCell(cols - 1) : undefined;
      const gap = tail?.getWidth() === 1 && !tail.getChars() && next?.getCell(0)?.getWidth() === 2;
      const text = line.translateToString(!next?.isWrapped, 0, gap ? cols - 1 : cols);
      rows.push({ row: y, line, text, start: logical.length });
      logical += text;
      if (y <= end) owned = logical.length;
    }
    end = first - 1;
    if (!logical) continue;
    pattern.lastIndex = 0;
    const found: Match[] = [];
    const newer = hits.at(-1);
    let at = 0;
    for (let match; (match = pattern.exec(logical));) {
      const start = match.index;
      if (start >= owned) break; // overlap belongs to the more recent block
      const last = start + match[0].length - 1;
      while (rows[at + 1] && rows[at + 1]!.start <= start) at++;
      const a = rows[at]!;
      while (rows[at + 1] && rows[at + 1]!.start <= last) at++;
      const b = rows[at]!;
      const x = column(a, start - a.start);
      const right = column(b, last - b.start);
      const length = (b.row - a.row) * cols + right + (b.line.getCell(right)?.getWidth() || 1) - x;
      // Consecutive repetitions may straddle a block boundary. Don't count
      // cells that already belong to a hit in the newer block.
      if (newer && x + length > (newer.row - a.row) * cols + newer.column) break;
      found.push({ column: x, row: a.row, length });
    }
    for (let i = found.length - 1; i >= 0; i--) {
      if (hits.length === limit) return { hits: hits.reverse(), more: true };
      hits.push(found[i]!);
    }
  }
  return { hits: hits.reverse(), more: false };
}
