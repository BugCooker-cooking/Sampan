import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export default async function worktreeEdits({ app, page, check }) {
  const git = (...args) => execFileSync("git", args, { cwd: app.folder, env: app.env, encoding: "utf8" });
  const relative = "core/src/main/java/shop/core/Delivery.java";
  const checkout = join(app.tmp, "伴随 workspace");
  const here = join(checkout, relative);
  const outside = join(app.folder, relative);
  const code = (minutes) => `package shop.core;\r\nclass Delivery {\r\n    int eta() { return ${minutes}; }\r\n}\r\n`;
  const panel = page.locator(".panel.activity");
  const changed = panel.locator(".activity-file");
  const diff = page.locator(".diff.snapshot");
  const start = () => page.waitForResponse((r) => r.url().endsWith("/api/call") &&
    r.request().method() === "POST" && r.request().postDataJSON().method === "activity.start");

  await check("tracks the linked worktree without opening a shell or connecting an agent", async () => {
    writeFileSync(outside, code(10));
    git("init", "--quiet", "--initial-branch=main");
    git("-c", "core.autocrlf=false", "add", "--all");
    git("-c", "user.name=Sampan", "-c", "user.email=dev@example.com", "commit", "--quiet", "-m", "Delivery");
    git("worktree", "add", "--quiet", "--detach", checkout);
    writeFileSync(here, code(15)); // An uncommitted change predating this session.
    await page.goto(`${app.address}&open=${encodeURIComponent(checkout)}`);
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    const [response] = await Promise.all([start(), panel.locator("[data-launch=watch]").click()]);
    const state = await response.json();
    assert.equal(state.terminal, null);
    assert.equal(state.connected, false);
    assert.deepEqual(state.files, []);
    await panel.getByText("跟踪中", { exact: true }).waitFor();
    assert.equal(await page.locator(".terminal-panel").count(), 0);
  });

  await check("follows an atomic file replacement without mixing the parent checkout into the diff", async () => {
    writeFileSync(outside, code(99));
    writeFileSync(join(checkout, "notes.md"), "worktree only\n");
    await changed.filter({ hasText: "notes.md" }).waitFor();
    assert.equal(await changed.count(), 1);
    const temp = join(app.tmp, "delivery.tmp");
    writeFileSync(temp, code(20));
    renameSync(temp, here);
    const row = changed.filter({ hasText: "Delivery.java" });
    await row.locator(".activity-review").click();
    await diff.locator(".cm-deletedChunk", { hasText: "return 15;" }).waitFor();
    await diff.locator(".cm-changedLine", { hasText: "return 20;" }).waitFor();
    assert.equal(await diff.filter({ hasText: "return 99;" }).count(), 0);
    assert.equal(await changed.count(), 2);
    assert.equal(readFileSync(outside, "utf8"), code(99));
    assert.equal(readFileSync(here, "utf8"), code(20));
  });

  await check("allows later external edits after tracking stops and preserves the review snapshot", async () => {
    await panel.locator("button[aria-label^=结束跟踪]").click();
    await panel.locator(".activity-restart").waitFor();
    writeFileSync(here, code(30));
    assert.equal(readFileSync(here, "utf8"), code(30));
    await diff.locator(".cm-changedLine", { hasText: "return 20;" }).waitFor();
    assert.equal(readFileSync(outside, "utf8"), code(99));
  });
}
