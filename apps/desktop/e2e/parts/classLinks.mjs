import assert from "node:assert/strict";

export default async function classLinks({ app, page, openFile, check, mod }) {
  await check("indexes pasted Java source paths and nested binary names", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await page.keyboard.press(mod + "+" + (mod === "Meta" ? "o" : "n"));
    const field = page.locator(".picker-input input");
    await field.fill("shop\\core\\OrderService.java");
    await page.locator(".picker .row.selected .name", { hasText: /^OrderService$/ }).waitFor();
    await field.fill("import shop.core.Order;");
    await page.locator(".picker .row.selected .name", { hasText: /^Order$/ }).waitFor();
    await field.fill("shop.core.Order$State");
    await page.locator(".picker .row.selected .name", { hasText: /^State$/ }).waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".tab.active .tab-title", { hasText: "Order.java" }).waitFor();
  });
  await check("underlines with a stationary mouse and Ctrl-clicks the end of a class name", async () => {
    await openFile("ShopApplication.java");
    const code = page.locator(".editor .cm-content:focus");
    await code.waitFor();
    const point = await code.evaluate(node => {
      const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const part = walker.currentNode;
        if (!part.parentElement.closest(".cm-line")?.textContent.includes("import shop.core.OrderService;")) continue;
        const to = part.textContent.indexOf("OrderService") + "OrderService".length;
        if (to < "OrderService".length) continue;
        const range = document.createRange();
        range.setStart(part, to - 1);
        range.setEnd(part, to);
        const rect = range.getBoundingClientRect();
        return { x: rect.right - 1, y: rect.y + rect.height / 2 };
      }
    });
    assert.ok(point);
    await page.mouse.move(point.x, point.y);
    await page.keyboard.down(mod);
    try {
      await code.locator(".cm-link", { hasText: "OrderService" }).waitFor();
      await page.mouse.click(point.x, point.y);
    } finally { await page.keyboard.up(mod); }
    await page.locator(".tab.active .tab-title", { hasText: "OrderService.java" }).waitFor();
    await page.locator(".editor .cm-activeLine", { hasText: "interface OrderService" }).first().waitFor();
  });
}
