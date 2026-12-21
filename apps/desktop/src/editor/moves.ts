// Selecting, moving and completing code with the keys, as in IDEA. Everything
// here only looks at the text and its syntax tree, and asks nobody.

import { moveLineDown, moveLineUp } from "@codemirror/commands";
import { getIndentUnit, indentString, syntaxTree } from "@codemirror/language";
import { selectSelectionMatches } from "@codemirror/search";
import { Annotation, type ChangeSpec, EditorSelection, type EditorState, type SelectionRange, type StateCommand, StateField } from "@codemirror/state";

type Node = ReturnType<typeof syntaxTree>["topNode"];

interface Part {
  from: number;
  to: number;
}

// ---- wider and narrower selections ---------------------------------------------

const pairs: Record<string, string> = { "(": ")", "[": "]", "{": "}", '"': '"', "'": "'", "`": "`", "<": ">" };

/** What is between the brackets or quotes of a node, without the space around it. */
function insideOf(state: EditorState, { from, to }: Part): Part | null {
  const text = state.sliceDoc(from, to);
  const quotes = text.startsWith('"""') ? 3 : 1;
  if (text.length < 2 * quotes || pairs[text.charAt(0)] !== text.at(-1)) return null;
  const inner = text.slice(quotes, -quotes);
  const start = inner.search(/\S/);
  if (start < 0) return null;
  return { from: from + quotes + start, to: from + quotes + inner.trimEnd().length };
}

/** The next larger part of the code around a selection: a word, an expression, a statement, what a block holds… */
export function wider(state: EditorState, range: Part): Part {
  const candidates: Part[] = [];
  const word = state.wordAt(range.from);
  if (word) candidates.push(word);
  for (const side of [1, -1] as const) {
    let node: Node | null = syntaxTree(state).resolveInner(side === 1 ? range.from : range.to, side);
    for (; node; node = node.parent) {
      if (node.from > range.from || node.to < range.to) continue;
      const part = { from: node.from, to: Math.min(node.to, state.doc.length) };
      const inside = insideOf(state, part);
      if (inside) candidates.push(inside);
      candidates.push(part);
    }
  }
  const line = state.doc.lineAt(range.from);
  candidates.push({ from: line.from + (/^\s*/.exec(line.text)?.[0].length ?? 0), to: line.to }, { from: 0, to: state.doc.length });
  const size = (part: Part) => part.to - part.from;
  return candidates
    .filter((part) => part.from <= range.from && part.to >= range.to && size(part) > size(range))
    .reduce((best, part) => (size(part) < size(best) ? part : best), { from: 0, to: state.doc.length });
}

const widened = Annotation.define<"more" | "less">();

/** The selections one came from, to get back to them. Anything else that moves the cursor forgets them. */
export const widening = StateField.define<readonly EditorSelection[]>({
  create: () => [],
  update(past, tr) {
    const how = tr.annotation(widened);
    if (how === "more") return [...past, tr.startState.selection];
    if (how === "less") return past.slice(0, -1);
    return tr.docChanged || tr.selection ? [] : past;
  },
});

export const extendSelection: StateCommand = ({ state, dispatch }) => {
  const ranges = state.selection.ranges.map((range) => {
    const { from, to } = wider(state, range);
    return EditorSelection.range(from, to);
  });
  const selection = EditorSelection.create(ranges, state.selection.mainIndex);
  if (selection.eq(state.selection)) return false;
  dispatch(state.update({ selection, annotations: widened.of("more"), userEvent: "select" }));
  return true;
};

export const shrinkSelection: StateCommand = ({ state, dispatch }) => {
  const before = state.field(widening, false)?.at(-1);
  if (!before) return false;
  dispatch(state.update({ selection: before, annotations: widened.of("less"), userEvent: "select", scrollIntoView: true }));
  return true;
};

// ---- several cursors --------------------------------------------------------------

/** Takes back the part that was added last. */
export const unselectOccurrence: StateCommand = ({ state, dispatch }) => {
  const { ranges, mainIndex } = state.selection;
  if (ranges.length < 2) return false;
  const left = ranges.filter((_, i) => i !== mainIndex);
  dispatch(state.update({ selection: EditorSelection.create(left, Math.max(0, mainIndex - 1)), userEvent: "select", scrollIntoView: true }));
  return true;
};

