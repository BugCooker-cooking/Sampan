// The tags MyBatis knows, what can be in them, and what one usually writes
// along with them.

import { type Completion, pickedCompletion, snippet, startCompletion } from "@codemirror/autocomplete";
import type { AttrSpec, ElementSpec } from "@codemirror/lang-xml";
import type { Text } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

const yesOrNo = ["true", "false"];
const jdbcTypes = [
  "VARCHAR", "BIGINT", "INTEGER", "TIMESTAMP", "DATE", "DECIMAL", "TINYINT", "CHAR", "BOOLEAN", "DOUBLE", "LONGVARCHAR", "BLOB", "CLOB", "NUMERIC", "SMALLINT", "BIT",
  "FLOAT", "REAL", "TIME", "NVARCHAR", "NCHAR", "NCLOB", "BINARY", "VARBINARY", "LONGVARBINARY", "ARRAY", "OTHER", "NULL",
];

const values: Record<string, readonly string[]> = {
  useGeneratedKeys: yesOrNo, flushCache: yesOrNo, useCache: yesOrNo, resultOrdered: yesOrNo, autoMapping: yesOrNo, readOnly: yesOrNo, blocking: yesOrNo, nullable: yesOrNo,
  jdbcType: jdbcTypes, order: ["AFTER", "BEFORE"], fetchType: ["lazy", "eager"], eviction: ["LRU", "FIFO", "SOFT", "WEAK"],
  statementType: ["PREPARED", "STATEMENT", "CALLABLE"], resultSetType: ["FORWARD_ONLY", "SCROLL_INSENSITIVE", "SCROLL_SENSITIVE", "DEFAULT"],
  open: ["("], close: [")"], separator: [",", ";", " OR ", " UNION ALL "], prefix: ["WHERE", "SET", "(", "VALUES ("], suffix: [")"], prefixOverrides: ["AND |OR "], suffixOverrides: [","],
};

const dynamic = ["include", "if", "where", "foreach", "choose", "set", "trim", "bind"];
const mapped = ["id", "result", "association", "collection", "discriminator"];
const statement = ["id", "parameterType", "timeout", "flushCache", "statementType", "databaseId", "lang"];
const writing = [...statement, "useGeneratedKeys", "keyProperty", "keyColumn"];
const column = ["column", "property", "jdbcType", "javaType", "typeHandler"];
const nested = [...column, "select", "resultMap", "columnPrefix", "notNullColumn", "autoMapping", "fetchType", "resultSet", "foreignColumn"];

/** What can be in a tag, and its attributes. */
const tags: readonly (readonly [name: string, children: readonly string[], attributes: readonly string[]])[] = [
  ["mapper", ["select", "insert", "update", "delete", "resultMap", "sql", "cache", "cache-ref"], ["namespace"]],
  ["select", dynamic, ["id", "resultType", "resultMap", ...statement.slice(1), "useCache", "fetchSize", "resultSetType", "resultOrdered", "resultSets"]],
  ["insert", ["selectKey", ...dynamic], writing],
  ["update", ["selectKey", ...dynamic], writing],
  ["delete", dynamic, statement],
  ["sql", dynamic, ["id", "databaseId", "lang"]],
  ["selectKey", dynamic, ["keyProperty", "keyColumn", "resultType", "order", "statementType", "databaseId"]],
  ["include", ["property"], ["refid"]],
  ["property", [], ["name", "value"]],
  ["if", dynamic, ["test"]],
  ["where", dynamic, []],
  ["set", dynamic, []],
  ["trim", dynamic, ["prefix", "prefixOverrides", "suffix", "suffixOverrides"]],
  ["foreach", dynamic, ["collection", "item", "index", "open", "separator", "close", "nullable"]],
  ["choose", ["when", "otherwise"], []],
  ["when", dynamic, ["test"]],
  ["otherwise", dynamic, []],
  ["bind", [], ["name", "value"]],
  ["resultMap", ["constructor", ...mapped], ["id", "type", "extends", "autoMapping"]],
  ["constructor", ["idArg", "arg"], []],
  ["idArg", [], [...column, "select", "resultMap", "name"]],
  ["arg", [], [...column, "select", "resultMap", "name"]],
  ["id", [], column],
  ["result", [], column],
  ["association", ["constructor", ...mapped], nested],
  ["collection", ["constructor", ...mapped], ["ofType", ...nested]],
  ["discriminator", ["case"], ["column", "javaType", "jdbcType", "typeHandler"]],
  ["case", ["constructor", ...mapped], ["value", "resultMap", "resultType"]],
  ["cache", ["property"], ["type", "eviction", "flushInterval", "size", "readOnly", "blocking"]],
  ["cache-ref", [], ["namespace"]],
];

/** A tag and what one has to write in it. `isWide`: the content gets lines of its own. */
type Body = (name: string, isWide: boolean) => string;

const block = (head: string, last: number): Body => (name) => `${name}${head}>\n\t\${${last}}\n</${name}>`;
const alone = (head: string): Body => (name) => `${name}${head}/>`;
const around = (head: string, last: number): Body => (name, isWide) => (isWide ? block(head, last)(name, true) : `${name}${head}>\${${last}}</${name}>`);

