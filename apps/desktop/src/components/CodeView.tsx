import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching } from "@codemirror/language";
import { search, searchKeymap } from "@codemirror/search";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { useEffect, useRef } from "react";
import type { DatabaseKind } from "../bindings/DatabaseKind";
import { sqlColours } from "../editor/dialects";
import { languageFor } from "../editor/languages";
import { readingLook } from "../editor/setup";

/**
 * Code to look at and to copy, with its colours. `name` is that of a file it could be in, `database` what its SQL is for.
 * With `onChange`, one can write there too.
 */
export function CodeView({ text, name, database, className = "", wrap, autoFocus, extra = [], onChange }: {
  text: string;
  name: string;
  database?: DatabaseKind;
  className?: string;
  wrap?: boolean;
  autoFocus?: boolean;
  /** Looked at when the code changes, not when it alone does. */
  extra?: Extension;
  onChange?: (text: string) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const language = useRef<Extension>([]);
  const shown = useRef(text);
  shown.current = text;
  const changed = useRef(onChange);
  changed.current = onChange;
  const canWrite = onChange !== undefined;
  const writing = [
    history(), bracketMatching(), keymap.of([...historyKeymap, ...defaultKeymap.filter((binding) => binding.key !== "Mod-Enter")]),
    EditorView.updateListener.of((update) => update.docChanged && changed.current?.(update.state.doc.toString())),
  ];
  const stateOf = (doc: string) =>
    EditorState.create({
      doc,
      extensions: [readingLook, extra, language.current, wrap ? EditorView.lineWrapping : [], search({ top: true }), keymap.of(searchKeymap), canWrite ? writing : EditorState.readOnly.of(true)],
    });
  useEffect(() => {
    let alive = true;
    if (box.current) view.current = new EditorView({ parent: box.current, state: stateOf(shown.current) });
    if (autoFocus) view.current?.focus();
    void Promise.resolve(database ? sqlColours(database) : languageFor(name, null)).then((found) => {
      language.current = found;
      if (alive) view.current?.setState(stateOf(shown.current));
    });
    return () => {
      alive = false;
      view.current?.destroy();
      view.current = null;
    };
  }, [name, database, wrap, canWrite]);
  useEffect(() => {
    if (view.current && view.current.state.doc.toString() !== text) view.current.setState(stateOf(text));
  }, [text]);
  return <div ref={box} className={`code-view ${className}`} />;
}
