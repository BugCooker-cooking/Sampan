import { describe, expect, it } from "vitest";
import { fits, refine, score } from "./match";

describe("fits", () => {
  it("accepts prefixes in any case and the starts of words", () => {
    for (const typed of ["get", "GETO", "gOI", "geOrIt"]) expect(fits(typed, "getOrderItems"), typed).toBe(true);
    expect(fits("LQW", "LambdaQueryWrapper")).toBe(true);
    expect(fits("s8", "toStringUtf8")).toBe(false);
  });
  it("rejects letters from the middle of words", () => {
    for (const typed of ["rder", "gtems", "items"]) expect(fits(typed, "getOrderItems"), typed).toBe(false);
  });
});

it("offers substrings after three letters even when an earlier filter hid them", () => {
  const all = ["orderName", "getOrderId", "orderNumber"].map((label) => ({ label }));
  expect(refine(all, "", "or")).toEqual([all[0], all[2]]);
  expect(refine(all, "", "ord")).toEqual([all[0], all[2], all[1]]);
  expect(refine(all.slice(0, 1), "o", "ord")).toBeNull();
  expect(refine(all, "", "order.")).toBeNull();
  expect(score("订单", "get订单")).toBe(-1);
  expect(score("订单号", "get订单号")).toBe(20);
});

it("recognises Unicode, underscore and number boundaries without recursive backtracking", () => {
  for (const [name, typed] of [
    ["find_users", "fu"], ["setÖffnen2", "sö2"], ["查询_订单", "查订"], ["ABBC", "abc"],
  ] as const) expect(fits(typed, name)).toBe(true);
  expect(fits("A".repeat(100) + "Z", "A".repeat(220))).toBe(false);
});
