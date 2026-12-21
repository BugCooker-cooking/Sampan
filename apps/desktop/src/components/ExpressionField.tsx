// A line in which Java can be written, with suggestions that fit a place in
// the code.

import { useEffect, useImperativeHandle, useRef } from "react";
import { acceptCompletion, closeBrackets, closeBracketsKeymap, closeCompletion, completionKeymap, completionStatus, selectedCompletion } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { java } from "@codemirror/lang-java";
import { bracketMatching } from "@codemirror/language";
import { EditorState, Prec } from "@codemirror/state";
import { drawSelection, EditorView, keymap, placeholder as hint, tooltips } from "@codemirror/view";
import { completeFrom } from "../editor/java";
import { floating, highlighting } from "../editor/theme";
import { call } from "../host/api";
import { projectId } from "../state";

/** The place in the code whose variables are known. */
export interface Scope {
  path: string;
  libraryType: string | null;
  line: number;
  lambda: boolean;
}

export interface ExpressionHandle {
  set: (text: string) => void;
  select: () => void;
}

interface Props {
  value: string;
  scope: Scope | null;
  label: string;
  placeholder?: string;
  autoFocus?: boolean;
  className?: string;
  handle?: React.Ref<ExpressionHandle>;
  onChange?: (text: string) => void;
  onEnter?: (text: string) => void;
  /** Cmd or Ctrl, Shift and Enter. */
  onKeep?: (text: string) => void;
  onEscape?: () => void;
  onBlur?: (text: string) => void;
}

/** How a field of one line looks that holds code. */
export const lineLook = EditorView.theme({
  "&": { color: "var(--text)", fontSize: "12px", backgroundColor: "transparent" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "1.5", fontVariantLigatures: "none", overflowX: "auto", scrollbarWidth: "none" },
  ".cm-content": { caretColor: "var(--accent)", padding: "0" },
  ".cm-line": { padding: "0 1px" },
  ".cm-cursor": { borderLeftColor: "var(--accent)", borderLeftWidth: "1.5px" },
  ".cm-placeholder": { color: "var(--faint)", fontFamily: "var(--ui)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": { backgroundColor: "var(--selection)" },
  ".cm-matchingBracket, &.cm-focused .cm-matchingBracket": { backgroundColor: "var(--match)" },
});

export function ExpressionField(props: Props) {
  const box = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const latest = useRef(props);
  latest.current = props;

  useEffect(() => {
    if (!box.current) return;
    const { value, label, placeholder, autoFocus } = latest.current;
    const textOf = (from: EditorView) => from.state.doc.toString();
    const enter = (from: EditorView) => {
      const word = /[\w$]*$/.exec(from.state.sliceDoc(0, from.state.selection.main.head))?.[0];
      // What was typed in full needs no completion.
      if (completionStatus(from.state) === "active" && selectedCompletion(from.state)?.label !== word) return acceptCompletion(from);
      closeCompletion(from);
      latest.current.onEnter?.(textOf(from));
      return true;
    };
    const escape = () => {
      latest.current.onEscape?.();
      return latest.current.onEscape !== undefined;
    };
    const keep = (from: EditorView) => {
      latest.current.onKeep?.(textOf(from));
      return true;
    };
    const editor = new EditorView({
      parent: box.current,
      state: EditorState.create({
        doc: value,
        extensions: [
          java(), highlighting, floating, lineLook, history(), drawSelection(), closeBrackets(), bracketMatching(),
          placeholder ? hint(placeholder) : [],
          // A single line, whatever is pasted.
          EditorView.clipboardInputFilter.of((text) => text.replace(/\s*\n\s*/g, " ")),
          EditorState.transactionFilter.of((tr) => (tr.newDoc.lines > 1 ? [] : tr)),
          tooltips({ parent: document.body }),
          completeFrom(async (text, offset) => {
            const { scope } = latest.current;
            if (!scope) return { from: offset, items: [], complete: true };
            return call("debug.complete", { project: projectId(), ...scope, text, offset });
          }),
          Prec.highest(keymap.of([{ key: "Mod-Shift-Enter", run: keep }, { key: "Enter", run: enter }])),
          keymap.of([...closeBracketsKeymap, ...completionKeymap, { key: "Escape", run: escape }, ...historyKeymap, ...defaultKeymap.filter((b) => b.key !== "Mod-Enter")]),
          EditorView.contentAttributes.of({ "aria-label": label }),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) latest.current.onChange?.(update.state.doc.toString());
            if (update.focusChanged && !update.view.hasFocus) latest.current.onBlur?.(update.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = editor;
    if (autoFocus) {
      editor.focus();
      editor.dispatch({ selection: { anchor: 0, head: editor.state.doc.length } });
    }
    return () => {
      view.current = null;
      editor.destroy();
    };
  }, []);

  useImperativeHandle(props.handle, () => ({
    set: (text) => view.current?.dispatch({ changes: { from: 0, to: view.current.state.doc.length, insert: text }, selection: { anchor: text.length } }),
    select: () => {
      view.current?.focus();
      view.current?.dispatch({ selection: { anchor: 0, head: view.current.state.doc.length } });
    },
  }));

  return <div ref={box} className={`expression ${props.className ?? ""}`} onKeyDown={(e) => e.stopPropagation()} />;
}
