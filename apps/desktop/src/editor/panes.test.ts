import { describe, expect, it } from "vitest";
import { removeTab, reorder, restoreGroups, selectTab, type Split } from "./panes";

const initial: Split = { first: "a", second: "b", focus: "first", axis: "right", groups: { first: ["a", "c"], second: ["b"] } };

describe("split tab groups", () => {
  it("selects an already open tab in its own group and inserts new files beside the focused tab", () => {
    const next = selectTab(initial, "b");
    expect(next.focus).toBe("second");
    expect(selectTab(next, "d").groups).toEqual({ first: ["a", "c"], second: ["b", "d"] });
    expect(selectTab(initial, "d").groups.first).toEqual(["a", "d", "c"]);
  });
  it("can show two copies without duplicate entries in either group", () => {
    const both = selectTab(initial, "a", "second");
    expect(selectTab(both, "a")).toBe(both);
    expect(removeTab(both, "a", "first", () => true)).toMatchObject({ first: "c", second: "a", groups: { first: ["c"], second: ["b", "a"] } });
    expect(removeTab(initial, "b", "second", () => true)).toBeNull();
  });
  it("reorders without mutating the prior order or duplicating a shared tab", () => {
    expect(reorder(initial.groups.first, "c", "a")).toEqual(["c", "a"]);
    expect(reorder(initial.groups.first, "a")).toEqual(["c", "a"]);
    expect(initial.groups.first).toEqual(["a", "c"]);
  });
  it("restores old layouts, filters stale entries and retains the focused copy", () => {
    const legacy = {first:"a", second:"b", axis:"down"} as Split;
    expect(restoreGroups(legacy, ["c", "a", "b"], "b")).toMatchObject({ focus: "second", groups: {first:["c", "a"], second:["b"]} });
    const both = selectTab(initial, "a", "second");
    expect(restoreGroups(both, ["a", "d"], "a")).toMatchObject({ focus: "second", groups: {first:["a", "d"], second:["a"]} });
    expect(restoreGroups(initial, ["b"], "b")).toBeNull();
  });
});
