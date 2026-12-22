import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync, renameSync } from "node:fs";
export default async function companion({ app, page, file, check }) {
  const path = file("core/src/main/java/shop/core/Delivery.java");
  const second = file("app/src/main/java/shop/app/Delivery.java");
  const temp = file("edit.part");
  const code = (n) => "package shop.core;\nclass Delivery {\n    int eta() { return " + n + "; }\n}\n";
  writeFileSync(path, code(15));
  writeFileSync(second, code(8).replace("shop.core", "shop.app"));
  const panel = page.locator(".panel.activity");
  const side = page.locator(".companion");
  const row = side.locator(".sc-file", { hasText: "core/src/" });
  const fits = async () => {
    await side.waitFor();
    await page.evaluate(() => document.fonts.ready);
    const overflow = await page.locator(".companion, .sc-panel, .sc-project, .sc-file, .sc-summary, .companion nav, .companion footer, .sc-browse, .sc-path").evaluateAll(rows =>
      rows.filter(row => row.scrollWidth > row.clientWidth + 1).map(row => [row.className,row.scrollWidth,row.clientWidth]));
    assert.deepEqual(overflow, []);
    assert.equal(await page.locator(".main").isVisible(), false);
  };
  const dock = async () => {
    await page.locator(".sc-redock").click();
    await page.setViewportSize({ width: 320, height: 760 });
    await fits();
  };
  await check("offers a desktop review alongside the four launch options", async () => {
    await app.open();
    await page.locator(".status-bar .counts",{hasText:"个类"}).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await panel.locator(".sc-launch").waitFor();
    assert.equal(await panel.locator("[data-launch]").count(), 4);
  });
  await check("keeps the same folder and starts a watch without a terminal", async () => {
    await panel.locator(".sc-launch").click();
    await side.locator(".sc-empty").waitFor();
    await page.setViewportSize({ width: 320, height: 760 });
    await fits();
    assert.equal(await page.locator(".console").count(), 0);
    assert.equal(await side.locator(".sc-root").innerText(), app.folder);
    await page.keyboard.press("Shift");
    await page.keyboard.press("Shift");
    await page.keyboard.press("Control");
    await page.keyboard.press("Control");
    assert.equal(await page.locator(".picker-input").count(), 0);
    await side.getByRole("button",{name:"取消窗口置顶"}).click();
    await side.getByRole("button",{name:"置顶伴随窗口"}).click();
  });
  await check("tracks replacement and same-named files without stealing the editor", async () => {
    writeFileSync(temp,code(20));
    renameSync(temp,path);
    await row.waitFor();
    writeFileSync(second,code(11).replace("shop.core","shop.app"));
    await side.locator(".sc-file").nth(1).waitFor();
    assert.equal(await side.locator(".sc-summary .sc-count").textContent(), "+2−2");
    assert.equal(await row.locator(".sc-count").textContent(), "+1−1");
    assert.equal(await page.locator(".diff.snapshot").count(), 0);
    await fits();
  });
  await check("remembers a review only for the inspected revision", async () => {
    await row.locator("button.icon-button").click();
    await side.locator(".sc-summary", {hasText:"1 个待审阅"}).waitFor();
    await side.locator(".sc-summary button").click();
    await row.waitFor({ state:"hidden" });
    writeFileSync(path,code(25));
    await row.waitFor();
    await side.locator(".sc-summary", {hasText:"2 个待审阅"}).waitFor();
    await fits();
  });
  await check("expands to the right change from the original baseline", async () => {
    await row.locator(".sc-diff").click();
    await page.setViewportSize({ width: 1360, height: 860 });
    await page.locator(".diff.snapshot .cm-changedLine", { hasText:"return 25;" }).first().waitFor();
    await page.locator(".diff.snapshot .cm-deletedChunk", { hasText:"return 15;" }).first().waitFor();
    assert.equal(await side.count(), 0);
    assert.equal(await panel.locator(".activity-file").count(),2);
  });
  await check("brings back both double-tap commands when expanded without losing the review", async () => {
    const picker = page.locator(".picker");
    await page.keyboard.press("Shift");
    await page.keyboard.press("Shift");
    await page.locator(".picker-input input:focus").waitFor();
    await page.keyboard.press("Control");
    await page.keyboard.press("Control");
    await picker.getByText("运行任意内容", { exact: true }).waitFor();
    await page.keyboard.press("Escape");
    await picker.waitFor({ state: "detached" });
    await page.locator(".sc-redock").waitFor();
    assert.equal(await panel.locator(".activity-file").count(), 2);
    assert.equal(await page.locator(".console").count(), 0);
  });
  await check("navigates compressed Java folders at 300 points and opens a source file", async () => {
    await dock();
    await page.setViewportSize({ width: 300, height: 520 });
    await side.locator("nav button").last().click();
    await side.locator(".sc-browse .name",{hasText:"pom.xml"}).first().waitFor();
    await fits();
    await side.locator(".sc-browse .name", {hasText:/^core(\/|$)/}).first().click();
    await side.locator(".sc-path button").first().click();
    await side.locator(".sc-browse .name",{hasText:/^pom\.xml$/}).first().click();
    await page.setViewportSize({ width: 1360, height: 860 });
    await page.locator(".tab.active .tab-title",{hasText:"pom.xml"}).waitFor();
  });
  await check("keeps the folder and filter across multiple layout switches", async () => {
    await dock();
    await side.locator(".sc-browse .name",{hasText:/^core(\/|$)/}).first().click();
    await side.locator(".sc-path span", { hasText:/core/ }).waitFor();
    await side.locator(".sc-browse .name").first().waitFor();
    await side.locator("nav button").first().click();
    assert.ok(await side.locator(".sc-summary .icon-button.active").count());
    await side.locator("nav button").last().click();
    await side.locator(".sc-expand").click();
    await page.setViewportSize({ width: 980, height: 680 });
    await page.locator(".sc-redock").waitFor();
    await dock();
    await side.locator(".sc-path span",{hasText:/core/}).waitFor();
    await side.locator(".sc-browse .name").first().waitFor();
    await fits();
  });
  await check("restores the normal window without stopping the watch", async () => {
    await side.getByRole("button",{name:"恢复原窗口"}).click();
    await page.setViewportSize({ width: 1360, height: 860 });
    await panel.locator(".sc-dock").waitFor();
    assert.equal(await panel.locator(".activity-file").count(),2);
    assert.equal(await page.locator(".sc-wide").count(),0);
  });
  await check("returns to the same watch after Escape and stops with the results intact", async () => {
    await panel.locator(".sc-dock").click();
    await fits();
    await page.keyboard.press("Escape");
    await page.locator(".sc-wide").waitFor();
    await dock();
    await side.locator(".sc-stop").click();
    await page.setViewportSize({ width: 1360, height: 860 });
    await panel.getByText("跟踪已结束").waitFor();
    assert.equal(await panel.locator(".activity-file").count(),2);
    assert.equal(readFileSync(path,"utf8"),code(25));
    assert.ok(!existsSync(file("target")));
  });
}