/** Selects the word at the cursor wherever it is. */
export const selectAllOccurrences: StateCommand = (target) => {
  const { state } = target;
  const word = state.selection.main.empty ? state.wordAt(state.selection.main.head) : null;
  if (state.selection.main.empty && !word) return false;
  let now = state;
  if (word) target.dispatch(state.update({ selection: EditorSelection.single(word.from, word.to) }));
  if (word) now = state.update({ selection: EditorSelection.single(word.from, word.to) }).state;
  return selectSelectionMatches({ state: now, dispatch: target.dispatch });
};

// ---- lines --------------------------------------------------------------------------

/** What stands between two lines that become one, and what the second one loses at its start. */
export function glue(first: string, second: string): { between: string; drop: number } {
  const [a, b] = [first.trim(), second.trim()];
  // A comment goes on as the same comment.
  const mark = a.startsWith("//") ? /^\/\/\s*/ : a.startsWith("*") || a.startsWith("/*") ? /^\*(?!\/)\s*/ : null;
  const drop = mark?.exec(b)?.[0].length ?? 0;
  const rest = b.slice(drop);
  const close = !a || !rest || /[([.!]$/.test(a) || /^[)\].,;]/.test(rest);
  return { between: close ? "" : " ", drop };
}

export const joinLines: StateCommand = ({ state, dispatch }) => {
  const changes: ChangeSpec[] = [];
  const cursors: SelectionRange[] = [];
  let done = 0;
  for (const range of state.selection.ranges) {
    const first = state.doc.lineAt(range.from).number;
    const last = Math.max(first + 1, state.doc.lineAt(range.to).number);
    for (let n = Math.max(first, done); n < last && n < state.doc.lines; n++) {
      const [line, next] = [state.doc.line(n), state.doc.line(n + 1)];
      const { between, drop } = glue(line.text, next.text);
      const from = line.from + line.text.trimEnd().length;
      const lead = next.text.length - next.text.trimStart().length;
      changes.push({ from, to: next.from + lead + drop, insert: between });
      if (n === first) cursors.push(EditorSelection.cursor(from));
      done = n + 1;
    }
  }
  if (changes.length === 0) return false;
  const set = state.changes(changes);
  const selection = EditorSelection.create(cursors.map((range) => EditorSelection.cursor(set.mapPos(range.head, -1))));
  dispatch(state.update({ changes: set, selection, userEvent: "delete.join", scrollIntoView: true }));
  return true;
};

export const sortLines: StateCommand = ({ state, dispatch }) => {
  const { from, to } = state.selection.main;
  const [first, last] = [state.doc.lineAt(from), state.doc.lineAt(to)];
  // A selection that ends at the start of a line does not mean that line.
  const end = last.from === to && last.number > first.number ? state.doc.line(last.number - 1) : last;
  if (end.number === first.number) return false;
  const text = state.sliceDoc(first.from, end.to);
  const sorted = text.split("\n").sort((a, b) => a.localeCompare(b)).join("\n");
  if (sorted === text) return false;
  dispatch(state.update({ changes: { from: first.from, to: end.to, insert: sorted }, selection: EditorSelection.range(first.from, end.to), userEvent: "input.sort" }));
  return true;
};

/** Capitals, or small letters if there are only capitals. Without a selection, the word at the cursor. */
export const toggleCase: StateCommand = ({ state, dispatch }) => {
  const parts = state.selection.ranges.map((range) => (range.empty ? state.wordAt(range.head) : range)).filter((part) => part !== null);
  const text = parts.map((part) => state.sliceDoc(part.from, part.to)).join("");
  if (!text) return false;
  const isUpper = text === text.toUpperCase();
  const changes = parts.map(({ from, to }) => {
    const part = state.sliceDoc(from, to);
    return { from, to, insert: isUpper ? part.toLowerCase() : part.toUpperCase() };
  });
  // Where nothing gets longer, as `ß` would, the cursor stays in the word.
  const isSame = changes.every(({ from, to, insert }) => insert.length === to - from);
  dispatch(state.update({ changes, selection: isSame ? state.selection : undefined, userEvent: "input.case" }));
  return true;
};

