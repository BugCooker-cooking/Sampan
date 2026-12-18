import { describe, expect, it } from "vitest";
import { escapesIn, escapeTyped, writesEscapes } from "./escapes";

describe("escaped characters", () => {
  it("are found where Java reads them", () => {
    const line = String.raw`greeting=\u4F60\u597D \\u4e2d \uD83D\uDE00 \u0020 \u12`;
    expect(escapesIn(line).map((e) => [line.slice(e.from, e.to), e.char])).toEqual([
      [String.raw`\u4F60`, "你"],
      [String.raw`\u597D`, "好"],
      [String.raw`\uD83D\uDE00`, "😀"],
    ]);
  });

  it("tell how a file writes its characters", () => {
    expect(writesEscapes("# 中文注释\nname=\\u4E2D\\u6587\n")).toBe(true);
    expect(writesEscapes("name=中文\nother=\\u4E2D\n")).toBe(false);
    expect(writesEscapes("name=plain\n")).toBe(false);
  });

  it("are written for what was typed, as the file writes them", () => {
    expect(escapeTyped("# 注释\nname=\\u4e2d文 😀\n")).toBe("# 注释\nname=\\u4e2d\\u6587 \\ud83d\\ude00\n");
    expect(escapeTyped("a=\\u4E2D\nb=文")).toBe("a=\\u4E2D\nb=\\u6587");
    expect(escapeTyped("b=文")).toBe("b=\\u6587");
  });
});
