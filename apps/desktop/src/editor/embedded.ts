// Finds the SQL that is written between other things: between the tags of a
// mapper file, and in the strings of annotations.

import { syntaxTree } from "@codemirror/language";
import type { EditorState } from "@codemirror/state";
import { highlightTree, type Highlighter } from "@lezer/highlight";

/** What the colours of SQL are found with. */
export interface SqlParser {
  parse(text: string): Parameters<typeof highlightTree>[0];
}

/** A part of a statement. */
interface Part {
  from: number;
  to: number;
  /** What is around it has a colour of its own, which this does not have. */
  isInText: boolean;
}

export interface Mark {
  from: number;
  to: number;
  look: string;
}

type Node = ReturnType<typeof syntaxTree>["topNode"];

const elements = /^(select|insert|update|delete|sql)$/;
const annotations = /^(Select|Insert|Update|Delete)$/;
/** What the program puts in. The `}` may be missing yet. */
const places = /[#$]\{[^}\n"<]*\}?/g;

const nameOf = (state: EditorState, node: Node | null | undefined) => (node ? state.sliceDoc(node.from, node.to) : "");

/** The text between the tags of a statement. */
function partsOfElement(state: EditorState, { from, to }: Node): Part[] {
  const parts: Part[] = [];
  syntaxTree(state).iterate({
    from, to,
    enter(node) {
      if (node.from < from || node.to > to) return;
      if (node.name === "Text") parts.push({ from: node.from, to: node.to, isInText: false });
      if (node.name !== "Cdata") return;
      const end = node.to - (state.sliceDoc(node.to - 3, node.to) === "]]>" ? 3 : 0);
      parts.push({ from: node.from + 9, to: end, isInText: true });
    },
  });
  return parts;
}

/** What is between the quotes of an annotation, without tags and escaped characters. */
function partsOfAnnotation(state: EditorState, { from, to }: Node): Part[] {
  const parts: Part[] = [];
  let hasTags = false;
  syntaxTree(state).iterate({
    from, to,
    enter(node) {
      if (node.name !== "StringLiteral" && node.name !== "TextBlock") return;
      const text = state.sliceDoc(node.from, node.to);
      const quotes = node.name === "TextBlock" ? 3 : 1;
      if (parts.length === 0) hasTags = /^"+\s*<script>/.test(text);
      const other = hasTags ? /\\.|<[^<>]*>/g : /\\./g;
      const end = text.length - (text.length > quotes && text.endsWith('"') ? quotes : 0);
      let done = quotes;
      const add = (until: number) => void (done < until && parts.push({ from: node.from + done, to: node.from + until, isInText: true }));
      for (const match of text.slice(0, end).matchAll(other)) {
        if (match.index < done) continue;
        add(match.index);
        done = match.index + match[0].length;
      }
      add(end);
      return false;
    },
  });
  return parts;
}

/** The statements that one can see some of. */
function statementsIn(state: EditorState, isJava: boolean, from: number, to: number): Part[][] {
  const found: Part[][] = [];
  syntaxTree(state).iterate({
    from, to,
    enter(ref) {
      if (ref.name !== (isJava ? "Annotation" : "Element")) return;
      const { node } = ref;
      const isOne = isJava ? annotations.test(nameOf(state, node.getChild("Identifier"))) : elements.test(nameOf(state, node.firstChild?.getChild("TagName")));
      if (!isOne) return;
      found.push((isJava ? partsOfAnnotation : partsOfElement)(state, node));
      return false;
    },
  });
  return found.filter((parts) => parts.length > 0);
}

/** Cuts the places for values out of the parts of a statement. */
function withoutPlaces(state: EditorState, parts: readonly Part[]): { parts: Part[]; marks: Mark[] } {
  const left: Part[] = [];
  const marks: Mark[] = [];
  for (const part of parts) {
    let { from } = part;
    for (const { index, 0: text } of state.sliceDoc(part.from, part.to).matchAll(places)) {
      const start = part.from + index;
      if (from < start) left.push({ ...part, from, to: start });
      from = start + text.length;
      marks.push({ from: start, to: from, look: "cm-place" });
    }
    if (from < part.to) left.push({ ...part, from });
  }
  return { parts: left, marks };
}

/** What is between two parts keeps its length, but is no SQL. */
const blank = (text: string) => text.replace(/[^\n]/g, " ");

function coloursOf(state: EditorState, all: readonly Part[], parser: SqlParser, look: Highlighter): Mark[] {
  const { parts, marks } = withoutPlaces(state, all);
  const start = parts[0]?.from ?? 0;
  let text = "";
  for (const { from, to } of parts) text += blank(state.sliceDoc(start + text.length, from)) + state.sliceDoc(from, to);
  const tokens: Mark[] = [];
  highlightTree(parser.parse(text), look, (from, to, classes) => void tokens.push({ from: start + from, to: start + to, look: classes }));
  let next = 0;
  for (const part of parts) {
    let done = part.from;
    const plainTo = (to: number) => {
      if (part.isInText && done < to) marks.push({ from: done, to, look: "cm-sql" });
    };
    for (let token = tokens[next]; token && token.from < part.to; token = tokens[next]) {
      const [from, to] = [Math.max(token.from, done), Math.min(token.to, part.to)];
      if (from < to) {
        plainTo(from);
        marks.push({ from, to, look: token.look });
        done = to;
      }
      // Some begin in one part and end in another.
      if (token.to > part.to) break;
      next += 1;
    }
    plainTo(part.to);
  }
  return marks;
}

/** The colours of all SQL that one can see. They do not overlap. */
export function coloursIn(state: EditorState, isJava: boolean, seen: readonly { from: number; to: number }[], parser: SqlParser, look: Highlighter): Mark[] {
  const marks: Mark[] = [];
  let done = -1;
  for (const { from, to } of seen) {
    for (const parts of statementsIn(state, isJava, from, to)) {
      const start = parts[0]?.from ?? 0;
      // A long one can be seen in two places.
      if (start <= done) continue;
      done = start;
      marks.push(...coloursOf(state, parts, parser, look));
    }
  }
  return marks.sort((a, b) => a.from - b.from);
}
