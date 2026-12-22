import { expect, test } from "vitest";
import type { SpringInput } from "./bindings/SpringInput";
import type { SpringRoute } from "./bindings/SpringRoute";
import type { SpringEnvironment } from "./bindings/SpringEnvironment";
import { localUrl, prepare, prettyResponse, privateFields, requestFields, requestOrigin } from "./springHttp";

const env = (entries: Record<string, string>): SpringEnvironment => ({
  profiles: ["dev"], knownProfiles: [],
  properties: Object.entries(entries).map(([name, value]) => ({
    name, value, unresolved: value.includes("${"), sources: [],
  })),
});
const route: SpringRoute = {
  method: "GET", url: "/invoices/{id:[0-9]{2}}/{part}", path: "/src/Invoices.java",
  handler: "Orders.list", span: { line: 0, column: 0, endColumn: 0 }, consumes: null,
  inputs: [
    { kind: "path", name: "id", required: true, defaultValue: null, ty: "int" },
    { kind: "query", name: "q", required: true, defaultValue: null, ty: "String" },
    { kind: "header", name: "X-Client", required: false, defaultValue: null, ty: "String" },
  ],
};
const draft = { url: "http://127.0.0.1:8080", method: "GET", headers: "", body: "" };

test("profile configuration can never select a remote host", () => {
  expect(localUrl(env({ "server.port": "9422", "server.ssl.enabled": "true", "server.servlet.context-path": "/api/", "spring.mvc.servlet.path": "/v1" }))).toBe("https://127.0.0.1:9422/api/v1");
  expect(localUrl(env({ "server.address": "https://example.org" }))).toBe("http://127.0.0.1:8080/");
  expect(localUrl(env({ "server.port": "0" }))).toBe("");
  expect(localUrl(env({ "server.port": "${PORT}" }))).toBe("");
  expect(localUrl(env({ "server.servlet.context-path": "//example.org/path" }))).toBe("http://127.0.0.1:8080/example.org/path");
  expect(localUrl(env({ "server.servlet.context-path": "/redirect?evil" }))).toBe("");
});

test("path values are individual segments and query values are encoded", () => {
  const inputs = requestFields(route);
  expect(inputs.map((p) => p.name)).toEqual(["id", "q", "X-Client", "part"]);
  const request = { ...draft, url: draft.url + route.url };
  expect(prepare(request, inputs, [])).toEqual({ error: "required" });
  expect(prepare(request, inputs, ["12", "a/b & ?", "shop", "a/b"])).toEqual({ confirm: false, request: {
    method: "GET", url: draft.url + "/invoices/12/a%2Fb?q=a%2Fb+%26+%3F", headers: "X-Client: shop", body: "",
  } });
  expect(prepare(request, inputs, ["12", "a", "shop", ".."])).toEqual({ error: "url" });
});

test("unsupported methods and header injection never lead to a prepared request", () => {
  const headers: SpringInput[] = [{ ...route.inputs[2]!, name: "X-Invalid: text" }];
  expect(prepare(draft, headers, ["A"])).toEqual({ error: "header" });
  expect(prepare(draft, [route.inputs[2]!], ["A\r\nHost: other"])).toEqual({ error: "header" });
  for (const url of ["file:///tmp/text", "https://user:secret@host", "http://127.0.0.1/{id}", "https://host/#ref", "http://127.0.0.1:0/"]) {
    expect(prepare({ ...draft, url }, [], [])).toEqual({ error: "url" });
  }
  expect(prepare({ ...draft, method: "TRACE" }, [], [])).toEqual({ error: "method" });
});

test("route values cannot supply a hostname or port", () => {
  for (const url of ["https://{id}/path", "http://127.0.0.1:{id}/", "http:///{id}/path"]) {
    expect(prepare({ ...draft, url }, [route.inputs[0]!], ["3333"])).toEqual({ error: "url" });
  }
  expect(requestOrigin("https://FOO.test:443/{id}")).toBe(requestOrigin("https://foo.test/a?q=b"));
  expect(requestOrigin("http://127.0.0.1:9999")).not.toBe(requestOrigin(draft.url));
});

test("named credentials require confirmation and are excluded from unfinished drafts", () => {
  for (const request of [
    { ...draft, headers: "X-Id: demo\nAuthorization: Bearer abc" },
    { ...draft, headers: "cookie: a=b" },
    { ...draft, headers: "X-Api-Key: internal" },
    { ...draft, url: draft.url + "?access_token=password" },
  ]) {
    expect(privateFields(request, [], [])).toBe(true);
    expect(prepare(request, [], [])).toMatchObject({ confirm: true });
  }
  const fields = [{ ...route.inputs[2]!, name: "X-Access-Token" }];
  expect(privateFields(draft, fields, [])).toBe(false);
  expect(privateFields(draft, fields, ["abc"])).toBe(true);
  expect(prepare(draft, fields, ["abc"])).toMatchObject({ confirm: true });
});

test("nonlocal destinations and writes call for explicit confirmation", () => {
  for (const req of [{ ...draft, url: "https://example.org" }, { ...draft, method: "POST" }, { ...draft, method: "DELETE" }]) {
    expect(prepare(req, [], [])).toMatchObject({ confirm: true });
  }
  expect(prepare({ ...draft, body: "unused" }, [], [])).toMatchObject({ confirm: false, request: { body: "" } });
});

test("JSON preview keeps large Java identifiers and escapes untouched", () => {
  const text = '{"id":9223372036854775807,"note":"hello, \\"paid\\""}';
  expect(prettyResponse(text)).toBe('{\n  "id": 9223372036854775807,\n  "note": "hello, \\"paid\\""\n}');
  expect(prettyResponse("{ }")).toBe("{}");
  expect(prettyResponse("{bad")).toBeUndefined();
  expect(prettyResponse("[".repeat(99) + "]".repeat(99))).toBeUndefined();
});