const indentAt = (text: string) => /^\s*/.exec(text)?.[0] ?? "";

/** A new line above the one with the cursor. */
export const startLineBefore: StateCommand = ({ state, dispatch }) => {
  const line = state.doc.lineAt(state.selection.main.head);
  const indent = indentAt(line.text);
  dispatch(state.update({ changes: { from: line.from, insert: `${indent}\n` }, selection: EditorSelection.cursor(line.from + indent.length), userEvent: "input", scrollIntoView: true }));
  return true;
};

// ---- completing a statement -----------------------------------------------------------

/** Reads a line of Java: where its code ends, and what is still open there. */
export function unfinished(text: string): { end: number; missing: string } {
  const open: string[] = [];
  let quote = "";
  let end = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text.charAt(i);
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = "";
    } else if (c === "/" && text[i + 1] === "/") break;
    else if (c === '"' || c === "'") quote = c;
    else if (c === "(" || c === "[") open.push(c);
    else if (c === ")" || c === "]") open.pop();
    if (c.trim()) end = Math.min(i + 1, text.length);
  }
  return { end, missing: quote + open.reverse().map((c) => pairs[c]).join("") };
}

const HEADS = /^(?:\}\s*)?(?:else\b(?:\s+if\b)?|if\b|for\b|while\b|switch\b|synchronized\s*\(|try\b|catch\b|finally\b|do\b)/;
const TYPES = /^(?:@\w+(?:\([^)]*\))?\s+)*(?:(?:public|protected|private|static|final|abstract|sealed|non-sealed|strictfp)\s+)*(?:class|interface|enum|record|@interface)\s+\w+/;

/** What a line lacks: a block, a semicolon, or nothing. */
function lacks(state: EditorState, at: number, code: string): "block" | "semicolon" | "nothing" {
  if (!code || /[;{},:]$/.test(code) || /^(?:@[\w.]+(?:\(.*\))?|\*.*|\/\*.*)$/.test(code)) return "nothing";
  if (TYPES.test(code)) return "block";
  if (HEADS.test(code)) return /^\}\s*while\b/.test(code) ? "semicolon" : "block";
  let holder: Node | null = syntaxTree(state).resolveInner(at, 1);
  while (holder && !/^(?:Block|ConstructorBody|SwitchBlock|ClassBody|RecordBody|EnumBody|EnumBodyDeclarations|InterfaceBody|AnnotationTypeBody)$/.test(holder.name)) holder = holder.parent;
  const isMember = holder !== null && /^(?:ClassBody|RecordBody|EnumBody|EnumBodyDeclarations)$/.test(holder.name);
  const isMethod = /^[^=]*\w\s*\(/.test(code) && !/\b(?:abstract|native)\b/.test(code);
  return isMember && isMethod ? "block" : "semicolon";
}

/** Closes what is open on the line, adds the semicolon or the block, and goes on below. */
export const completeStatement: StateCommand = ({ state, dispatch }) => {
  const line = state.doc.lineAt(state.selection.main.head);
  const indent = indentAt(line.text);
  const { end, missing } = unfinished(line.text);
  const code = line.text.slice(indent.length, Math.max(end, indent.length)) + missing;
  const lack = lacks(state, line.from + indent.length, code);
  const deeper = indentString(state, indent.length + getIndentUnit(state)).replace(/^\s*/, (made) => (indent.includes("\t") ? `${indent}\t` : made));
  const at = line.from + Math.max(end, indent.length);
  const opens = code.endsWith("{");
  const next = line.number < state.doc.lines ? state.doc.line(line.number + 1) : null;
  // An empty block waits for its first line.
  const isOpen = opens && next !== null && next.text.trim() === "}";
  let insert: string;
  let cursor: number;
  if (lack === "block") {
    insert = `${missing} {\n${deeper}\n${indent}}`;
    cursor = at + missing.length + 3 + deeper.length;
  } else {
    const tail = missing + (lack === "semicolon" ? ";" : "");
    dispatch(state.update({
      changes: [{ from: at, insert: tail }, { from: line.to, insert: `\n${opens || isOpen ? deeper : indent}` }],
      selection: EditorSelection.cursor(line.to + tail.length + 1 + (opens || isOpen ? deeper : indent).length),
      userEvent: "input.complete", scrollIntoView: true,
    }));
    return true;
  }
  dispatch(state.update({ changes: { from: at, insert }, selection: EditorSelection.cursor(cursor), userEvent: "input.complete", scrollIntoView: true }));
  return true;
};

