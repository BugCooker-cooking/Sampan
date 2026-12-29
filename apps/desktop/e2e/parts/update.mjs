import assert from "node:assert/strict";
import { pretendDesktop } from "../shell.mjs";

const notes = `- 状态栏里能看到 Agent 做了多久
- 首页写一句话就能开工

### English

- The status bar shows how long an agent has been at work
- Start an agent with one line`;

export default async function update({ app, page, check }) {
  const pill = page.locator(".title-bar .update-pill");
  const dialog = page.getByRole("dialog", { name: "Sampan 0.0.2" });

  await check("says when there is no newer version, and when GitHub cannot be reached", async () => {
    await pretendDesktop(page);
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    assert.equal(await pill.count(), 0);
    await page.getByRole("button", { name: /^设置/ }).click();
    await page.locator(".settings nav button", { hasText: "更新" }).click();
    const box = page.locator(".update-check");
    await box.getByRole("button", { name: "检查更新" }).click();
    await box.getByText("已经是最新版本").waitFor();
    await page.evaluate(() => { window.shell.isOnline = false; });
    await box.getByRole("button", { name: "检查更新" }).click();
    await box.getByText("没能查到最新版本：连不上 GitHub").waitFor();
  });

  await check("shows what is new, without downloading anything yet", async () => {
    await page.evaluate((body) => { window.shell.isOnline = true; window.shell.release = { version: "0.0.2", body, date: "2026-12-28T02:00:00Z" }; }, notes);
    await page.locator(".update-check").getByRole("button", { name: "检查更新" }).click();
    await page.getByRole("button", { name: "看看有什么" }).click();
    await dialog.waitFor();
    assert.deepEqual(await dialog.locator(".update-notes li").allInnerTexts(), ["状态栏里能看到 Agent 做了多久", "首页写一句话就能开工"]);
    await dialog.getByText("你现在用的是 0.0.1").waitFor();
    assert.ok(!(await page.evaluate(() => window.shell.asked)).includes("plugin:updater|download"));
  });

  await check("goes on in the background, and the title bar shows how far it is", async () => {
    await dialog.getByRole("button", { name: "下载更新" }).click();
    await page.waitForFunction(() => window.shell.download);
    await page.evaluate(() => window.shell.download.arrive(0.4));
    await dialog.getByText("4.4 MB / 11.0 MB").waitFor();
    await page.waitForTimeout(500);
  });

  await check("offers the way by hand if the download is not what it should be", async () => {
    await page.evaluate(() => window.shell.download.fail("The signature verification failed"));
    await dialog.getByText("不是 Sampan 签名的").waitFor();
    await dialog.getByText("https://github.com/BugCooker-cooking/Sampan/releases").waitFor();
    await dialog.getByRole("button", { name: "下载更新" }).click();
    await dialog.getByRole("button", { name: "在后台下载" }).click();
    await page.evaluate(() => window.shell.download.arrive(0.63));
    await pill.getByText("63%").waitFor();
  });

  await check("restarts when asked to, and opens the project again", async () => {
    await page.evaluate(() => window.shell.download.finish());
    await pill.getByText("重启更新").click();
    await dialog.getByText("下载好了").waitFor();
    await Promise.all([page.waitForNavigation(), dialog.getByRole("button", { name: "重启并更新" }).click()]);
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    assert.equal(await page.locator(".title-bar .chooser.project strong").innerText(), "shop");
    assert.equal(await page.evaluate(() => window.shell.installed), "0.0.2");
    assert.equal(await pill.count(), 0);
  });
}
