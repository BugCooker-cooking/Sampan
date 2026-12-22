import { Text } from "@codemirror/state";
import { beforeEach, expect, it, vi } from "vitest";
import type { CodeValue } from "../bindings/CodeValue";
import { isStill, position } from "../debugging";
import { call } from "../host/api";
import { valueTooltip } from "./valueTooltip";

vi.mock("../debugging", () => ({ isStill: vi.fn(), position: vi.fn() }));
vi.mock("../host/api", () => ({ call: vi.fn() }));
vi.mock("./Values", () => ({ Values: () => null }));
const frame = { run: 1, stop: 3, thread: 5, frame: 0 };
const cursor = { path: "Sample.java", text: "int n = 1;", offset: 4, libraryType: null };
const doc = Text.of([cursor.text]);
const reply: CodeValue = {
  expression: "n", span: { line: 0, column: 4, endColumn: 5 },
  value: { name: "n", role: "local", kind: "number", typeName: "int", text: "1", cut: false, children: null, object: 0, trouble: null },
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(position).mockReturnValue(frame);
  vi.mocked(isStill).mockReturnValue(true);
  vi.mocked(call).mockResolvedValue(reply);
});

it("leaves ordinary hovers to the editor and shows a stopped value only on its own range", async () => {
  vi.mocked(position).mockReturnValueOnce(null);
  expect(await valueTooltip(doc, cursor)).toBeNull();
  expect(call).not.toHaveBeenCalled();
  expect(await valueTooltip(doc, cursor)).toMatchObject({ pos: 4, end: 5 });
  expect(call).toHaveBeenCalledWith("debug.hover", { ...frame, ...cursor });
});

it("drops a hover if the frame changes or a different stopped program becomes active", async () => {
  const stepped = valueTooltip(doc, cursor);
  vi.mocked(isStill).mockReturnValue(false);
  expect(await stepped).toBeNull();
  vi.mocked(isStill).mockReturnValue(true);
  const switched = valueTooltip(doc, cursor);
  vi.mocked(position).mockReturnValue({ ...frame, run: 2 });
  expect(await switched).toBeNull();
});