/** What one has to write anyway. The numbers are where Tab goes. */
const bodies: Record<string, Body> = {
  select: block(' id="${1}" resultType="${2}"', 3),
  insert: block(' id="${1}"', 2),
  update: block(' id="${1}"', 2),
  delete: block(' id="${1}"', 2),
  sql: block(' id="${1}"', 2),
  resultMap: block(' id="${1}" type="${2}"', 3),
  selectKey: block(' keyProperty="${1:id}" resultType="${2:long}" order="${3:AFTER}"', 4),
  association: block(' property="${1}" javaType="${2}"', 3),
  collection: block(' property="${1}" ofType="${2}"', 3),
  constructor: block("", 1),
  choose: (_, isWide) => {
    const inner = (text: string) => (isWide ? `\n\t\t${text}\n\t` : text);
    return `choose>\n\t<when test="\${1}">${inner("${2}")}</when>\n\t<otherwise>${inner("${3}")}</otherwise>\n</choose>`;
  },
  where: block("", 1),
  set: block("", 1),
  trim: block(' prefix="${1}" suffixOverrides="${2:,}"', 3),
  if: around(' test="${1}"', 2),
  when: around(' test="${1}"', 2),
  otherwise: around("", 1),
  foreach: around(' collection="${1}" item="${2:item}" separator=","', 3),
  include: alone(' refid="${1}"'),
  bind: alone(' name="${1}" value="${2}"'),
  property: alone(' name="${1}" value="${2}"'),
  id: alone(' column="${1}" property="${2}"'),
  result: alone(' column="${1}" property="${2}"'),
  "cache-ref": alone(' namespace="${1}"'),
  cache: alone(""),
};

/** What there is of a name behind the cursor, and what follows it on the line. */
function behind({ state }: EditorView, to: number): { rest: number; next: string } {
  const line = state.sliceDoc(to, state.doc.lineAt(to).to);
  const rest = /^[\w:.-]*/.exec(line)?.[0].length ?? 0;
  return { rest, next: line.slice(rest) };
}

const put = (view: EditorView, completion: Completion, from: number, to: number, insert: string, cursor = insert.length) =>
  view.dispatch({ changes: { from, to, insert }, selection: { anchor: from + cursor }, annotations: pickedCompletion.of(completion), userEvent: "input.complete", scrollIntoView: true });

/** Whether the content of conditions and loops has lines of its own in this file. It has in most files. */
export function isWide(doc: Text): boolean {
  const tags = /<(?:if|when|otherwise|foreach)(?:\s+[\w:-]+\s*=\s*(?:"[^"]*"|'[^']*'))*\s*>[ \t]*(\n?)/g;
  const ends = [...doc.toString().matchAll(tags)].map((tag) => tag[1]);
  return ends.filter(Boolean).length * 2 >= ends.length;
}

/** Writes a tag with all that belongs to it, or only its name if the rest is there. */
function writeTag(view: EditorView, completion: Completion, from: number, to: number): void {
  const { label } = completion;
  const { rest, next } = behind(view, to);
  const name = label.replace(/^<\/?|>$/g, "");
  const body = bodies[name];
  if (label.startsWith("</") || label.endsWith(">") || !body || /^\s*(\/?>|[\w:-]+\s*=)/.test(next)) return put(view, completion, from, to + (label.endsWith(">") ? 0 : rest), label);
  const before = view.state.sliceDoc(view.state.doc.lineAt(from).from, from);
  // Behind something else, it stays in that line.
  const whole = body(name, /^\s*<?$/.test(before) && isWide(view.state.doc));
  const isList = name === "foreach" && /\bIN\s*<?$/i.test(view.state.sliceDoc(Math.max(0, from - 200), from));
  const text = isList ? whole.replace(" separator", ' open="(" separator').replace('separator=","', 'separator="," close=")"') : whole;
  snippet(label.startsWith("<") ? `<${text}` : text)(view, completion, from, to + rest);
  if (text.includes("${1")) startCompletion(view);
}

/** Writes an attribute with its quotes, and the cursor goes between them. */
function writeAttribute(view: EditorView, completion: Completion, from: number, to: number): void {
  const { label } = completion;
  const { rest, next } = behind(view, to);
  const isNew = from === to;
  if (!isNew && /^\s*=/.test(next)) return put(view, completion, from, to + rest, label);
  put(view, completion, from, isNew ? to : to + rest, `${label}=""${isNew && rest > 0 ? " " : ""}`, label.length + 2);
  startCompletion(view);
}

export const mapperAttributes: readonly AttrSpec[] = [...new Set(tags.flatMap(([, , attributes]) => attributes))].map((name) => ({
  name, values: values[name], completion: { apply: writeAttribute },
}));

export const mapperElements: readonly ElementSpec[] = tags.map(([name, children, attributes]) => ({
  name, children, attributes, top: name === "mapper", completion: { apply: writeTag, boost: -60 },
}));
