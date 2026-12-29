#!/usr/bin/env node
// What a release needs besides its two builds. docs/releasing.md has the whole way.
//   node scripts/release.mjs key                          once: the key that signs updates
//   node scripts/release.mjs version <number>             gives the next version its number
//   node scripts/release.mjs check [tag]                  is it ready to be built?
//   node scripts/release.mjs collect <builds> <folder>    the files and the text of the release
import { spawnSync } from "node:child_process";
import { createHash, createPublicKey, verify } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join, resolve } from "node:path";

const repository = resolve(import.meta.dirname, "..");
const paths = {
  cargo: join(repository, "Cargo.toml"),
  changes: join(repository, "CHANGELOG.md"),
  shell: join(repository, "apps/desktop/src-tauri/tauri.conf.json"),
  release: join(repository, "apps/desktop/src-tauri/tauri.release.conf.json"),
};
const read = (path) => readFileSync(path, "utf8");
const publicKey = () => JSON.parse(read(paths.release)).plugins.updater.pubkey;
const versionIn = (cargo) => /^version = "(.+)"$/m.exec(cargo)[1];
const NEXT = "未发布";

/** What CHANGELOG.md says about a version, without the heading. Empty if there is nothing. */
export function changesOf(changelog, version) {
  const [, ...sections] = changelog.replace(/\r\n/g, "\n").split(/^## +/m);
  const section = sections.find((one) => one.split("\n", 1)[0].trim() === version);
  return section?.slice(section.indexOf("\n")).trim() ?? "";
}

export const languagesOf = (changes) => changes.split(/^### +English *$/m).map((part) => part.trim());

/**
 * Whether the file was signed with the other half of the key that Sampan carries.
 * Installed copies refuse everything else, and there would be no way to reach them again.
 */
export function isSigned(file, signature, key) {
  const lines = (text) => Buffer.from(text, "base64").toString().split("\n");
  const [, half] = lines(key), [, mark, comment, whole] = lines(signature);
  const pub = Buffer.from(half, "base64"), sig = Buffer.from(mark, "base64");
  // The format of minisign: two letters, the number of the key, and then the key or the signature.
  if (!pub.subarray(2, 10).equals(sig.subarray(2, 10)) || sig.toString("latin1", 0, 2) !== "ED") return false;
  const ed25519 = createPublicKey({ format: "der", type: "spki", key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), pub.subarray(10)]) });
  return verify(null, createHash("blake2b512").update(file).digest(), ed25519, sig.subarray(10))
    && verify(null, Buffer.concat([sig.subarray(10), Buffer.from(comment.replace("trusted comment: ", ""))]), ed25519, Buffer.from(whole, "base64"));
}

/** What installed copies read to find out that there is something new. */
export function manifestOf({ version, changes, date, address, archives }) {
  const platforms = Object.fromEntries(Object.entries(archives).map(([platform, { name, signature }]) => [platform, { signature, url: `${address}/${name}` }]));
  return { version, notes: changes, pub_date: date, platforms };
}

/** The text on the releases page. It can still be changed there, before the release is published. */
export function pageOf({ changes, address, files: { dmg, exe }, isNotarized }) {
  const [chinese, english] = languagesOf(changes);
  const sums = `${address}/SHA256SUMS.txt`;
  return `${chinese}

## 下载

| 平台 | 安装包 |
| --- | --- |
| macOS · Apple 芯片 | [${dmg}](${address}/${dmg}) |
| Windows · x64 | [${exe}](${address}/${exe}) |

从 0.0.1 升级要手动安装一次，之后的新版本会在应用里提示。编译、运行和调试 Java 程序需要本机 JDK。

${isNotarized ? "macOS 版经过 Apple 公证。Windows 安装包没有签名" : "macOS 版没有经过 Apple 公证，Windows 安装包没有签名"}，系统可能提示无法验证开发者，请核对来源和[校验值](${sums})。安装包内附开源许可证和第三方声明。

---

${english}

Download the [Apple silicon DMG](${address}/${dmg}) or the [Windows x64 installer](${address}/${exe}). Coming from 0.0.1, install it by hand once. Sampan tells you about later versions itself. ${isNotarized ? "The macOS app is notarized by Apple. The Windows installer is unsigned" : "The macOS app is not notarized, and the Windows installer is unsigned"}, so check the download against [SHA256SUMS.txt](${sums}).
`;
}

function run(program, args, options = {}) {
  const { status, error } = spawnSync(program, args, { cwd: repository, stdio: "inherit", shell: process.platform === "win32", ...options });
  if (error || status) throw new Error(`${program} ${args.slice(0, 3).join(" ")} did not work${error ? `: ${error.message}` : ""}`);
}

