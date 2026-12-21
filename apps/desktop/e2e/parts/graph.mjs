import assert from "node:assert/strict";

export default async function graph({ app, page, check, mod, search, tab }) {
  const tool = page.locator(".tool-strip [aria-label=类关系图]");
  const graph = page.locator(".graph-body");
  await check("opens a map of the Java types in this project", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await tool.click();
    await graph.locator(".class-node").first().waitFor();
    assert.equal(await graph.locator(".class-node").count(), 6);
    assert.ok(await graph.locator(".class-edge").count() > 0);
  });
  await check("navigates a filtered one-hop neighborhood", async () => {
    const input = page.locator(".graph-search input");
    await input.fill("OSI");
    await page.locator(".graph-hits button", { hasText: "OrderServiceImpl" }).click();
    await page.getByRole("radio", { name: "一层" }).click();
    await page.locator(".graph-legend button", { hasText: "实现" }).click();
    assert.equal(await graph.locator(".class-node").count(), 2);
    await graph.locator(".graph-summary", { hasText: "OrderServiceImpl" }).waitFor();
  });
  await check("jumps to the line where the interface is implemented", async () => {
    await graph.locator(".relation-sites button", { hasText: "L7" }).click();
    await page.locator(".tab.active", { hasText: "OrderServiceImpl.java" }).waitFor();
    await page.locator(".status-bar", { hasText: "7:" }).waitFor();
  });
  await check("finds a qualified member without library results", async () => {
    await search("OrderServiceImpl#findByState");
    await page.locator(".picker-libraries input").uncheck();
    await page.locator(".picker .row.selected", { hasText: "findByState" }).waitFor();
    await page.keyboard.press("Enter");
    assert.equal(await tab(), "OrderServiceImpl.java");
  });
  await check("jumps directly to a file, line and column", async () => {
    await search("Order.java:12:9");
    await page.locator(".picker .row.selected", { hasText: "Order.java" }).waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".status-bar", { hasText: "12:9" }).waitFor();
  });
  await check("restricts text matches by directory and file mask", async () => {
    await page.keyboard.press(mod + "+Shift+f");
    await page.locator(".find-header .wide input").fill("Order");
    await page.locator(".find-header [aria-label=项目内目录]").fill("core");
    await page.locator(".find-header [aria-label=文件掩码]").fill("*.java,!*Service*.java");
    await page.locator(".find-header .run-status", { hasText: "1 个文件" }).waitFor();
    assert.equal(await page.locator(".row.file .name").first().innerText(), "Order.java");
    await page.keyboard.press("Escape");
  });
  await check("disabling and enabling a plugin removes its tab and restores its entry", async () => {
    await page.locator(".tool-strip [aria-label=插件]").click();
    const toggle = page.locator(".settings-check", { hasText: "类关系图" }).locator("input");
    // The switch moves once the host has stored it.
    await toggle.click();
    await tool.waitFor({ state: "detached" });
    assert.equal(await page.locator(".tool-tab", { hasText: "类关系图" }).count(), 0);
    assert.equal(await toggle.isChecked(), false);
    await toggle.click();
    await tool.waitFor({ state: "attached" });
    await page.keyboard.press("Escape");
    await page.locator(".settings-check").first().waitFor({ state: "detached" });
  });
  await check("offers no tool that is only planned", async () => {
    await search("类关系图");
    await page.locator(".picker .row", { hasText: "类关系图" }).first().waitFor();
    await page.keyboard.press("Escape");
    await search("远端发布");
    await page.locator(".picker .empty", { hasText: "没有匹配的结果" }).waitFor();
    await page.keyboard.press("Escape");
  });
}
