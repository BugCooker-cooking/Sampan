import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { follow } from "./debug";

const code = `class Order {
    void pay() {
        check();
        state = PAID;
    }
}
`;

/** The line a breakpoint is in after a change, or null if it is gone. */
function after(line: number, change: { from: string; to: string }): string | null {
  const before = EditorState.create({ doc: code });
  const from = code.indexOf(change.from);
  const { changes, newDoc } = before.update({ changes: { from, to: from + change.from.length, insert: change.to } });
  const at = follow(before.doc.line(line).from, before.doc, newDoc, changes);
  return at === null ? null : newDoc.lineAt(at).text.trim();
}

test("a breakpoint stays with its line", () => {
  expect(after(4, { from: "class", to: "/** New. */\nclass" })).toBe("state = PAID;");
  expect(after(4, { from: "check();", to: "check();\n        log();" })).toBe("state = PAID;");
  expect(after(4, { from: "        check();\n", to: "" })).toBe("state = PAID;");
  expect(after(4, { from: "state", to: "this.state" })).toBe("this.state = PAID;");
  expect(after(4, { from: "PAID;", to: "PAID;\n        log();" })).toBe("state = PAID;");
  expect(after(4, { from: "        state", to: "        log();\n        state" })).toBe("state = PAID;");
});

test("a line that is written again keeps its breakpoint", () => {
  expect(after(4, { from: "state = PAID;", to: "state = SHIPPED;" })).toBe("state = SHIPPED;");
});

test("a breakpoint goes with its line", () => {
  expect(after(4, { from: "        state = PAID;\n", to: "" })).toBe(null);
  expect(after(4, { from: "        check();\n        state = PAID;\n", to: "" })).toBe(null);
});
