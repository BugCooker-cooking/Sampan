import { describe, expect, it } from "vitest";
import { besideOn, columnOn, mergeProjects, projectTabName, wholeOn } from "./companion";

const none = { width: 0, height: 0 };
/** A screen with a menu bar or a task bar of some height at the top. */
const screen = (x: number, y: number, width: number, height: number, bar: number, scale = 1) =>
  ({ scale, bounds: { x, y, width, height }, area: { x, y: y + bar, width, height: height - bar } });
const retina = screen(0, 0, 6016, 3164, 60, 2);
const wide = screen(-1920, -280, 1920, 1080, 40);
const placed = { ...retina, frame: { x: 1648, y: 406, width: 2720, height: 1720 } };

describe("where the companion window goes", () => {
  it("starts as a column between the menu bar and the dock", () => {
    expect(columnOn(retina, none)).toEqual({ x: 5376, y: 60, width: 640, height: 3104 });
  });
  it("does not assume that a screen starts at zero, or that a frame has no border", () => {
    expect(columnOn(wide, none)).toEqual({ x: -320, y: -240, width: 320, height: 1040 });
    expect(columnOn(screen(1760, 0, 1920, 1040, 0, 1.25), { width: 16, height: 39 })).toEqual({ x: 3264, y: 0, width: 400, height: 1001 });
  });
  it("puts back what the user left on the same screen, even if part of it is outside", () => {
    const outside = { ...retina, frame: { x: -300, y: 2000, width: 2720, height: 1720 } };
    expect(wholeOn(retina, none, outside)).toEqual(outside.frame);
    expect(columnOn(retina, none, outside)).toEqual(outside.frame);
  });
  it("leaves both where they are when the dock grows, unless they would be behind it", () => {
    const dock = { ...retina, area: { ...retina.area, height: 2980 } };
    const column = { ...retina, frame: { x: 3000, y: 600, width: 840, height: 1800 } };
    expect(columnOn(dock, none, column)).toEqual(column.frame);
    expect(wholeOn(dock, none, placed)).toEqual(placed.frame);
    expect(columnOn(dock, none, { ...retina, frame: columnOn(retina, none) })).toEqual({ x: 5376, y: 60, width: 640, height: 2980 });
  });
  it("keeps the size in points on another screen, and stays inside", () => {
    const small = screen(0, 0, 1280, 800, 40);
    expect(wholeOn(small, none, placed)).toEqual(small.area);
    expect(wholeOn(wide, none, placed)).toEqual({ x: -1360, y: -60, width: 1360, height: 860 });
    const narrow = { ...retina, frame: { x: 5000, y: 60, width: 900, height: 3104 } };
    expect(columnOn(wide, none, narrow)).toEqual({ x: -450, y: -240, width: 450, height: 1040 });
  });
  it("only makes room for a desktop app if there is not enough", () => {
    expect(besideOn(retina, none, placed.frame)).toBeNull();
    expect(besideOn(retina, none, { x: 4400, y: 200, width: 1640, height: 1720 })).toEqual({ x: 3924, y: 200, width: 2092, height: 1720 });
    const tiny = screen(0, 0, 1000, 540, 0);
    expect(besideOn(tiny, none, { x: 20, y: 20, width: 820, height: 520 })).toEqual(tiny.area);
    expect(besideOn(tiny, none, tiny.area)).toBeNull();
  });
});

describe("companion project updates", () => {
  const first = { id: 1, revision: 5, name: "shop", root: "/one/shop", skipped: 0,
    files: [{ path: "/one/shop/Cart.java", kind: "added" as const, added: 2, removed: 0, line: 1, revision: 5 }] };
  const second = { ...first, id: 2, root: "/two/shop", files: [] };
  it("distinguishes equal project names even when the parent directories match", () => {
    const a = { name: "shop", root: "D:\\work\\java\\shop" };
    const b = { name: "shop", root: "D:\\demo\\java\\shop" };
    expect(projectTabName(a, [a])).toBe("shop");
    expect(projectTabName(a, [a, b])).toBe("work / java / shop");
    expect(projectTabName(second, [first, second])).toBe("two / shop");
  });
  it("keeps unchanged data without treating an empty file list as a cache hit", () => {
    const previous = [first, second];
    expect(mergeProjects(previous, previous.map(p => ({ ...p, files: null })))).toBe(previous);
    expect(mergeProjects(previous, [{ ...first, revision: 6, files: [] }])[0]?.files).toEqual([]);
  });
  it("drops closed projects and never reuses a review after reopening the same path", () => {
    expect(mergeProjects([first, second], [{ ...second, files: null }])).toEqual([second]);
    expect(mergeProjects([first], [{ ...first, id: 3, files: [] }])[0]?.files).toEqual([]);
    expect(mergeProjects([first], [])).toEqual([]);
  });
});
