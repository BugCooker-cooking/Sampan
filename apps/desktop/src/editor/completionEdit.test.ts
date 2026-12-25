import { nextSnippetField } from "@codemirror/autocomplete";
import { history, redo, undo, undoDepth } from "@codemirror/commands";
import { EditorState, type Transaction } from "@codemirror/state";
import { expect, it } from "vitest";
import type { CompletionItem } from "../bindings/CompletionItem";
import { insertSuggestion } from "./completionEdit";

function complete(text: string, label: string, options: Partial<CompletionItem> = {}, tab = true) {
  const from = text.indexOf("|"), to = text.lastIndexOf("|") - 1;
  const doc = text.replaceAll("|", "");
  const view = {
    state: EditorState.create({ doc, selection: { anchor: to }, extensions: history() }),
    dispatch: (tr: Transaction) => { view.state = tr.state; },
  };
  const item: CompletionItem = { label, insert: label, kind: "method", import: null, signature: "", detail: "", ...options };
  insertSuggestion(view, { label }, item, from, to, tab);
  return view;
}

it("replaces just the remaining identifier on Tab, even before generics and arguments", () => {
  for (const rest of ["string", "Other", "$口令", "_Δ1", "𐐀2", "e\u0301"]) {
    const view = complete("s.|sub|" + rest + "(1);", "substring");
    expect(view.state.doc.toString()).toBe("s.substring(1);");
    expect(view.state.selection.main.head).toBe("s.substring".length);
  }
  expect(complete("|Ar|ray<Id> items;", "ArrayList").state.doc.toString()).toBe("ArrayList<Id> items;");
  expect(complete("|var| + total", "value").state.doc.toString()).toBe("value + total");
});

it("keeps distinct text after Enter and avoids repeating an existing suffix", () => {
  expect(complete("s.|sub|string(1);", "substring", {}, false).state.doc.toString()).toBe("s.substring(1);");
  expect(complete("s.|sub|Value", "substring", {}, false).state.doc.toString()).toBe("s.substringValue");
});

it("maps snippet fields past an import and undoes everything at once", () => {
  const doc = "package p;\nclass A { Object value = new |Pa|ir; }";
  const view = complete(doc, "Pair", { kind: "class", insert: "Pair(${left}, ${right})${0}", import: { line: 1, text: "import data.Pair;\n" } });
  const expected = "package p;\nimport data.Pair;\nclass A { Object value = new Pair(left, right); }";
  expect(view.state.doc.toString()).toBe(expected);
  expect(view.state.sliceDoc(view.state.selection.main.from, view.state.selection.main.to)).toBe("left");
  expect(nextSnippetField(view)).toBe(true);
  expect(view.state.sliceDoc(view.state.selection.main.from, view.state.selection.main.to)).toBe("right");
  expect(undoDepth(view.state)).toBe(1);
  expect(undo(view)).toBe(true);
  expect(view.state.doc.toString()).toBe(doc.replaceAll("|", ""));
  expect(redo(view)).toBe(true);
  expect(view.state.doc.toString()).toBe(expected);
});

it("preserves the Java call and the following statement with class imports", () => {
  const view = complete("class A { |Lo|ng now; }", "LocalDate", { kind: "class", import: { line: 0, text: "import java.time.LocalDate;\n" } });
  expect(view.state.doc.toString()).toBe("import java.time.LocalDate;\nclass A { LocalDate now; }");
  expect(undo(view)).toBe(true);
  expect(view.state.doc.toString()).toBe("class A { Long now; }");
});
