// Keys that are typed while a change is on its way from the host wait for it.
// They land in the new code, as they would if the change were instant, rather
// than in the old code, which would also make the change come too late to be
// put in.

import { EditorView, runScopeHandlers } from "@codemirror/view";
import { editor } from "./documents";

/** A host that takes longer than this no longer holds anybody up. */
const MOST = 2000;

/** The keys of this round of waiting, which may be for several jobs. */
let held: KeyboardEvent[] | null = null;
let jobs = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

function hold(e: KeyboardEvent): void {
  // Escape gets out of things, text that is being composed is no key, and a
  // shortcut of the window has been taken care of.
  if (!held || e.key === "Escape" || e.isComposing || e.key === "Process" || e.defaultPrevented) return;
  // Only what is typed into the code waits. Dialogs and their fields, which a
  // job may be waiting for, answer at once.
  const view = editor();
  if (!view || !(e.target instanceof Node) || !view.contentDOM.contains(e.target)) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  held.push(e);
}

const printable = (e: KeyboardEvent) => e.key.length === 1 && !e.metaKey && !e.ctrlKey;

/** Types as if the keys were pressed now. If a dialog has the focus by then, they were not meant for it. */
function replay(keys: KeyboardEvent[]): void {
  for (const e of keys) {
    const view = editor();
    if (!view?.hasFocus) return;
    if (runScopeHandlers(view, e, "editor") || !printable(e)) continue;
    // As typing does, so that brackets close and completion starts.
    const { from, to } = view.state.selection.main;
    const insert = () => view.state.update(view.state.replaceSelection(e.key), { userEvent: "input.type", scrollIntoView: true });
    if (!view.state.facet(EditorView.inputHandler).some((handler) => handler(view, from, to, e.key, insert))) view.dispatch(insert());
  }
}

function release(): void {
  clearTimeout(timer);
  window.removeEventListener("keydown", hold, true);
  const keys = held ?? [];
  held = null;
  jobs = 0;
  replay(keys);
}

/** Runs something that changes the code, and holds the keys until it has. */
export async function holdKeys<T>(job: () => T | Promise<T>): Promise<T> {
  if (!held) {
    held = [];
    window.addEventListener("keydown", hold, true);
    timer = setTimeout(release, MOST);
  }
  const round = held;
  jobs++;
  try {
    return await job();
  } finally {
    // A job that ends after its round has been given up on changes nothing.
    if (held === round && --jobs === 0) release();
  }
}
