import { pickedCompletion } from "@codemirror/autocomplete";
import { EditorState, Text, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import { isWide, mapperAttributes, mapperElements } from "./mapperTags";

/** Accepts a tag or an attribute at the bar, where a part of it is typed. The cursor is at the bar then. */
function written(name: string, text: string): string {
  const pos = text.indexOf("|");
  const state = EditorState.create({ doc: text.replace("|", ""), selection: { anchor: pos } });
  const from = pos - (/[\w-]*$/.exec(text.slice(0, pos))?.[0].length ?? 0);
  const all = /<[\w-]+\s[^>]*$/.test(text.slice(0, pos)) ? mapperAttributes : mapperElements;
  const apply = all.find((one) => one.name === name)?.completion?.apply as (view: EditorView, completion: object, from: number, to: number) => void;
  let after = state;
  const view = {
    state,
    dispatch: (spec: TransactionSpec) => {
      const transaction = after.update(spec);
      if (transaction.docChanged) expect(transaction.annotation(pickedCompletion)).toBeDefined();
      after = transaction.state;
      Object.assign(view, { state: after });
    },
  };
  apply(view as unknown as EditorView, { label: name }, from, pos);
  const { head } = after.selection.main;
  return `${after.sliceDoc(0, head)}|${after.sliceDoc(head)}`;
}

describe("a tag of a mapper", () => {
  it("comes with all that belongs to it", () => {
    expect(written("if", "<i|")).toBe('<if test="|">\n  \n</if>');
    expect(written("include", "select <inc|")).toBe('select <include refid="|"/>');
    expect(written("foreach", "in <|")).toBe('in <foreach collection="|" item="item" open="(" separator="," close=")"></foreach>');
    expect(written("foreach", "where id in\n<|")).toBe('where id in\n<foreach collection="|" item="item" open="(" separator="," close=")">\n  \n</foreach>');
    expect(written("foreach", "values\n<|")).toBe('values\n<foreach collection="|" item="item" separator=",">\n  \n</foreach>');
  });

  it("only gets a name if the rest is there", () => {
    expect(written("select", '<|insert id="a"></insert>')).toBe('<select| id="a"></insert>');
    expect(written("where", "<|>")).toBe("<where|>");
  });

  it("is written as the others in the file", () => {
    const line = "<if test=\"a > 1\">and a = 1</if>\n";
    const lines = "<if test='a > 1'>\n  and a = 1\n</if>\n";
    expect(written("when", `${line}<|`)).toBe(`${line}<when test="|"></when>`);
    expect(isWide(Text.of([""]))).toBe(true);
    expect(isWide(Text.of(`${line}${line}${lines}`.split("\n")))).toBe(false);
    expect(isWide(Text.of(`${line}${lines}${lines}`.split("\n")))).toBe(true);
  });

  it("gets attributes with quotes", () => {
    expect(written("test", "<if te|>")).toBe('<if test="|">');
    expect(written("id", "<select |resultType=\"a\">")).toBe('<select id="|" resultType="a">');
    expect(written("resultMap", '<select re|sultType="a">')).toBe('<select resultMap|="a">');
  });
});
