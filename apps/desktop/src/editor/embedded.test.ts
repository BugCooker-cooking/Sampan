import { ensureSyntaxTree } from "@codemirror/language";
import { java } from "@codemirror/lang-java";
import { xml } from "@codemirror/lang-xml";
import { EditorState } from "@codemirror/state";
import { tagHighlighter, tags } from "@lezer/highlight";
import { describe, expect, it } from "vitest";
import { sqlParser } from "./dialects";
import { coloursIn } from "./embedded";

const look = tagHighlighter([
  { tag: tags.keyword, class: "word" }, { tag: tags.string, class: "text" }, { tag: tags.number, class: "number" }, { tag: tags.lineComment, class: "note" },
]);
const parser = await sqlParser("mysql");

/** What has a colour: `word:select`. */
function coloured(text: string, isJava = false, seen = [{ from: 0, to: text.length }]): string[] {
  const state = EditorState.create({ doc: text, extensions: isJava ? java() : xml() });
  // The live editor recolours on a later parse. A unit test has no
  // EditorView to schedule that pass during a busy build.
  expect(ensureSyntaxTree(state, state.doc.length, 1500)).not.toBeNull();
  const marks = coloursIn(state.update({}).state, isJava, seen, parser, look);
  marks.forEach((mark, i) => expect(mark.from).toBeGreaterThanOrEqual(marks[i - 1]?.to ?? 0));
  return marks.map(({ from, to, look }) => `${look}:${text.slice(from, to)}`);
}

const mapper = (body: string) => `<mapper namespace="a.B">\n${body}\n</mapper>`;
const method = (annotation: string) => `interface B {\n  ${annotation}\n  int a();\n}`;

describe("the colours of SQL", () => {
  it("are in statements only", () => {
    expect(coloured(mapper('<select id="a">select 1</select><resultMap id="select"><id column="from"/>select 2</resultMap>'))).toEqual(["word:select", "number:1"]);
    expect(coloured(mapper('<sql id="b">where a = \'x\'</sql>'))).toEqual(["word:where", "text:'x'"]);
    expect(coloured("<beans><bean>select 1</bean></beans>")).toEqual([]);
  });

  it("leave out what the program puts in", () => {
    expect(coloured(mapper("<select>select 'a' from t_${from} where id = #{select.from} and 1</select>"))).toEqual([
      "word:select", "text:'a'", "word:from", "cm-place:${from}", "word:where", "cm-place:#{select.from}", "word:and", "number:1",
    ]);
    // It is being written.
    expect(coloured(mapper("<select>select #{na from</select>"))).toEqual(["word:select", "cm-place:#{na from"]);
  });

  it("go on behind a tag", () => {
    const body = "<select>select 1 <where><if test=\"select\">and a = 'b</if>c'</where> -- <if test=\"a\">limit</if>\n limit 2</select>";
    expect(coloured(mapper(body))).toEqual(["word:select", "number:1", "word:and", "text:'b", "text:c'", "note:-- ", "note:limit", "word:limit", "number:2"]);
  });

  it("give names between special signs the colour of text", () => {
    expect(coloured(mapper("<update><![CDATA[ update a set b < 1 ]]></update>"))).toEqual([
      "cm-sql: ", "word:update", "cm-sql: a ", "word:set", "cm-sql: b < ", "number:1", "cm-sql: ",
    ]);
  });

  it("are in the strings of annotations", () => {
    expect(coloured(method('@Select("select a from b where c = #{d}")'), true)).toEqual([
      "word:select", "cm-sql: a ", "word:from", "cm-sql: b ", "word:where", "cm-sql: c = ", "cm-place:#{d}",
    ]);
    expect(coloured(method('@Update({"update b", "set c = \\"1\\""})'), true)).toEqual(["word:update", "cm-sql: b", "word:set", "cm-sql: c = ", "number:1"]);
    expect(coloured(method('@Delete("""\n    delete from b\n    """)'), true)).toEqual(["cm-sql:\n    ", "word:delete", "cm-sql: ", "word:from", "cm-sql: b\n    "]);
    expect(coloured(method('@Insert("<script>insert <if test=\'a\'>into</if></script>")'), true)).toEqual(["word:insert", "cm-sql: ", "word:into"]);
    expect(coloured(method('@Deprecated(since = "select 1")'), true)).toEqual([]);
  });

  it("are only looked for where somebody can see them", () => {
    const text = mapper("<select>select 1</select>\n<select>select 2</select>");
    const second = text.indexOf("select 2");
    expect(coloured(text, false, [{ from: second, to: second + 3 }])).toEqual(["word:select", "number:2"]);
    expect(coloured(text, false, [{ from: second, to: second + 3 }, { from: second + 5, to: second + 8 }])).toEqual(["word:select", "number:2"]);
  });
});
