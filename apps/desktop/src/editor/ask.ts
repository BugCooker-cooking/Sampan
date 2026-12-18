// The way from the code to the field where one can ask for values.

import { activeSession } from "../debugging";
import { set } from "../state";
import { editor } from "./documents";

let ask: ((text: string) => void) | null = null;

/** Called by the field while it is there. */
export function onAsked(listener: (text: string) => void): () => void {
  ask = listener;
  return () => {
    if (ask === listener) ask = null;
  };
}

/** Puts the cursor into the field, and asks for what is selected in the editor. */
export function askAbout(): void {
  if (!activeSession()?.seen) return;
  const view = editor();
  const { from, to } = view?.state.selection.main ?? { from: 0, to: 0 };
  const text = view && view.hasFocus ? view.state.sliceDoc(from, to).trim() : "";
  if (ask) return ask(text);
  set({ bottom: "debug" });
  // The field is only just being drawn.
  requestAnimationFrame(() => ask?.(text));
}
