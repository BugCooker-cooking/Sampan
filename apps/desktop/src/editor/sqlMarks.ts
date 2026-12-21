// What an editor knows of the statements in it: where they are, and what has
// come of those that were run.

import { StateEffect, StateField } from "@codemirror/state";
import type { SqlStatement } from "../bindings/SqlStatement";

/** A statement that was run. It is forgotten as soon as somebody changes it. */
export interface Ran {
  id: number;
  from: number;
  to: number;
  look: "running" | "passed" | "failed";
  /** What is wrong, and the word it is about if that is known. */
  trouble: string;
  wrong: { from: number; to: number } | null;
}

interface Marks {
  statements: readonly SqlStatement[];
  runs: readonly Ran[];
}

/** For this version of the text. */
export const setStatements = StateEffect.define<readonly SqlStatement[]>();
export const began = StateEffect.define<{ id: number; from: number; to: number }>();
/** `at` is counted from the start of the statement. */
export const ended = StateEffect.define<{ id: number; look: "passed" | "failed"; trouble?: string; at?: [number, number] | null }>();
export const cancelled = StateEffect.define<{ id: number }>();

export const sqlMarks = StateField.define<Marks>({
  create: () => ({ statements: [], runs: [] }),
  update(marks, tr) {
    let { statements, runs } = marks;
    if (tr.docChanged) {
      const { changes } = tr;
      const map = <T extends { from: number; to: number }>(one: T): T => ({ ...one, from: changes.mapPos(one.from, 1), to: changes.mapPos(one.to, 1) });
      statements = statements.map(map).filter((s) => s.from < s.to);
      runs = runs.filter((run) => !changes.touchesRange(run.from, run.to)).map((run) => ({ ...map(run), wrong: run.wrong && map(run.wrong) }));
    }
    for (const effect of tr.effects) {
      if (effect.is(setStatements)) statements = effect.value;
      else if (effect.is(cancelled)) runs = runs.filter((run) => run.id !== effect.value.id);
      else if (effect.is(began)) {
        const { id, from, to } = effect.value;
        runs = [...runs.filter((run) => run.to <= from || run.from >= to), { id, from, to, look: "running", trouble: "", wrong: null }];
      } else if (effect.is(ended)) {
        const { id, look, trouble = "", at } = effect.value;
        runs = runs.map((run) => (run.id === id ? { ...run, look, trouble, wrong: at ? { from: run.from + at[0], to: Math.min(run.to, run.from + at[1]) } : null } : run));
      }
    }
    return statements === marks.statements && runs === marks.runs ? marks : { statements, runs };
  },
});
