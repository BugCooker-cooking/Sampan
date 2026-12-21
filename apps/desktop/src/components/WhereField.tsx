// A line for a condition, as it would be written behind `WHERE`, with the
// columns of the table to choose from.

import { acceptCompletion, closeBrackets, closeBracketsKeymap, closeCompletion, completionKeymap, completionStatus, selectedCompletion } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching } from "@codemirror/language";
import { EditorState, Prec } from "@codemirror/state";
import { drawSelection, EditorView, keymap, placeholder, tooltips } from "@codemirror/view";
import { useEffect, useRef, useState } from "react";
import { dialect, sqlColours } from "../editor/dialects";
import { sqlCompletion } from "../editor/sql";
import { floating, highlighting } from "../editor/theme";
import { call } from "../host/api";
import { useT } from "../i18n";
import { filterSheet, sheetOf, useSheets } from "../sheets";
import { projectId } from "../state";
import { lineLook } from "./ExpressionField";

export function WhereField({ id, onLeave }: { id: string; onLeave: () => void }) {
  const t = useT();
  const applied = useSheets((all) => all[id]?.filter ?? "");
  const kind = useSheets((all) => all[id]?.kind ?? "other");
  const box = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const [typed, setTyped] = useState(applied);
  const latest = useRef({ applied, onLeave });
  latest.current = { applied, onLeave };

  const put = (text: string) => view.current?.dispatch({ changes: { from: 0, to: view.current.state.doc.length, insert: text }, selection: { anchor: text.length } });

  useEffect(() => {
    if (!box.current) return;
    const textOf = (from: EditorView) => from.state.doc.toString();
    const enter = (from: EditorView) => {
      const word = /[\p{L}\p{N}_$]*$/u.exec(from.state.sliceDoc(0, from.state.selection.main.head))?.[0];
      // What was typed in full needs no completion.
      if (completionStatus(from.state) === "active" && selectedCompletion(from.state)?.label !== word) return acceptCompletion(from);
      closeCompletion(from);
      filterSheet(id, textOf(from));
      return true;
    };
    const escape = (from: EditorView) => {
      if (textOf(from) !== latest.current.applied) put(latest.current.applied);
      else latest.current.onLeave();
      return true;
    };
    const down = (from: EditorView) => {
      if (completionStatus(from.state) !== null) return false;
      latest.current.onLeave();
      return true;
    };
    const editor = new EditorView({
      parent: box.current,
      state: EditorState.create({
        doc: latest.current.applied,
        extensions: [
          dialect.of([]), highlighting, floating, lineLook, history(), drawSelection(), closeBrackets(), bracketMatching(), placeholder(t("grid.whereHint")),
          // A single line, whatever is pasted.
          EditorView.clipboardInputFilter.of((text) => text.replace(/\s*\n\s*/g, " ").replace(/^\s*where\s+/i, "")),
          EditorState.transactionFilter.of((tr) => (tr.newDoc.lines > 1 ? [] : tr)),
          tooltips({ parent: document.body }),
          sqlCompletion(async ({ state, pos }) => {
            const sheet = sheetOf(id);
            const { source = "", schema = "", name = "" } = sheet?.place ?? {};
            return call("database.complete", { project: projectId(), source, schema, table: name, kind: sheet?.kind ?? "other", text: state.doc.toString(), offset: pos });
          }),
          Prec.highest(keymap.of([{ key: "Enter", run: enter }])),
          keymap.of([...closeBracketsKeymap, ...completionKeymap, { key: "Escape", run: escape }, { key: "ArrowDown", run: down }, ...historyKeymap, ...defaultKeymap.filter((b) => b.key !== "Mod-Enter")]),
          EditorView.contentAttributes.of({ "aria-label": "WHERE" }),
          EditorView.updateListener.of((update) => update.docChanged && setTyped(update.state.doc.toString())),
        ],
      }),
    });
    view.current = editor;
    return () => {
      view.current = null;
      editor.destroy();
    };
  }, [id]);

  useEffect(() => {
    let isWanted = true;
    void sqlColours(kind).then((colours) => isWanted && view.current?.dispatch({ effects: dialect.reconfigure(colours) }));
    return () => void (isWanted = false);
  }, [kind, id]);
  // It can also be set from the menu of a cell.
  useEffect(() => {
    if (view.current && view.current.state.doc.toString() !== applied) put(applied);
  }, [applied]);

  return (
    <>
      <div ref={box} className="expression" onKeyDown={(e) => e.stopPropagation()} />
      {typed.trim() !== applied && <button type="button" className="grid-apply" title={t("grid.apply")} onClick={() => filterSheet(id, typed)}><kbd>⏎</kbd></button>}
    </>
  );
}
