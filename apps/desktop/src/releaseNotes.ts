// The notes of a release: headings, lists and paragraphs of simple Markdown,
// first in Chinese and then, below a heading `English`, in English.

export type Block =
  | { kind: "heading" | "text"; text: string }
  | { kind: "list"; items: string[] };

const ENGLISH = /^#{1,6}\s*English\s*$/im;

/** The part in the language of the app, or all there is. */
export function notesIn(language: "zh" | "en", notes: string): string {
  const [chinese = "", english] = notes.split(ENGLISH);
  return (language === "en" ? english ?? chinese : chinese).trim();
}

/** Only text comes out of this. Links keep their words, and lose their address. */
export function blocksOf(notes: string): Block[] {
  const blocks: Block[] = [];
  const plain = (text: string) => text.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1").replace(/(\*\*|__|`)(.+?)\1/g, "$2").trim();
  let isOpen = false;
  for (const line of notes.split(/\r?\n/)) {
    const [, marker] = /^\s*([-*+]|\d+[.)])\s+/.exec(line) ?? [];
    const last = blocks.at(-1);
    if (!line.trim()) isOpen = false;
    else if (marker) {
      const item = plain(line.replace(/^\s*(?:[-*+]|\d+[.)])\s+/, ""));
      if (last?.kind === "list") last.items.push(item);
      else blocks.push({ kind: "list", items: [item] });
      isOpen = true;
    } else if (/^#{1,6}\s/.test(line)) {
      blocks.push({ kind: "heading", text: plain(line.replace(/^#+\s+/, "")) });
      isOpen = false;
    } else if (isOpen && last) {
      // A line that was wrapped in the file.
      if (last.kind === "list") last.items.push(`${last.items.pop()} ${plain(line)}`);
      else last.text += ` ${plain(line)}`;
    } else {
      blocks.push({ kind: "text", text: plain(line) });
      isOpen = true;
    }
  }
  return blocks;
}
