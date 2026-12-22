// What the editor knows of the code without being asked, and what it shows
// when it is: other uses, parameters, types, definitions and hierarchies.

import assert from "node:assert/strict";
import { realpathSync } from "node:fs";

export default async function insight({ app, page, check, isMac, mod, file, openFile, placeAfter, lines, tab }) {
  const marked = () => page.locator(".cm-occurrence").allInnerTexts();
  const marks = (count) => page.waitForFunction((count) => document.querySelectorAll(".cm-occurrence").length === count, count);
  const toast = (text) => page.locator(".toast", { hasText: text }).waitFor();
  const peek = page.locator(".popover.peek");
  const tree = page.locator(".hierarchy");
  const names = () => tree.locator(".rows").first().locator(".row .name").allInnerTexts();

  await check("marks the other uses of a name, and where it is written", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("OrderServiceImpl.java");
    await placeAfter("orders.add(ord");
    await marks(3);
    assert.deepEqual(await marked(), ["order", "order", "order"]);
    assert.equal(await page.locator(".cm-occurrence.cm-written").count(), 1);
    assert.equal(await page.locator(".cm-stripe .use, .cm-stripe .write").count(), 3);
  });

  await check("goes through them with the keys", async () => {
    const down = isMac ? "Control+Alt+ArrowDown" : "Control+Alt+ArrowDown";
    await page.keyboard.press(down);
    await page.locator(".status-bar", { hasText: "15:16" }).waitFor();
    await page.keyboard.press(down);
    await page.locator(".status-bar", { hasText: "13:15" }).waitFor();
  });

  await check("marks every way out of a method", async () => {
    await placeAfter("retu");
    await marks(1);
    assert.deepEqual(await marked(), ["return"]);
  });

  await check("names the arguments that do not say what they are", async () => {
    await openFile("ShopApplication.java");
    await page.locator(".cm-hint.parameter", { hasText: "count:" }).first().waitFor();
    const hints = await page.locator(".cm-hint.parameter").allInnerTexts();
    assert.ok(hints.includes("price:"), hints.join());
    assert.ok(!(await page.evaluate(() => document.querySelector(".cm-content").cmTile.view.state.doc.toString())).includes("price:"));
  });

  await check("shows the types of var and of the lines of a chain", async () => {
    await placeAfter("orders.pay(order);");
    await page.keyboard.press("Enter");
    await page.keyboard.type("var paid = orders.findByState(Order.State.PAID).stream()");
    await page.keyboard.press("Enter");
    await page.keyboard.type(".map(Order::total)");
    await page.keyboard.press("Enter");
    // Stream.toList is unavailable when the project uses JDK 8 or 11.
    await page.keyboard.insertText(".collect(java.util.stream.Collectors.toList());");
    await page.locator(".cm-hint.type", { hasText: "List<BigDecimal>" }).waitFor();
    await page.locator(".cm-hint.chain", { hasText: "Stream<BigDecimal>" }).waitFor();
  });

  await check("says what a call takes while one writes it", async () => {
    await page.keyboard.press("Enter");
    await page.keyboard.type("order.add(");
    const info = page.locator(".parameter-info");
    await info.locator("b", { hasText: "String name" }).waitFor();
    await page.keyboard.type("\"Milk\", ");
    await info.locator("b", { hasText: "String price" }).waitFor();
    await page.keyboard.press("Escape");
    await info.waitFor({ state: "detached" });
    await page.keyboard.press(`${mod}+p`);
    await info.locator("b", { hasText: "String price" }).waitFor();
    await page.keyboard.press("Escape");
  });

  await check("goes to the mistakes with F2 and says what is wrong", async () => {
    await page.keyboard.press("ArrowUp");
    await page.locator(".cm-inspections .bad").waitFor();
    await page.keyboard.press("F2");
    await page.locator(".problem-tip .bad").waitFor();
    assert.ok((await page.locator(".cm-stripe .error").count()) > 0);
    await page.keyboard.press("ArrowLeft");
    await page.locator(".problem-tip").waitFor({ state: "detached" });
  });

  await check("finds nothing wrong when it is put right", async () => {
    await placeAfter("order.add(\"Milk\", ");
    for (let i = 0; i < "order.add(\"Milk\", ".length; i++) await page.keyboard.press("Backspace");
    await page.keyboard.press(`${mod}+Shift+End`.replace("+Shift+End", "+s"));
    await openFile("OrderServiceImpl.java");
    await page.locator(".cm-inspections .good").waitFor();
  });

  await check("explains a name with F1", async () => {
    await placeAfter("order.pa");
    await page.keyboard.press(isMac ? "F1" : "Control+q");
    await page.locator(".cm-tooltip .hover-signature", { hasText: "void pay()" }).waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".cm-tooltip .hover-signature").waitFor({ state: "detached" });
  });

  await check("shows a definition without going there", async () => {
    await placeAfter("order.getSta");
    await page.keyboard.press(isMac ? "Alt+Space" : "Control+Shift+i");
    await peek.locator("b", { hasText: "getState" }).waitFor();
    await peek.locator(".cm-content", { hasText: "return state;" }).waitFor();
    assert.equal(await peek.locator(".cm-lineNumbers .cm-gutterElement").nth(1).innerText(), "24");
    assert.equal(await tab(), "OrderServiceImpl.java");
  });

  await check("opens it with Enter", async () => {
    await page.keyboard.press("Enter");
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "Order.java");
    await page.locator(".status-bar", { hasText: "24:" }).waitFor();
    await page.keyboard.press(isMac ? "Meta+BracketLeft" : "Control+Alt+ArrowLeft");
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderServiceImpl.java");
  });

  await check("shows what implements a method", async () => {
    await openFile("OrderService.java");
    await placeAfter("void pa");
    await page.keyboard.press(isMac ? "Meta+Alt+y" : "Control+Alt+Shift+i");
    await peek.locator(".detail", { hasText: "OrderServiceImpl" }).waitFor();
    await peek.locator(".cm-content", { hasText: "order.pay();" }).waitFor();
    await page.keyboard.press("Escape");
    await peek.waitFor({ state: "detached" });
  });

  await check("goes to the method that is implemented", async () => {
    await openFile("OrderServiceImpl.java");
    await placeAfter("order.pa");
    await page.keyboard.press(`${mod}+u`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderService.java");
    await page.locator(".status-bar", { hasText: "10:" }).waitFor();
  });

  await check("shows the classes above and below one", async () => {
    await placeAfter("interface OrderSer");
    await page.keyboard.press("Control+h");
    await tree.locator(".row .name", { hasText: "OrderServiceImpl" }).waitFor();
    assert.deepEqual(await names(), ["OrderService", "OrderServiceImpl"]);
    await tree.locator(".row", { hasText: "OrderServiceImpl" }).click();
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderServiceImpl.java");
    await tree.locator(".segments button", { hasText: "父类型" }).click();
    assert.deepEqual(await names(), ["OrderService"]);
  });

  await check("shows who calls a method, and who calls that", async () => {
    await openFile("Order.java");
    await placeAfter("void pa");
    await page.keyboard.press(isMac ? "Control+Alt+h" : "Control+Alt+h");
    const row = tree.locator(".row", { hasText: "OrderServiceImpl" });
    await row.waitFor();
    assert.deepEqual(await names(), ["pay()", "pay(Order order)"]);
    await row.locator(".chevron").click();
    await tree.locator(".row", { hasText: "ShopApplication" }).waitFor();
    await row.click();
    await tree.locator(".call-sites mark", { hasText: "pay" }).waitFor();
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderServiceImpl.java");
  });

  await check("shows what a method calls itself", async () => {
    await tree.locator(".segments button", { hasText: "它调用谁" }).click();
    await page.waitForFunction(() => !document.querySelector(".hierarchy .spin"));
    await openFile("OrderServiceImpl.java");
    await placeAfter("orders.add(ord");
    await page.keyboard.press("Control+Alt+h");
    await tree.locator(".row", { hasText: "Order(long id)" }).waitFor();
  });

  await check("says when there is no method at the cursor", async () => {
    await placeAfter("import java.util.Li");
    app.expectRefusal("java.callable", realpathSync.native(file("core/src/main/java/shop/core/OrderServiceImpl.java")), "noMethod");
    await page.keyboard.press("Control+Alt+h");
    await toast("光标不在方法上");
  });

  await check("keeps the class and the method in sight while one scrolls", async () => {
    await page.locator(".hierarchy button[aria-label=隐藏面板], .hierarchy .tools button").last().click();
    await openFile("Order.java");
    await placeAfter("return price.multi");
    await page.evaluate(() => {
      const scroller = document.querySelector(".editor .cm-scroller");
      const line = [...document.querySelectorAll(".editor .cm-line")].find((l) => l.textContent.includes("this.name = name"));
      scroller.scrollTop += line.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
    });
    // The outer header may already be present before the scroll is measured.
    await page.locator(".cm-sticky code", { hasText: "public static class Item" }).waitFor();
    const kept = (await page.locator(".cm-sticky code").allInnerTexts()).map((text) => text.trim());
    assert.deepEqual(kept.slice(0, 2), ["public class Order {", "public static class Item {"]);
    await page.locator(".cm-sticky > div").nth(1).click();
    await page.locator(".status-bar", { hasText: "50:5" }).waitFor();
  });

  await check("the hints can be turned off", async () => {
    await openFile("ShopApplication.java");
    await page.locator(".cm-hint.parameter").first().waitFor();
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await page.locator(".modal input").first().fill("参数名");
    await page.locator(".modal label", { hasText: "参数名" }).click();
    await page.keyboard.press("Escape");
    await page.locator(".modal").waitFor({ state: "detached" });
    await page.waitForFunction(() => document.querySelectorAll(".cm-hint.parameter").length === 0);
    assert.ok((await lines()).includes("orders.pay(order)"));
  });
}
