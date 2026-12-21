// Locations printed by command line tools. Merely printing a path does
// nothing. A click uses the same project file checks as the editor.
import type { IBuffer, IBufferRange } from "@xterm/xterm";

interface SourceLink {
  start: number;
  end: number;
  line: number;
  target: { path: string; column: number } | { className: string };
}

const frame = /([\w$.]+)\.[\w$<>]+\(([\w$]+\.java):([1-9]\d{0,8})\)/g;
const location = /(?::\[([1-9]\d{0,8}),([1-9]\d{0,8})\]|:([1-9]\d{0,8})(?::([1-9]\d{0,8}))?|#L([1-9]\d{0,8})(?:C([1-9]\d{0,8}))?)$/;
// Quoted paths can contain spaces. Code spans often include the position;
// wrappers around a path alone can be followed by a position too.
const token = /(?:^|[\s(<[=|,;])((?:["'\x60][^"'\x60\r\n]{1,2048}["'\x60](?::\[?\d+(?:[:,]\d+\]?)?|#L\d+(?:C\d+)?)?|[^\s"'<>()[\]\x60,;|]+(?:\[\d+,\d+\])?))/gu;

function projectPath(root: string, dir: string, name: string): string | null {
  if (!root || /[\u0000-\u001f\u007f]/.test(name)) return null;
  const windows = root.includes("\\");
  const slash = (s: string) => s.replaceAll("\\", "/");
  const base = slash(root).replace(/\/$/, "");
  // Rust tools on Windows often print the canonical drive path with a
  // verbatim prefix. Network shares and other device paths stay excluded.
  const value = windows ? slash(name).replace(/^\/\/\?\/(?=[a-z]:\/)/i, "") : slash(name);
  if (/^(?:\/\/|[a-z][a-z0-9+.-]*:\/\/)/i.test(value)) return null;
  const absolute = /^(?:[A-Z]:)?\//i.test(value);
  const path = absolute ? value : slash(dir).replace(/\/$/, "") + "/" + value;
  const prefix = path.slice(0, base.length + 1);
  if (windows ? prefix.toLowerCase() !== base.toLowerCase() + "/" : prefix !== base + "/") return null;
  const parts = path.slice(prefix.length).split("/").filter((part) => part !== "." && part !== "");
  if (parts.some((part) => part === ".." || /^\.git$/i.test(part) || part.includes(":"))) return null;
  if (!/\.[\p{L}\p{N}_-]{1,16}$/u.test(parts.at(-1) ?? "")) return null;
  const result = base + "/" + parts.join("/");
  return windows ? result.replaceAll("/", "\\") : result;
}

export function sourceLinks(text: string, root: string, dir: string = root): SourceLink[] {
  const found: SourceLink[] = [];
  for (const m of text.matchAll(frame)) {
    const end = m.index + m[0].length - 1;
    found.push({ start: end - (m[2]!.length + m[3]!.length + 1), end, line: Number(m[3]), target: { className: m[1]! } });
  }
  for (const match of text.matchAll(token)) {
    const raw = match[1]!.replace(/[.:!?。，]+$/, "");
    const start = match.index + match[0].length - match[1]!.length;
    const end = start + raw.length;
    if (raw.length > 2048 || found.some((other) => start < other.end && other.start < end)) continue;
    const value = raw.replace(/["'\x60]/g, "");
    const at = location.exec(value);
    const name = at ? value.slice(0, at.index) : value;
    if (!at && !/[\\/]/.test(name)) continue;
    const path = projectPath(root, dir, name);
    if (!path) continue;
    const line = Number(at?.[1] ?? at?.[3] ?? at?.[5] ?? 1);
    const column = Number(at?.[2] ?? at?.[4] ?? at?.[6] ?? 1);
    found.push({ start, end, line, target: { path, column } });
  }
  return found.sort((a, b) => a.start - b.start);
}

/** xterm counts screen cells. JavaScript counts UTF-16 code units. The
 * difference matters after CJK output, emoji and soft line breaks. */
export function terminalLine(buffer: Pick<IBuffer, "getLine">, row: number) {
  let first = row - 1;
  while (first > 0 && row - first <= 8 && buffer.getLine(first)?.isWrapped) first--;
  const positions: { x: number; y: number; width: number }[] = [];
  let text = "";
  for (let y = first; y < first + 10 && text.length < 8192; y++) {
    const line = buffer.getLine(y);
    if (!line || (y > first && !line.isWrapped)) break;
    const next = buffer.getLine(y + 1);
    for (let x = 0; x < line.length; x++) {
      const cell = line.getCell(x);
      if (!cell || !cell.getWidth()) continue;
      const chars = cell.getChars();
      // One blank cell may precede a wrapped wide character.
      if (!chars && x === line.length - 1 && next?.isWrapped && next.getCell(0)?.getWidth() === 2) break;
      const pos = { x: x + 1, y: y + 1, width: cell.getWidth() };
      text += chars || " ";
      while (positions.length < text.length) positions.push(pos);
    }
  }
  const range = (link: Pick<SourceLink, "start" | "end">): IBufferRange => {
    const a = positions[link.start]!, b = positions[link.end - 1]!;
    return { start: { x: a.x, y: a.y }, end: { x: b.x + b.width - 1, y: b.y } };
  };
  return { text, range };
}
