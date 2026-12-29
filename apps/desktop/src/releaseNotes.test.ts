import { expect, test } from "vitest";
import { blocksOf, notesIn } from "./releaseNotes";

const notes = `- 界面重做
- 等 Agent 的时候有小船

### English

- A new look
- A boat to wait with`;

test("each language has its own part", () => {
  expect(notesIn("zh", notes)).toBe("- 界面重做\n- 等 Agent 的时候有小船");
  expect(notesIn("en", notes)).toBe("- A new look\n- A boat to wait with");
  expect(notesIn("en", "只有中文")).toBe("只有中文");
});

test("simple Markdown becomes text", () => {
  expect(blocksOf("## 新功能\n\n- **小船** 会靠岸\n- 用 `mvn test`\n  也行\n\n见[说明](https://example.com)。\n接着说\n\n1. 一\n2. 二")).toEqual([
    { kind: "heading", text: "新功能" },
    { kind: "list", items: ["小船 会靠岸", "用 mvn test 也行"] },
    { kind: "text", text: "见说明。 接着说" },
    { kind: "list", items: ["一", "二"] },
  ]);
  expect(blocksOf("")).toEqual([]);
});

test("markup of a page stays text", () => {
  expect(blocksOf("<img src=x onerror=alert(1)>")).toEqual([{ kind: "text", text: "<img src=x onerror=alert(1)>" }]);
});
