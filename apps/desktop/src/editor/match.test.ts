import { describe, expect, it } from "vitest";
import { fits } from "./match";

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
