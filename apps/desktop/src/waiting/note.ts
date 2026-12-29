// What to tell the agent next, written down while it is still at work. One
// note for each project, on this computer only.
import { create } from "zustand";

const keyOf = (root: string) => `agent.note.${root}`;

const useNotes = create<{ notes: Record<string, string> }>()(() => ({ notes: {} }));

function stored(root: string): string {
  try { return localStorage.getItem(keyOf(root)) ?? ""; }
  catch { return ""; }
}

export function useNote(root: string): string {
  return useNotes((s) => s.notes[root]) ?? stored(root);
}

export function writeNote(root: string, text: string): void {
  useNotes.setState(({ notes }) => ({ notes: { ...notes, [root]: text } }));
  try {
    if (text) localStorage.setItem(keyOf(root), text);
    else localStorage.removeItem(keyOf(root));
  } catch { /* It lasts as long as this window. */ }
}
