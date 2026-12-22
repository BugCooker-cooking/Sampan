import type { SpringEnvironment } from "./bindings/SpringEnvironment";
import type { SpringInput } from "./bindings/SpringInput";
import type { SpringRequest } from "./bindings/SpringRequest";
import type { SpringRoute } from "./bindings/SpringRoute";

export const methods = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
export const canBody = (method: string) => !["GET", "HEAD", "OPTIONS"].includes(method);

// Application settings can supply a port and a path, never a remote host.
// A random, unresolved or invalid port needs an explicit address.
export function localUrl(environment?: SpringEnvironment): string {
  const read = (name: string) => environment?.properties.find((p) => p.name.replace(/-/g, "").toLowerCase() === name);
  const port = read("server.port");
  const ssl = read("server.ssl.enabled");
  const context = read("server.servlet.contextpath") ?? read("server.contextpath");
  const prefix = read("spring.mvc.servlet.path");
  const parts = [context, prefix].map((item) => item?.value?.replace(/^\/+|\/+$/g, "") ?? "");
  const value = port ? port.value : "8080";
  if (!value || !/^\d{1,5}$/.test(value) || Number(value) < 1 || Number(value) > 65535 ||
    [port, ssl, context, prefix].some((p) => p?.unresolved || p?.value === null) ||
    parts.some((s) => /[?#\\{}]/.test(s))) return "";
  return (ssl?.value?.toLowerCase() === "true" ? "https" : "http") + "://127.0.0.1:" + value +
    "/" + parts.filter(Boolean).join("/");
}

const variable = /\{([\w.-]+)(?::(?:[^{}]|\{\d+(?:,\d*)?\})+)?\}/g;

export function requestFields(route?: SpringRoute): SpringInput[] {
  if (!route) return [];
  const fields = route.inputs.filter((p) => p.kind !== "body");
  const present = new Set(fields.filter((p) => p.kind === "path").map((p) => p.name));
  for (const match of route.url.matchAll(variable)) {
    const name = match[1]!;
    if (present.has(name)) continue;
    present.add(name);
    fields.push({ kind: "path", name, required: true, ty: "", defaultValue: null });
  }
  return fields;
}

type Draft = Omit<SpringRequest, "confirmed">;
type Prepared = { error: "url" | "header" | "required" | "method" } | { request: Draft; confirm: boolean };

// Keep in sync with the host's sensitive property names. Named credential
// fields and direct authentication headers must not survive a form switch.
export function isSensitive(name: string) {
  const compact = name.replace(/[._-]/g, "");
  return /(?:^|[._-])(?:user|login|pass|pwd|key|auth)$/i.test(name) ||
    /password|passwd|secret|token|credential|privatekey|accesskey|sessionid|authkey|keystore|truststore|clientkey|signingkey|connectionstring|authorization|privatepem|username|apikey|cookie/i.test(compact);
}

function readTarget(address: string) {
  if (!/^https?:\/\/[^/\s{}?#@\\]+(?:[/?#]|$)/.test(address) || /[\\\r\n\t]/.test(address)) return;
  try {
    const target = new URL(address);
    if (!target.username && !target.password && target.port !== "0" && !target.hash) return target;
  } catch { /* A partially typed address. */ }
}

export const requestOrigin = (address: string) => readTarget(address.trim())?.origin;

export function privateFields(draft: Draft, fields: SpringInput[], values: string[]) {
  const url = readTarget(draft.url.trim());
  return !url || Array.from(url.searchParams.keys()).some(isSensitive) ||
    draft.headers.split("\n").some((line) => isSensitive(line.split(":", 1)[0]!.trim())) ||
    fields.some((field, i) => values[i] && isSensitive(field.name));
}

export function prepare(draft: Draft, fields: SpringInput[], values: string[]): Prepared {
  if (!methods.includes(draft.method)) return { error: "method" };
  const headers = [draft.headers.trim()];
  const query = new URLSearchParams();
  const params = new Map<string, string>();
  for (const [index, field] of fields.entries()) {
    const value = values[index] ?? "";
    if (!value) {
      if (field.required) return { error: "required" };
      continue;
    }
    if (field.kind === "query") query.append(field.name, value);
    if (field.kind === "path") params.set(field.name, value);
    if (field.kind === "header") {
      if (!/^[!#$%&'*+.^_|`~0-9a-z-]+$/i.test(field.name) || /[\r\n]/.test(value)) return { error: "header" };
      headers.push(field.name + ": " + value);
    }
  }
  const origin = requestOrigin(draft.url);
  if (!origin) return { error: "url" };
  const address = draft.url.trim().replace(variable, (all, name) => {
    const v = params.get(name);
    return !v || v === "." || v === ".." ? all : encodeURIComponent(v);
  });
  if (!/^https?:\/\//.test(address) || /[{}\\\r\n]/.test(address)) return { error: "url" };
  try {
    const url = new URL(address);
    if (url.origin !== origin) return { error: "url" };
    // Preserve the original query text (including signatures) when no fields
    // were supplied. A controller path never decides the service hostname.
    for (const [name, value] of query.entries()) url.searchParams.append(name, value);
    const confirm = canBody(draft.method) || !["127.0.0.1", "[::1]"].includes(url.hostname) || privateFields(draft, fields, values);
    return { confirm, request: {
      url: url.href, method: draft.method, headers: headers.filter(Boolean).join("\n"),
      body: canBody(draft.method) ? draft.body : "",
    } };
  } catch {
    return { error: "url" };
  }
}

/** Format small JSON response bodies without re-serializing numbers (Java
 * long identifiers often exceed the precision of JavaScript's Number). */
export function prettyResponse(text: string): string | undefined {
  if (text.length > 256 * 1024 || !/^\s*[\[{]/.test(text)) return;
  try { JSON.parse(text); } catch { return; }
  let level = 0, quoted = false, out = "";
  const line = () => "\n" + "  ".repeat(level);
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]!;
    if (quoted) {
      out += ch;
      if (ch === "\\") out += text[++i];
      else if (ch === '"') quoted = false;
    } else if (ch === '"') {
      quoted = true;
      out += ch;
    } else if (ch === "{" || ch === "[") {
      let next = i + 1;
      while (/\s/.test(text[next] ?? "")) next++;
      if (text[next] === (ch === "{" ? "}" : "]")) {
        out += ch + text[next];
        i = next;
        continue;
      }
      if (++level > 32) return;
      out += ch + line();
    } else if (ch === "}" || ch === "]") {
      level--;
      out += line() + ch;
    } else if (ch === ",") out += "," + line();
    else if (ch === ":") out += ": ";
    else if (!/\s/.test(ch)) out += ch;
    if (out.length > 512 * 1024) return;
  }
  return out;
}