function makeKey() {
  if (publicKey()) throw new Error("Sampan has a key already. Installed copies only take updates that were signed with it.");
  const file = join(homedir(), ".tauri", "sampan.key");
  if (!existsSync(file)) run("npx", ["--yes", "pnpm@11.9.0", "tauri", "signer", "generate", "-w", file]);
  const settings = JSON.parse(read(paths.release));
  settings.plugins.updater.pubkey = read(`${file}.pub`).trim();
  writeFileSync(paths.release, `${JSON.stringify(settings, null, 2)}\n`);
  console.log("\nGitHub signs the updates, so it needs the key and its password.");
  run("gh", ["secret", "set", "TAURI_SIGNING_PRIVATE_KEY"], { input: read(file), stdio: ["pipe", "inherit", "inherit"] });
  run("gh", ["secret", "set", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"]);
  console.log(`\nKeep ${file} and the password somewhere safe. Without them, nobody who has Sampan can get another update.\nThe public half is in tauri.release.conf.json. Commit that file.`);
}

function setVersion(version) {
  if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) throw new Error("A version has three numbers, such as 0.1.0.");
  const cargo = read(paths.cargo), changelog = read(paths.changes);
  if (!changesOf(changelog, NEXT)) throw new Error(`CHANGELOG.md has nothing below “${NEXT}” yet.`);
  const [now, next] = [versionIn(cargo), version].map((one) => one.split(".").map(Number));
  const step = next.findIndex((part, i) => part !== now[i]);
  if (step < 0 || next[step] < now[step]) throw new Error(`${version} does not come after ${now.join(".")}. Sampan only updates to a higher version.`);
  writeFileSync(paths.cargo, cargo.replace(/^version = ".+"$/m, `version = "${version}"`));
  writeFileSync(paths.changes, changelog.replace(new RegExp(`^## +${NEXT} *$`, "m"), `## ${version}`));
  run("cargo", ["update", "--workspace", "--offline", "--quiet"]);
  console.log(`This is ${version} now. Look at the changes, commit them, and push the tag v${version}.`);
}

function check(tag) {
  const version = versionIn(read(paths.cargo)), changes = changesOf(read(paths.changes), version);
  const problems = [
    tag && tag !== `v${version}` && `The tag is ${tag}, but Cargo.toml says ${version}.`,
    !changes ? `CHANGELOG.md has nothing about ${version}.` : !languagesOf(changes)[1] && `CHANGELOG.md has no “### English” part for ${version}.`,
    !publicKey() && "There is no key for updates yet. Run `node scripts/release.mjs key` once.",
    process.env.CI && !process.env.SIGNING_KEY && "The repository has no secret TAURI_SIGNING_PRIVATE_KEY.",
  ].filter(Boolean);
  if (problems.length) throw new Error(problems.join("\n"));
  console.log(`${version} is ready to be built.`);
}

function collect(builds, folder) {
  const version = versionIn(read(paths.cargo)), changes = changesOf(read(paths.changes), version);
  const address = JSON.parse(read(paths.shell)).plugins.updater.endpoints[0].replace(/latest\/download\/.*/, `download/v${version}`);
  const built = readdirSync(builds, { recursive: true }).map((name) => join(builds, name));
  const assets = join(folder, "assets"), sums = [];
  mkdirSync(assets, { recursive: true });
  const take = (pattern, name) => {
    const [path, another] = built.filter((one) => pattern.test(basename(one)));
    if (!path || another) throw new Error(`There should be one file like ${name} in ${builds}, not ${another ? "several" : "none"}.`);
    copyFileSync(path, join(assets, name));
    const file = readFileSync(path);
    sums.push(`${createHash("sha256").update(file).digest("hex")}  ${name}`);
    return { name, path, file };
  };
  const signed = (one) => {
    const signature = read(`${one.path}.sig`).trim();
    if (!isSigned(one.file, signature, publicKey())) throw new Error(`${one.name} was not signed with the key in tauri.release.conf.json. Installed copies would refuse it.`);
    return { name: one.name, signature };
  };
  // The names of the installers carry the version that was really built.
  const number = version.replaceAll(".", "\\.");
  const dmg = take(new RegExp(`_${number}_aarch64\\.dmg$`), `Sampan_${version}_aarch64.dmg`);
  const exe = take(new RegExp(`_${number}_x64-setup\\.exe$`), `Sampan_${version}_x64-setup.exe`);
  const app = take(/\.app\.tar\.gz$/, `Sampan_${version}_aarch64.app.tar.gz`);
  const archives = { "darwin-aarch64": signed(app), "windows-x86_64": signed(exe) };
  writeFileSync(join(assets, "latest.json"), `${JSON.stringify(manifestOf({ version, changes, date: new Date().toISOString(), address, archives }), null, 2)}\n`);
  writeFileSync(join(assets, "SHA256SUMS.txt"), `${sums.join("\n")}\n`);
  writeFileSync(join(folder, "page.md"), pageOf({ changes, address, files: { dmg: dmg.name, exe: exe.name }, isNotarized: process.env.IS_NOTARIZED === "true" }));
  console.log(`Everything for ${version} is in ${folder}.`);
}

if (process.argv[1] === import.meta.filename) {
  const [command, ...rest] = process.argv.slice(2);
  try {
    const step = { key: makeKey, version: setVersion, check, collect }[command];
    if (!step) throw new Error("Usage: node scripts/release.mjs key | version <number> | check [tag] | collect <builds> <folder>");
    step(...rest);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
