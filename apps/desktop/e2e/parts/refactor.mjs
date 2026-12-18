// Changing code in many places at once.

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";

export default async function refactor({ app, page, check, file, mod, openFile, placeAfter, lines, tab }) {
  const source = (name) => file("core", "src", "main", "java", "shop", "core", name);
  const read = (name) => readFileSync(source(name), "utf8");
  const dialog = page.locator(".popover.rename");
  const name = dialog.locator("input.mono");
  const toast = (text) => page.locator(".toast", { hasText: text }).waitFor();
  const title = (text) => page.waitForFunction((text) => document.querySelector(".tab.active .tab-title")?.textContent === text, text);

  await check("shows what another name leads to", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("OrderServiceImpl.java");
    await placeAfter("orders.add(order);");
    await page.keyboard.type(" // sure");
    await placeAfter("Order order = new Ord");
    await page.keyboard.press("Shift+F6");
    await name.waitFor();
    assert.equal(await name.inputValue(), "Order");
    await name.fill("OrderService");
    await dialog.locator(".conflicts", { hasText: "已经有 shop.core.OrderService" }).waitFor();
    await name.fill("2x");
    await dialog.locator(".said.bad").waitFor();
    await name.fill("Purchase");
    await dialog.locator(".move", { hasText: "Purchase.java" }).waitFor();
    await dialog.locator(".extras label", { hasText: "同名的变量" }).click();
    await dialog.locator(".fold").click();
    await dialog.locator(".preview .row.file", { hasText: "ShopApplication.java" }).waitFor();
  });

  await check("renames a class with its file and its variables", async () => {
    await page.keyboard.press("Tab");
    await name.focus();
    await page.keyboard.press("Enter");
    await toast("Order 已改名为 Purchase");
    await dialog.waitFor({ state: "detached" });
    assert.ok(existsSync(source("Purchase.java")) && !existsSync(source("Order.java")));
    assert.match(read("OrderServiceImpl.java"), /Purchase purchase = new Purchase\(orders\.size\(\) \+ 1\);\n\s+orders\.add\(purchase\); \/\/ sure/);
    assert.match(await lines(), /filter\(purchase -> purchase\.getState\(\) == state\)/);
  });

  await check("takes it back as a whole with the undo key", async () => {
    await page.keyboard.press(`${mod}+z`);
    await toast("已全部恢复原样");
    assert.ok(existsSync(source("Order.java")) && !existsSync(source("Purchase.java")));
    assert.match(await lines(), /Order order = new Order\(orders\.size\(\) \+ 1\);[^]*orders\.add\(order\); \/\/ sure/);
    // What was typed before can still be undone too.
    await page.keyboard.press(`${mod}+z`);
    await page.waitForFunction(() => !document.querySelector(".cm-content").textContent.includes("// sure"));
  });

  await check("keeps an open file open when its name changes", async () => {
    await openFile("Order.java");
    await placeAfter("BigDecimal.ZERO");
    await page.keyboard.type("/*!*/");
    await placeAfter("public class Ord");
    await page.keyboard.press("Shift+F6");
    await name.fill("Purchase");
    await page.keyboard.press("Enter");
    await title("Purchase.java");
    await toast("Order 已改名为 Purchase");
    assert.match(await lines(), /public class Purchase \{/);
    assert.equal(await page.locator(".banner").count(), 0);
    // Typing goes on where it was, and its history is still there.
    await page.keyboard.press(`${mod}+z`);
    await title("Order.java");
    await page.waitForFunction(() => document.querySelector(".cm-content").textContent.includes("public class Order {"));
    await page.keyboard.press(`${mod}+z`);
    await page.waitForFunction(() => !document.querySelector(".cm-content").textContent.includes("/*!*/"));
  });

  await check("renames a field with its accessors", async () => {
    await openFile("Order.java");
    await placeAfter("private State st");
    await page.keyboard.press("Shift+F6");
    await dialog.locator(".extras", { hasText: "getter" }).waitFor();
    await name.fill("status");
    await page.keyboard.press("Enter");
    await toast("state 已改名为 status");
    assert.match(read("Order.java"), /public State getStatus\(\) \{\n\s+return status;/);
    assert.match(read("OrderServiceImpl.java"), /order\.getStatus\(\) == state/);
  });

  await check("says why something cannot be renamed", async () => {
    await placeAfter("private final BigDec");
    await page.keyboard.press("Shift+F6");
    await toast("java.math.BigDecimal 来自依赖库");
    assert.equal(await dialog.count(), 0);
  });

  await check("renames the class of a file in the project tree", async () => {
    await page.locator("button[aria-label=定位当前文件]").click();
    await page.locator(".tree .row", { hasText: "OrderService.java" }).click();
    await page.keyboard.press("Shift+F6");
    await name.waitFor();
    assert.equal(await name.inputValue(), "OrderService");
    await name.fill("Orders");
    await page.keyboard.press("Enter");
    await page.locator(".tree .row", { hasText: "Orders.java" }).waitFor();
    assert.match(read("OrderServiceImpl.java"), /implements Orders \{/);
    assert.equal(await tab(), "Order.java");
  });
}
