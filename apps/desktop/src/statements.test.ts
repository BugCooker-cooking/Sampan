import { Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { durationOf, inOneLine, statementAt, statementsOn } from "./statements";

/** Cuts a text at its semicolons, as the host would. */
function read(text: string) {
  const doc = Text.of(text.split("\n"));
  const all = [...text.matchAll(/(?:--.*\n|\s)*([^;\s][^;]*)/g)].map((m) => {
    const from = m.index + m[0].length - (m[1]?.length ?? 0);
    return { from, to: from + (m[1]?.trimEnd().length ?? 0) };
  });
  return { doc, all, shown: (s: { from: number; to: number } | null) => s && text.slice(s.from, s.to) };
}

describe("the statement that is meant", () => {
  const text = "select 1;\n\n-- the second\nselect 2; select 3;  \n\n\nselect\n  4;\n";
  const { doc, all, shown } = read(text);
  const at = (place: string, shift = 0) => shown(statementAt(all, doc, text.indexOf(place) + shift));

  it("is the one around the cursor", () => {
    expect(all.map(shown)).toEqual(["select 1", "select 2", "select 3", "select\n  4"]);
    expect(at("select 1")).toBe("select 1");
    expect(at("select 1", 8)).toBe("select 1");
    expect(at("  4", 2)).toBe("select\n  4");
  });

  it("is the one whose semicolon the cursor is behind", () => {
    expect(at("select 1", 9)).toBe("select 1");
    expect(at("select 2", 9)).toBe("select 2");
    expect(at("select 3", 11)).toBe("select 3");
  });

  it("is the one below a comment", () => {
    expect(at("-- the", 4)).toBe("select 2");
  });

  it("is none between two that are apart", () => {
    expect(shown(statementAt(all, doc, text.indexOf("select\n") - 1))).toBeNull();
  });

  it("is the only one there is", () => {
    const one = read("\n\n\nselect 1\n\n\n");
    expect(one.shown(statementAt(one.all, one.doc, 0))).toBe("select 1");
    expect(statementAt([], one.doc, 0)).toBeNull();
  });

  it("finds those that begin on a line", () => {
    expect(statementsOn(all, doc.line(4)).map(shown)).toEqual(["select 2", "select 3"]);
    expect(statementsOn(all, doc.line(2))).toEqual([]);
    expect(statementsOn(all, doc.line(8))).toEqual([]);
    expect(statementsOn(all, doc.line(7)).map(shown)).toEqual(["select\n  4"]);
  });
});

it("says things in short", () => {
  expect(inOneLine("select *\n  from t\n")).toBe("select * from t");
  expect(inOneLine("x".repeat(400), 10)).toBe(`${"x".repeat(10)}…`);
  expect(durationOf(400)).toBe("<1 ms");
  expect(durationOf(12_400)).toBe("12 ms");
  expect(durationOf(1_240_000)).toBe("1.2 s");
  expect(durationOf(75_000_000)).toBe("1 min 15 s");
});
