import { expect, test } from "vitest";
import { failureDraft } from "./diagnostics";

test("limits the diagnostic draft to errors and hides common credentials", () => {
  const problem = { path: "/work/app/A.java", span: { line: 4, column: 0, endColumn: 5 } };
  const text = failureDraft("/work/app", [
    { ...problem, severity: "warning", message: "warning should be absent" },
    { ...problem, severity: "error", message: 'token=abc password: "my password" Bearer whatever https://user:secret@host/api' },
  ], []);
  expect(text).toContain("A.java:5:1 ");
  expect(text).not.toMatch(/\/work|warning|abc|my password|whatever|user:secret/);
  expect(text).toContain("https://***@host/api");
  expect(failureDraft("/work/app",[],[])).toBe("");
});
