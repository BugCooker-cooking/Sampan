import { java } from "@codemirror/lang-java";
import { ensureSyntaxTree, indentUnit, language, syntaxTree } from "@codemirror/language";
import { EditorSelection, EditorState, type StateCommand } from "@codemirror/state";
import { expect, test } from "vitest";
import { blockEdge, completeStatement, extendSelection, glue, joinLines, moveStatement, selectAllOccurrences, shrinkSelection, sortLines, startLineBefore, toggleCase, unfinished, unselectOccurrence, widening } from "./moves";

// Without an EditorView, publish the completed parse before the next command.
// ensureSyntaxTree can finish parsing after the state's tree was captured.
function parsed(state: EditorState): EditorState {
  if (!state.facet(language)) return state;
  const tree = ensureSyntaxTree(state, state.doc.length, 5000);
  expect(tree).not.toBeNull();
  return syntaxTree(state) === tree ? state : state.update({}).state;
}

/** A text with `|` at the cursor, or two of them around the selection. */
function given(text: string, useJava = true): EditorState {
  const [a = "", b = "", c] = text.split("|");
  const doc = a + b + (c ?? "");
  const selection = c === undefined ? EditorSelection.single(a.length) : EditorSelection.single(a.length, a.length + b.length);
  const state = EditorState.create({ doc, selection, extensions: [useJava ? java() : [], indentUnit.of("    "), widening, EditorState.allowMultipleSelections.of(true)] });
  return parsed(state);
}

function shown(state: EditorState): string {
  const marks = state.selection.ranges.flatMap(({ from, to }) => (from === to ? [from] : [from, to]));
  return marks.reverse().reduce((text, at) => `${text.slice(0, at)}|${text.slice(at)}`, state.doc.toString());
}

function after(state: EditorState, ...commands: StateCommand[]): EditorState {
  let now = state;
  for (const command of commands) {
    command({ state: now, dispatch: (tr) => (now = tr.state) });
    now = parsed(now);
  }
  return now;
}

test("the selection grows from a word to the expression, the statement and the block", () => {
  const start = given('class A {\n    void f() {\n        pay(order.to|tal(), "a b");\n        stop();\n    }\n}');
  const grown: string[] = [];
  let now = start;
  for (let i = 0; i < 9; i++) {
    now = after(now, extendSelection);
    grown.push(now.sliceDoc(now.selection.main.from, now.selection.main.to));
  }
  expect(grown).toEqual([
    "total", "order.total()", 'order.total(), "a b"', '(order.total(), "a b")', 'pay(order.total(), "a b")', 'pay(order.total(), "a b");',
    'pay(order.total(), "a b");\n        stop();', '{\n        pay(order.total(), "a b");\n        stop();\n    }', 'void f() {\n        pay(order.total(), "a b");\n        stop();\n    }',
  ]);
  // And back the same way, down to the cursor.
  for (let i = 0; i < 9; i++) now = after(now, shrinkSelection);
  expect(shown(now)).toBe(shown(start));
});

test("a string is selected without its quotes first", () => {
  const now = after(given('class A { String s = "one t|wo"; }'), extendSelection, extendSelection);
  expect(shown(now)).toBe('class A { String s = "|one two|"; }');
  expect(shown(after(now, extendSelection))).toBe('class A { String s = |"one two"|; }');
});

test("moving the cursor forgets the way back", () => {
  const wide = after(given("class A { int va|lue; }"), extendSelection);
  const moved = wide.update({ selection: { anchor: 2 } }).state;
  expect(shrinkSelection({ state: moved, dispatch: () => {} })).toBe(false);
});

test("occurrences are selected all at once, and given back one by one", () => {
  const all = after(given("int to|tal = total + 1; // total", false), selectAllOccurrences);
  expect(all.selection.ranges).toHaveLength(3);
  expect(after(all, unselectOccurrence).selection.ranges).toHaveLength(2);
});

test("joined lines have one space between them, or none next to brackets", () => {
  expect(shown(after(given("int a |=\n        1;"), joinLines))).toBe("int a =| 1;");
  expect(shown(after(given("call|(\n    one,\n    two\n)"), joinLines))).toBe("call(|one,\n    two\n)");
  expect(shown(after(given("|call(\n    one,\n    two\n)|"), joinLines))).toBe("call(|one, two)");
  expect(shown(after(given("// one|\n    // two"), joinLines))).toBe("// one| two");
  expect(glue(" * one", " */")).toEqual({ between: " ", drop: 0 });
  expect(shown(after(given("last|"), joinLines))).toBe("last|");
});

