import assert from "node:assert/strict";
import { pretendDesktop } from "../shell.mjs";

// The page in a window that behaves like one on Windows, where a careless call ends "maximized".
export default async function companionWindow({ app, page, check }) {
  const companion = page.locator(".companion");
  const file = async () => {
    await companion.locator("nav button", { hasText: "文件" }).click();
    await companion.locator(".sc-browse .name", { hasText: /^pom\.xml$/ }).click();
    await companion.waitFor({ state: "detached" });
    await page.locator(".tab.active .tab-title", { hasText: "pom.xml" }).waitFor();
  };
  const desk = () => page.evaluate(() => structuredClone(window.shell.window));
  const changes = () => page.evaluate(() => window.shell.asked.splice(0).filter((command) => /set_(size|position|min_size|always)|maximize$/.test(command)));

  for (const maximized of [false, true]) {
    const what = maximized ? "a maximized window" : "the size of the window";
    await check(`keeps ${what} between the terminal companion and the editor`, async () => {
      if (!maximized) await pretendDesktop(page);
      await app.open();
      await page.locator(".status-bar", { hasText: "个类" }).waitFor();
      await page.evaluate((maximized) => { window.shell.window.maximized = maximized; }, maximized);
      const before = await desk();
      if (!await page.locator(".terminal-panel").count()) await page.locator('.strip [data-panel="terminal"]').click();
      const enlarge = page.locator(".terminal-panel").getByRole("button", { name: "终端伴随模式" });
      for (let i = 0; i < 2; i++) {
        await enlarge.click();
        await companion.waitFor();
        await file();
      }
      assert.deepEqual(await changes(), []);
      assert.deepEqual(await desk(), before);
    });

    await check(`returns to ${what} from the column at the right, and to the same column`, async () => {
      const before = await desk();
      if (!await page.locator(".sc-launch").count()) await page.locator('.tool-strip [aria-label="改动跟踪"]').click();
      await page.locator(".sc-launch").click();
      await companion.waitFor();
      assert.deepEqual(await desk(), { frame: { x: 1600, y: 40, width: 320, height: 1040 }, maximized: false, onTop: true });
      const own = { x: 1300, y: 200, width: 420, height: 700 };
      await page.evaluate((frame) => { Object.assign(window.shell.window.frame, frame); }, own);
      await file();
      assert.deepEqual(await desk(), before);
      await page.locator(".sc-redock", { hasText: "收至右侧" }).click();
      await companion.waitFor();
      assert.deepEqual(await desk(), { frame: own, maximized: false, onTop: true });
      await companion.getByRole("button", { name: "恢复原窗口" }).click();
      await companion.waitFor({ state: "detached" });
      assert.deepEqual(await desk(), before);
      // The next round starts from the launcher again.
      await page.locator('.activity [aria-label^="结束跟踪"]').click();
      await page.locator(".activity-restart button").click();
      await page.locator(".sc-launch").waitFor();
    });
  }
}
