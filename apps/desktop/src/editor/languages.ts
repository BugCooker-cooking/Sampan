// Highlighting. Everything but Java is loaded when the first such file opens.

import { java } from "@codemirror/lang-java";
import { StreamLanguage, type StreamParser } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { baseName, extensionOf } from "../host/platform";
import { dialect, sqlColours } from "./dialects";

const legacy = async (parser: Promise<StreamParser<unknown>>) => StreamLanguage.define(await parser);

const loaders: Record<string, () => Promise<Extension>> = {
  xml: async () => (await import("@codemirror/lang-xml")).xml(),
  yaml: async () => (await import("@codemirror/lang-yaml")).yaml(),
  json: async () => (await import("@codemirror/lang-json")).json(),
  sql: async () => dialect.of(await sqlColours("other")),
  markdown: async () => (await import("@codemirror/lang-markdown")).markdown(),
  javascript: async () => (await import("@codemirror/lang-javascript")).javascript({ jsx: true, typescript: true }),
  html: async () => (await import("@codemirror/lang-html")).html(),
  css: async () => (await import("@codemirror/lang-css")).css(),
  properties: () => legacy(import("@codemirror/legacy-modes/mode/properties").then((m) => m.properties)),
  shell: () => legacy(import("@codemirror/legacy-modes/mode/shell").then((m) => m.shell)),
  docker: () => legacy(import("@codemirror/legacy-modes/mode/dockerfile").then((m) => m.dockerFile)),
  groovy: () => legacy(import("@codemirror/legacy-modes/mode/groovy").then((m) => m.groovy)),
  kotlin: () => legacy(import("@codemirror/legacy-modes/mode/clike").then((m) => m.kotlin)),
  toml: () => legacy(import("@codemirror/legacy-modes/mode/toml").then((m) => m.toml)),
};

const byExtension: Record<string, string> = {
  xml: "xml", pom: "xml", svg: "xml", xsd: "xml", iml: "xml",
  yml: "yaml", yaml: "yaml", json: "json", sql: "sql", md: "markdown",
  js: "javascript", jsx: "javascript", ts: "javascript", tsx: "javascript", mjs: "javascript", cjs: "javascript",
  html: "html", vue: "html", ftl: "html", css: "css", scss: "css", less: "css",
  properties: "properties", ini: "properties", toml: "toml", env: "properties", sh: "shell", bash: "shell", zsh: "shell",
  gradle: "groovy", groovy: "groovy", kts: "kotlin", kt: "kotlin",
};

export const isJava = (path: string, libraryType: string | null) => libraryType !== null || extensionOf(path) === "java";

/** The highlighting for a file: at once for Java, as a promise for the rest. */
export function languageFor(path: string, libraryType: string | null): Extension | Promise<Extension> {
  if (isJava(path, libraryType)) return java();
  const name = baseName(path).toLowerCase();
  const kind = name.startsWith("dockerfile") ? "docker" : name.startsWith(".env") ? "properties" : byExtension[extensionOf(path)];
  const load = kind ? loaders[kind] : undefined;
  return load ? load() : [];
}