test("the case of a word or of the selection changes", () => {
  expect(shown(after(given("int to|tal;"), toggleCase))).toBe("int TO|TAL;");
  expect(shown(after(given("int |TOTAL|;"), toggleCase))).toBe("int |total|;");
});

test("lines are sorted, without the one the selection only touches", () => {
  expect(after(given("|b\nc\na\n|z"), sortLines).doc.toString()).toBe("a\nb\nc\nz");
});

test("a new line above keeps the indentation", () => {
  expect(shown(after(given("    sto|p();"), startLineBefore))).toBe("    |\n    stop();");
});

test("what is still open on a line", () => {
  expect(unfinished('call(list.get(0), "a)b"')).toEqual({ end: 23, missing: ")" });
  expect(unfinished("a[i(1  // )")).toEqual({ end: 5, missing: ")]" });
  expect(unfinished('say("hi')).toEqual({ end: 7, missing: '")' });
  expect(unfinished("done();  ")).toEqual({ end: 7, missing: "" });
});

const inMethod = (line: string) => `class A {\n    void f() {\n        ${line}\n    }\n}`;

test("a statement gets its brackets and its semicolon", () => {
  expect(shown(after(given(inMethod("pay(order.get(1|")), completeStatement))).toBe(inMethod("pay(order.get(1));\n        |"));
  expect(shown(after(given(inMethod("ret|urn total // all")), completeStatement))).toBe(inMethod("return total; // all\n        |"));
  expect(shown(after(given(inMethod("stop(|);")), completeStatement))).toBe(inMethod("stop();\n        |"));
});

test("a condition, a method and a class get a block", () => {
  expect(shown(after(given(inMethod("if (paid|")), completeStatement))).toBe(inMethod("if (paid) {\n            |\n        }"));
  expect(shown(after(given("class A {\n    void run(|\n}"), completeStatement))).toBe("class A {\n    void run() {\n        |\n    }\n}");
  expect(shown(after(given("public class A|"), completeStatement))).toBe("public class A {\n    |\n}");
});

test("members without a body get a semicolon", () => {
  expect(shown(after(given("interface A {\n    void run(|\n}"), completeStatement))).toBe("interface A {\n    void run();\n    |\n}");
  expect(shown(after(given("class A {\n    private int tot|al\n}"), completeStatement))).toBe("class A {\n    private int total;\n    |\n}");
  expect(shown(after(given("class A {\n    abstract void run(|\n}"), completeStatement))).toBe("class A {\n    abstract void run();\n    |\n}");
});

const body = (...lines: string[]) => `class A {\n    void f() {\n${lines.map((line) => `        ${line}\n`).join("")}    }\n}`;

test("whole statements change places, with the comments above them", () => {
  const start = given(body("// first", "on|e();", "if (two) {", "    three();", "}", "four(); // last"));
  const down = after(start, moveStatement(1));
  expect(shown(down)).toBe(body("if (two) {", "    three();", "}", "// first", "on|e();", "four(); // last"));
  expect(shown(after(down, moveStatement(1)))).toBe(body("if (two) {", "    three();", "}", "four(); // last", "// first", "on|e();"));
  expect(shown(after(down, moveStatement(-1)))).toBe(shown(start));
  // At the top of the block it stays.
  expect(shown(after(start, moveStatement(-1)))).toBe(shown(start));
});

test("methods change places as a whole", () => {
  const start = given("class A {\n    int x;\n\n    void |f() {\n        one();\n    }\n\n    void g() {\n    }\n}");
  expect(shown(after(start, moveStatement(1)))).toBe("class A {\n    int x;\n\n    void g() {\n    }\n\n    void |f() {\n        one();\n    }\n}");
});

test("the edges of the block around the cursor", () => {
  const start = given("class A { void f() { one(); tw|o(); } }");
  expect(shown(after(start, blockEdge(-1)))).toBe("class A { void f() |{ one(); two(); } }");
  expect(shown(after(start, blockEdge(1)))).toBe("class A { void f() { one(); two(); |} }");
  expect(shown(after(start, blockEdge(-1), blockEdge(-1)))).toBe("class A |{ void f() { one(); two(); } }");
});
