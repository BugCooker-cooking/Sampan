// Editing a file while a second program rewrites, then removes it.
import assert from "node:assert/strict";
import { existsSync, readFileSync, realpathSync, unlinkSync, writeFileSync } from "node:fs";

export default async function conflict({ app, page, check, file, openFile, placeAfter }) {
  const path = realpathSync.native(file("core/src/main/java/shop/core/Order.java"));
  app.expectRefusal("fs.read", path, "notFound");
  app.expectRefusal("fs.write", path, "notFound");
  app.expectRefusal("fs.write", path, "conflict");
  const read = () => readFileSync(path, "utf8");
  const banner = page.locator(".editor .banner");
  const original = read();
  const external = original.replace("An order with its items.", "External version.");
  await check("warns about competing edits and blocks silent tab closure", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Order.java");
    await placeAfter("An order with its items.");
    await page.keyboard.insertText(" Unsaved text.");
    writeFileSync(path, external);
    await banner.getByText("显示差异").waitFor();
    await page.locator(".tab.active button.dirty").click();
    await page.locator(".tab.active.conflict").waitFor();
    assert.equal(read(), external);
  });
  await check("keeps a run and an agent from starting against unresolved files", async () => {
    const starts = [];
    const capture = (r) => {
      if (r.method() !== "POST" || !r.url().endsWith("/api/call")) return;
      const { method } = r.postDataJSON();
      if (["run.select", "run.start", "activity.start"].includes(method)) starts.push(method);
    };
    page.on("request", capture);
    const warning = page.locator(".toast-text", { hasText: "Order.java”尚未保存" });
    await openFile("ShopApplication.java");
    await page.locator(".run-box .run-button").first().click();
    await warning.click();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await page.locator("[data-launch=shell]").click();
    await warning.waitFor();
    await page.locator(".toast.bad").getByRole("button", { name: "打开文件" }).click();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await page.locator(".tab.active.conflict .tab-title", { hasText: "Order.java" }).waitFor();
    page.off("request", capture);
    assert.deepEqual(starts, []);
    assert.equal(read(), external);
  });
  await check("compares disk with the unsaved buffer without modifying either side", async () => {
    await banner.getByText("显示差异").click();
    await page.locator(".diff.snapshot .cm-deletedChunk", { hasText: "External version" }).waitFor();
    await page.locator(".diff.snapshot .cm-changedLine", { hasText: "Unsaved text" }).waitFor();
    assert.equal(await page.locator(".diff [contenteditable=true]").count(), 0);
    assert.equal(await page.getByText("预览合并").count(), 0);
    assert.equal(read(), external);
  });
  await check("returns to the original buffer and accepts the disk version", async () => {
    await page.getByRole("button", { name: "返回我的编辑" }).click();
    await page.locator(".editor .cm-content:visible", { hasText: "Unsaved text" }).waitFor();
    await banner.getByText("用磁盘上的版本").click();
    await banner.waitFor({ state: "detached" });
    await page.locator(".editor .cm-content:visible", { hasText: "External version" }).waitFor();
    assert.equal(read(), external);
  });
  await check("keeps unsaved text after a deletion until the user chooses to restore it", async () => {
    await placeAfter("External version.");
    await page.keyboard.insertText(" Restore me.");
    unlinkSync(path);
    await banner.getByText("重新保存").waitFor();
    await page.locator(".tab.active button.dirty").click();
    await page.locator(".tab.active.deleted").waitFor();
    assert.equal(existsSync(path), false);
    await banner.getByText("重新保存").click();
    await banner.waitFor({ state: "detached" });
    assert.equal(read(), external.replace("External version.", "External version. Restore me."));
  });
  await check("offers a preview for disjoint edits and leaves the disk untouched", async () => {
    await placeAfter("Restore me.");
    await page.keyboard.insertText(" My changes.");
    writeFileSync(path, read().replace("The sum of all items.", "Total including discounts."));
    await banner.getByText("显示差异").click();
    await page.getByRole("button", { name: "预览合并" }).click();
    await page.getByRole("button", { name: "应用合并并保存" }).waitFor();
    await page.locator(".diff .cm-changedLine", { hasText: "My changes." }).waitFor();
    assert.ok(!read().includes("My changes."));
  });
  await check("refuses a stale merge, then combines both edits against the new disk version", async () => {
    const newer = read().replace("Total including discounts.", "Latest total.");
    writeFileSync(path, newer);
    await page.getByRole("button", { name: "应用合并并保存" }).click();
    await page.getByText("文件又有了改动，请重新比较后再保存。").waitFor();
    assert.equal(read(), newer);
    await page.getByRole("button", { name: "返回我的编辑" }).click();
    await banner.getByText("显示差异").click();
    await page.getByRole("button", { name: "预览合并" }).click();
    await page.getByRole("button", { name: "应用合并并保存" }).click();
    await page.locator(".tab.active:not(.preview) button:not(.dirty)").waitFor();
    assert.equal(read(), newer.replace("Restore me.", "Restore me. My changes."));
  });
  await check("writes only the user's text when Keep Mine is chosen explicitly", async () => {
    const latest = read();
    await placeAfter("My changes.");
    await page.keyboard.insertText(" Keep this.");
    writeFileSync(path, latest.replace("My changes.", "Other change."));
    await banner.getByText("保留我的版本").click();
    await banner.waitFor({ state: "detached" });
    await page.locator(".tab.active:not(.preview) button:not(.dirty)").waitFor();
    assert.equal(read(), latest.replace("My changes.", "My changes. Keep this."));
  });
  await check("does not overwrite a newer disk revision after reviewing a conflict", async () => {
    const latest = read();
    await placeAfter("Keep this.");
    await page.keyboard.insertText(" Last draft.");
    writeFileSync(path, latest.replace("Keep this.", "First competing edit."));
    await banner.getByText("显示差异").click();
    await page.locator(".cm-deletedChunk", { hasText: "First competing edit." }).waitFor();
    const newer = latest.replace("Keep this.", "Second competing edit.");
    const noticed = page.waitForResponse((r) => r.url().endsWith("/api/call") && r.request().postDataJSON().method === "fs.read"
      && r.request().postDataJSON().params.path === path);
    writeFileSync(path, newer);
    await noticed;
    await page.getByRole("button", { name: "返回我的编辑" }).click();
    const refused = page.waitForResponse((r) => r.status() === 422 && r.request().postDataJSON().method === "fs.write");
    await banner.getByText("保留我的版本").click();
    await refused;
    assert.equal(read(), newer);
    await banner.getByText("显示差异").click();
    await page.locator(".cm-deletedChunk", { hasText: "Second competing edit." }).waitFor();
    await page.getByRole("button", { name: "返回我的编辑" }).click();
    await banner.getByText("保留我的版本").click();
    await banner.waitFor({ state: "detached" });
    assert.equal(read(), latest.replace("Keep this.", "Keep this. Last draft."));
  });
}