// ---- moving statements -------------------------------------------------------------------

const HOLDERS = /^(?:Program|Block|ConstructorBody|SwitchBlock|ClassBody|RecordBody|EnumBodyDeclarations|InterfaceBody|AnnotationTypeBody)$/;
const isComment = (node: Node) => /Comment$/.test(node.name);

/** The statements or members of a block, each with the comments that stand right above it. */
function unitsOf(state: EditorState, holder: Node): Part[] {
  const units: Part[] = [];
  let start: number | null = null;
  for (let node = holder.firstChild; node; node = node.nextSibling) {
    if (/^[{};]$/.test(node.name)) continue;
    const before = units.at(-1);
    // Behind a statement, on its line, a comment belongs to it.
    if (isComment(node) && before && state.doc.lineAt(before.to).number === state.doc.lineAt(node.from).number) before.to = node.to;
    else if (isComment(node)) {
      const next: Node | null = node.nextSibling;
      const isAttached = next !== null && state.doc.lineAt(next.from).number - state.doc.lineAt(node.to).number <= 1 && next.name !== "}";
      if (isAttached) start ??= node.from;
      else {
        units.push({ from: start ?? node.from, to: node.to });
        start = null;
      }
    } else {
      units.push({ from: start ?? node.from, to: node.to });
      start = null;
    }
  }
  return units;
}

/** Swaps the statements in the selection with the one before or after them. */
export const moveStatement = (step: 1 | -1): StateCommand => (target) => {
  const { state, dispatch } = target;
  const { from, to } = state.selection.main;
  const line = state.doc.lineAt(from);
  const start = Math.min(line.from + indentAt(line.text).length, line.to);
  let holder: Node | null = syntaxTree(state).resolveInner(start, 1);
  while (holder && (!HOLDERS.test(holder.name) || holder.from >= start || holder.to < to)) {
    if (holder.name === "Program") break;
    holder = holder.parent;
  }
  const units = holder && HOLDERS.test(holder.name) ? unitsOf(state, holder) : [];
  const first = units.findIndex((unit) => unit.to > start);
  let last = first;
  while (last >= 0 && last + 1 < units.length && (units[last + 1]?.from ?? Infinity) < to) last++;
  const [top, bottom] = step === 1 ? [units[first], units[last + 1]] : [units[first - 1], units[last]];
  const [topEnd, bottomStart] = step === 1 ? [units[last]?.to, units[last + 1]?.from] : [units[first - 1]?.to, units[first]?.from];
  // At the end of a block there is nothing to swap with, and outside of Java no statements are known.
  if (!top || !bottom || topEnd === undefined || bottomStart === undefined) return units.length > 0 ? false : (step === 1 ? moveLineDown : moveLineUp)(target);
  const [a, gap, b] = [state.sliceDoc(top.from, topEnd), state.sliceDoc(topEnd, bottomStart), state.sliceDoc(bottomStart, bottom.to)];
  const shift = step === 1 ? b.length + gap.length : -(a.length + gap.length);
  dispatch(state.update({
    changes: { from: top.from, to: bottom.to, insert: b + gap + a },
    selection: EditorSelection.range(state.selection.main.anchor + shift, state.selection.main.head + shift),
    userEvent: "move.statement", scrollIntoView: true,
  }));
  return true;
};

/** The start or the end of the block around the cursor. */
export const blockEdge = (step: 1 | -1): StateCommand => ({ state, dispatch }) => {
  const { head } = state.selection.main;
  let node: Node | null = syntaxTree(state).resolveInner(head, 0);
  const edge = (part: Node) => (step === 1 ? part.to - 1 : part.from);
  while (node && !(state.sliceDoc(node.from, node.from + 1) === "{" && (step === 1 ? edge(node) > head : edge(node) < head))) node = node.parent;
  if (!node) return false;
  dispatch(state.update({ selection: EditorSelection.cursor(edge(node)), userEvent: "select", scrollIntoView: true }));
  return true;
};
