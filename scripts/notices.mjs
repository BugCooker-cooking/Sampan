#!/usr/bin/env node
// Lists the open source software in the app, with the licence texts that have to
// come along with it. Stops if a package does not say how it may be used.
//   node scripts/notices.mjs <file> [target triple]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const repository = resolve(import.meta.dirname, "..");
const [file, target = /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1]] = process.argv.slice(2);
if (!file) throw new Error("Usage: node scripts/notices.mjs <file> [target triple]");

/** Some authors leave the text out of their packages. These are from their repositories. */
const kept = {
  "https://github.com/madsmtm/objc2": "objc2.txt",
  "https://github.com/Aleph-Alpha/ts-rs": "ts-rs.txt",
  "https://github.com/tree-sitter/tree-sitter-java": "tree-sitter-java.txt",
  "https://github.com/wravery/webview2-rs": "webview2.txt",
};

const read = (path) => readFileSync(path, "utf8").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").replace(/^\n+|\s+$/g, "");

function textsIn(folder) {
  return readdirSync(folder).sort().flatMap((name) => {
    if (!/^(licen[sc]e|copying|unlicense|notice|copyright)/i.test(name) || /\.(rs|[cm]?[jt]s|json|toml|html)$/i.test(name)) return [];
    const path = join(folder, name);
    return statSync(path).isDirectory() ? readdirSync(path).sort().map((inner) => read(join(path, inner))) : [read(path)];
  });
}

function fromNpm() {
  const app = join(repository, "apps/desktop");
  const dependencies = (folder) => Object.keys(JSON.parse(readFileSync(join(folder, "package.json"), "utf8")).dependencies ?? {}).map((name) => [name, folder]);
  const found = new Map();
  for (const todo = dependencies(app); todo.length;) {
    const [name, user] = todo.pop();
    let from = user;
    while (!existsSync(join(from, "node_modules", name)) && from !== dirname(from)) from = dirname(from);
    const folder = realpathSync(join(from, "node_modules", name));
    if (found.has(folder)) continue;
    const { version, license } = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
    found.set(folder, { name, version, license, page: `https://www.npmjs.com/package/${name}/v/${version}`, texts: textsIn(folder) });
    todo.push(...dependencies(folder));
  }
  return [...found.values()];
}

function fromCargo() {
  const { packages, resolve: { nodes } } = JSON.parse(execFileSync("cargo", ["metadata", "--format-version=1", "--locked", `--filter-platform=${target}`], { cwd: repository, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"] }));
  const byId = new Map(packages.map((one) => [one.id, one])), uses = new Map(nodes.map((node) => [node.id, node.deps]));
  const found = new Set([packages.find(({ name }) => name === "sampan-desktop").id]);
  // A set also visits what is added on the way.
  for (const id of found) for (const { pkg, dep_kinds: kinds } of uses.get(id)) if (kinds.some(({ kind }) => kind !== "dev")) found.add(pkg);
  const crates = [...found].map((id) => byId.get(id)).filter(({ source }) => source).map((one) => ({
    name: one.name, version: one.version, license: one.license ?? "see the text", repository: one.repository?.replace(/(\.git)?\/?$|\/tree\/.*/, ""),
    page: `https://crates.io/crates/${one.name}/${one.version}`, texts: textsIn(dirname(one.manifest_path)),
  }));
  for (const one of crates) {
    if (one.texts.length) continue;
    const sibling = crates.find((other) => other.texts.length && other.license === one.license && other.repository === one.repository)
      // There are no names in this licence, so it reads the same everywhere.
      ?? (one.license === "MPL-2.0" && crates.find((other) => other.texts.length && other.license === "MPL-2.0"));
    if (kept[one.repository]) one.texts = [read(join(import.meta.dirname, "licenses", kept[one.repository]))];
    else if (sibling) one.texts = sibling.texts;
  }
  return crates;
}

const texts = [];
/** Many packages share a text. It is only printed once. */
function numberOf(text) {
  if (!texts.includes(text)) texts.push(text);
  return `[${texts.indexOf(text) + 1}]`;
}

function section(title, packages) {
  const unclear = packages.filter((one) => !one.license || !one.texts.length);
  if (unclear.length) throw new Error(`No licence found for ${unclear.map(({ name, version, page }) => `${name} ${version} (${page})`).join(", ")}. Put its text into scripts/licenses.`);
  const order = (one) => `${one.name} ${one.version}`;
  packages.sort((a, b) => (order(a) < order(b) ? -1 : 1));
  return `${title}\n${"=".repeat(title.length)}\n\n${packages.map((one) => `${one.name} ${one.version}    ${one.license}    ${one.texts.map(numberOf).join(", ")}\n${one.page}`).join("\n")}\n`;
}

const version = /^version = "(.+)"$/m.exec(readFileSync(join(repository, "Cargo.toml"), "utf8"))[1];
const inventory = [section("Frontend and editor", fromNpm()), section("Rust dependencies", fromCargo())].join("\n");
const line = "-".repeat(70);
mkdirSync(dirname(resolve(file)), { recursive: true });
writeFileSync(file, `Sampan ${version}
Third-party software notices

This distribution includes open source software. The following inventory covers the dependency tree for ${target}. Some dependencies are only used when building the application. The numbers refer to the texts collected below.


${inventory}
License and notice texts
========================
${texts.map((text, i) => `\n\n${line}\n[${i + 1}]\n\n${text}\n`).join("")}`);
console.log(`${file}: ${texts.length} texts`);
