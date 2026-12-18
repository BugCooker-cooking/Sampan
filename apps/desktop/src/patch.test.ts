import { describe, expect, it } from "vitest";
import { applyEdits, dedent, newFileLines, previewLines } from "./patch";

const shown = (lines: { kind: string; text: string }[]) => lines.map(({ kind, text }) => `${{ same: " ", removed: "-", added: "+", gap: "⋯" }[kind]}${text}`).join("\n");

describe("changes to a text", () => {
  it("applies edits that count the old text", () => {
    const text = "int a = 1;\nint b = 2;\n";
    expect(applyEdits(text, [{ from: 8, to: 9, text: "10" }, { from: 19, to: 20, text: "20" }])).toBe("int a = 10;\nint b = 20;\n");
    expect(applyEdits("", [{ from: 0, to: 0, text: "class A {}\n" }])).toBe("class A {}\n");
  });

  it("counts UTF-16 units, as the host does", () => {
    expect(applyEdits("名字 = 1;", [{ from: 5, to: 6, text: "2" }])).toBe("名字 = 2;");
  });

  it("shows what goes and what comes, with a line around it", () => {
    const text = "class A {\n    void run() {\n        go(1 + 2);\n    }\n}\n";
    const at = text.indexOf("1 + 2");
    const edits = [
      { from: text.indexOf("        go"), to: text.indexOf("        go"), text: "        int sum = 1 + 2;\n" },
      { from: at, to: at + 5, text: "sum" },
    ];
    expect(shown(previewLines(text, edits))).toBe(["     void run() {", "-        go(1 + 2);", "+        int sum = 1 + 2;", "+        go(sum);", "     }"].join("\n"));
  });

  it("keeps parts that are far apart apart", () => {
    const lines = Array.from({ length: 30 }, (_, i) => `line ${i}`);
    const text = `${lines.join("\n")}\n`;
    const first = text.indexOf("line 2\n");
    const last = text.indexOf("line 25");
    const result = previewLines(text, [{ from: first, to: first, text: "new\n" }, { from: last, to: last + 7, text: "changed" }]);
    expect(shown(result)).toBe([" line 1", "+new", " line 2", "⋯", " line 24", "-line 25", "+changed", " line 26"].join("\n"));
  });

  it("leaves out context that is empty", () => {
    const text = "import a.B;\n\nclass A {}\n";
    expect(shown(previewLines(text, [{ from: 0, to: 12, text: "" }]))).toBe("-import a.B;");
    expect(shown(previewLines(`\n\n${text}`, [{ from: 2, to: 14, text: "" }]))).toBe("-import a.B;");
  });

  it("shows a new file as it begins", () => {
    expect(shown(newFileLines([{ from: 0, to: 0, text: "package a;\n\npublic class B {\n}\n" }]))).toBe("+package a;\n+\n+public class B {\n+}");
  });

  it("moves code to the left", () => {
    expect(dedent([{ kind: "same", text: "        a();" }, { kind: "gap", text: "" }, { kind: "added", text: "    b();" }, { kind: "same", text: "" }]).map((line) => line.text)).toEqual(["    a();", "", "b();", ""]);
  });
});
