import { expect, test } from "vitest";
import { currentReviews, isNewer, latest, nextFile, reviewed } from "./activityModel";
import type { Activity } from "./bindings/Activity";
import type { ActivityFile } from "./bindings/ActivityFile";

const order: ActivityFile = { path: "Order.java", kind: "modified", revision: 4, added: 1, removed: 0, line: 8 };
const note: ActivityFile = { ...order, path: "new.md", kind: "added", revision: 2 };
const state: Activity = {
  session: 2, kind: "shell", files: [order, note], skipped: 0, running: true, revision: 5, terminal: 12, prompted: false, shared: null, progress: [],
  connected: true, location: { path: "Item.java", revision: 3, line: 7, column: 2 },
};

test("a stale event, duplicate response or cleared session cannot come back", () => {
  expect(isNewer(2, state, 1, { ...state, revision: 200 })).toBe(false);
  expect(isNewer(2, state, 2, { ...state, revision: 4 })).toBe(false);
  expect(isNewer(2, state, 2, state)).toBe(false);
  expect(isNewer(2, state, 2, null)).toBe(true);
  expect(isNewer(2, null, 2, state)).toBe(false);
  expect(isNewer(2, null, 3, { ...state, revision: 1, session: 3 })).toBe(true);
});

test("only a newer file edit or explicit location moves the editor", () => {
  expect(latest(state)).toEqual(order);
  expect(latest(state, 4)).toBeUndefined();
  const location = { path: "Order.java", line: 2, column: 4, revision: 6 };
  expect(latest({ ...state, location }, 5)).toEqual(location);
  expect(latest({ ...state, files: [] }, 5)).toBeUndefined();
});

test("review wraps at either end, and a new edit needs review again", () => {
  expect(nextFile(state.files, order.path, -1)).toEqual(note);
  expect(nextFile(state.files, note.path, 1)).toEqual(order);
  expect(nextFile(state.files, note.path, 0)).toEqual(note);
  expect(nextFile([], note.path, -1)).toBeUndefined();
  const seen = { [order.path]: 4 };
  expect(reviewed(seen, order)).toBe(true);
  expect(reviewed(seen, { ...order, revision: 5 })).toBe(false);
});

test("review state only retains files with the same path and version", () => {
  const seen = { [order.path]: 4, [note.path]: 2, "removed.md": 1 };
  expect(currentReviews(seen, [{ ...order, revision: 9 }, note])).toEqual({ [note.path]: 2 });
  expect(currentReviews(seen, [])).toEqual({});
});
