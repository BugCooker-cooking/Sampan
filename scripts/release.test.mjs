import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { test } from "node:test";
import { changesOf, isSigned, languagesOf, manifestOf, pageOf } from "./release.mjs";

const changelog = `# 更新记录

开头的说明。

## 未发布

## 0.0.10

- 第十版

## 0.0.1

- 第一版
- 支持 Windows

### English

- The first version
`;

test("finds what is new in one version", () => {
  assert.equal(changesOf(changelog, "0.0.10"), "- 第十版");
  assert.deepEqual(languagesOf(changesOf(changelog, "0.0.1")), ["- 第一版\n- 支持 Windows", "- The first version"]);
  assert.equal(changesOf(changelog.replaceAll("\n", "\r\n"), "0.0.1"), changesOf(changelog, "0.0.1"));
  for (const version of ["未发布", "0.0.2", "0.0"]) assert.equal(changesOf(changelog, version), "");
});

/** Keys and signatures as `tauri signer` writes them. */
function signer(number = "12345678") {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const text = (...lines) => Buffer.from(`${lines.join("\n")}\n`).toString("base64");
  const half = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  return {
    key: text("untrusted comment: minisign public key", Buffer.concat([Buffer.from(`Ed${number}`), half]).toString("base64")),
    sign(file, comment = "timestamp:1\tfile:Sampan.app.tar.gz") {
      const mark = sign(null, createHash("blake2b512").update(file).digest(), privateKey);
      const whole = sign(null, Buffer.concat([mark, Buffer.from(comment)]), privateKey);
      return text("untrusted comment: signature", Buffer.concat([Buffer.from(`ED${number}`), mark]).toString("base64"), `trusted comment: ${comment}`, whole.toString("base64"));
    },
  };
}

test("only accepts what was signed with the right key", () => {
  const own = signer(), other = signer(), file = Buffer.from("the app");
  assert.equal(isSigned(file, own.sign(file), own.key), true);
  assert.equal(isSigned(Buffer.from("another app"), own.sign(file), own.key), false);
  assert.equal(isSigned(file, other.sign(file), own.key), false);
  assert.equal(isSigned(file, signer("87654321").sign(file), own.key), false);
});

test("tells installed copies where the files of this version are", () => {
  const address = "https://example.org/releases/download/v0.0.1";
  const manifest = manifestOf({ version: "0.0.1", changes: changesOf(changelog, "0.0.1"), date: "2026-12-25T00:00:00.000Z", address, archives: { "darwin-aarch64": { name: "Sampan.app.tar.gz", signature: "abc" } } });
  assert.deepEqual(manifest.platforms, { "darwin-aarch64": { signature: "abc", url: `${address}/Sampan.app.tar.gz` } });
  assert.match(manifest.notes, /### English/);

  const page = pageOf({ changes: manifest.notes, address, files: { dmg: "a.dmg", exe: "a.exe" }, isNotarized: false });
  assert.ok(page.startsWith("- 第一版"));
  assert.ok(page.includes(`(${address}/a.dmg)`) && page.includes(`(${address}/a.exe)`) && page.includes("- The first version"));
  assert.ok(!page.includes("### English") && !page.includes("undefined"));
});
