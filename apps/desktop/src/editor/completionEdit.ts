import { type Completion, insertCompletionText, pickedCompletion, snippet } from "@codemirror/autocomplete";
import { isolateHistory } from "@codemirror/commands";
import type { EditorState, Transaction, TransactionSpec } from "@codemirror/state";
import type { CompletionItem } from "../bindings/CompletionItem";
import { tabStops } from "./snippets";

/** CodeMirror and our RPC both count UTF-16 units. Read just the rest of this
 * line, never the following arguments, generic type parameters or punctuation. */
export function insertSuggestion(
  editor: { state: EditorState; dispatch(tr: Transaction): void }, completion: Completion,
  item: CompletionItem, from: number, to: number, replaceWord: boolean,
): void {
  const { state } = editor;
  const { doc } = state;
  if (item.kind !== "property") {
    const tail = doc.sliceString(to, doc.lineAt(to).to);
    const rest = /^[\p{ID_Continue}\p{Sc}$]+/u.exec(tail)?.[0];
    if (rest && (replaceWord || state.sliceDoc(from, to) + rest === item.label)) to += rest.length;
  }
  if (item.replaceBefore) from = Math.max(0, from - item.replaceBefore);
  if (item.kind === "snippet" && /[;}]\s*$/.test(item.insert) && state.sliceDoc(to, to + 1) === ";") to++;

  // The two specs use the original document. CodeMirror maps the selection
  // and any snippet stops past the import. One undo removes both edits.
  const extra: TransactionSpec = {};
  if (item.import) {
    const at = item.import.line < doc.lines ? doc.line(item.import.line + 1).from : doc.length;
    extra.changes = { from: at, insert: item.import.text };
  }
  const apply = (edit: TransactionSpec) => editor.dispatch(state.update(extra, {
    changes: edit.changes, selection: edit.selection, effects: edit.effects,
    annotations: [pickedCompletion.of(completion), isolateHistory.of("full")],
    scrollIntoView: true, userEvent: "input.complete",
  }));
  if (item.kind === "snippet" || item.insert.includes("${")) {
    snippet(tabStops(item.insert))({ state, dispatch: apply }, completion, from, to);
  } else apply(insertCompletionText(state, item.insert, from, to));
}
