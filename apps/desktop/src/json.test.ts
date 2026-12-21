import { expect, it } from "vitest";
import { compactJson, holdsJson, prettyJson } from "./json";

it("gives every value a line", () => {
  expect(prettyJson('{"id":9007199254740993,"tags":["a, b","c:d"],"none":{},"empty":[ ],"ok":true}')).toBe(
    `{
  "id": 9007199254740993,
  "tags": [
    "a, b",
    "c:d"
  ],
  "none": {},
  "empty": [],
  "ok": true
}`,
  );
  expect(prettyJson('"a \\" { b"')).toBe('"a \\" { b"');
  expect(prettyJson("1.50")).toBe("1.50");
  expect(prettyJson("{a:1}")).toBeNull();
});

it("goes back to one line", () => {
  const text = '{"a":[1,2,{"b":"x y"}],"c":1e400}';
  expect(compactJson(prettyJson(text) ?? "")).toBe(text);
  expect(compactJson("nothing")).toBeNull();
});

it("knows what is worth it", () => {
  expect(holdsJson(' {"a":1}')).toBe(true);
  expect(holdsJson("[broken")).toBe(false);
  expect(holdsJson("12")).toBe(false);
});
