import assert from "node:assert/strict";
import { cpSync } from "node:fs";
import { join } from "node:path";

// The HTTP client deliberately stays single-page. Exercise the shared project
// menu and workspace restoration without pretending a popup is a native window.
export default async function projectMenu({ app, page, check, openFile, tab }) {
  const copy = join(app.tmp, "另一个项目 B", "shop");
  cpSync(app.folder, copy, { recursive: true, filter: (path) => !/[\\/](target|node_modules|\.git)$/.test(path) });
  const button = page.locator(".chooser.project");
  const waitForProject = async (path) => {
    await page.waitForFunction((root) => document.querySelector(".chooser.project")?.title === root, path);
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
  };
  await check("opens another folder from the project menu in the single-page client", async () => {
    await app.open();
    await waitForProject(app.folder);
    await openFile("Order.java");
    await button.click();
    assert.equal(await page.locator(".menu button", { hasText: "新建窗口" }).count(), 0);
    await page.locator(".menu button", { hasText: "打开项目" }).click();
    const input = page.locator(".folder-path input");
    await page.waitForFunction(() => !!document.querySelector(".folder-path input")?.value);
    await input.fill(copy);
    await page.locator(".modal footer .primary").click();
    await waitForProject(copy);
    assert.equal(await page.locator(".tab-title").count(), 0);
    await openFile("ShopApplication.java");
  });
  await check("identifies projects by directory, not just by the identical folder name", async () => {
    await button.click();
    const item = page.locator(".menu .menu-detail");
    await item.waitFor();
    assert.ok((await item.textContent()).endsWith("shop"));
    assert.ok(!(await item.textContent()).includes("另一个项目 B"));
  });
  await check("returning to the first project restores only its own editors", async () => {
    await page.locator(".menu .menu-detail").click();
    await waitForProject(app.folder);
    assert.equal(await tab(), "Order.java");
    assert.equal(await page.locator(".tab-title").count(), 1);
    await button.click();
    await page.locator(".menu .menu-detail", { hasText: "另一个项目 B" }).waitFor();
    await page.locator(".menu").evaluate((menu) => Promise.all(menu.getAnimations().map((a) => a.finished)));
  });
}
