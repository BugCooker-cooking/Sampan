// Reading, writing and running code.

import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";

export default async function edit({ app, page, check, file, isMac, mod, openFile, placeAfter, search, lines, tab, acceptFirst }) {
  await check("opens a project and shows its files", async () => {
    await app.open();
    await page.locator(".tree .row", { hasText: "core" }).waitFor();
    await page.locator(".status-bar", { hasText: "6 个类" }).waitFor();
    assert.ok(await page.locator(".run-button").first().isDisabled());
  });

  await check("finds a class by its initials", async () => {
    await search("OSI");
    await page.locator(".picker .row.selected", { hasText: "OrderServiceImpl" }).waitFor();
  });

  await check("opens it, and its outline", async () => {
    await page.keyboard.press("Enter");
    await page.locator(".cm-editor.cm-focused .cm-content", { hasText: "findByState" }).waitFor();
    assert.equal(await tab(), "OrderServiceImpl.java");
    await page.keyboard.press(`${mod}+F12`);
    await page.locator(".picker .row", { hasText: "findByState(State state)" }).waitFor();
    await page.keyboard.press("Escape");
  });

  await check("goes to a method in another file and back", async () => {
    await placeAfter("order.pa");
    await page.keyboard.press(`${mod}+b`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "Order.java");
    await page.locator(".cm-activeLine", { hasText: "void pay()" }).waitFor();
    await page.keyboard.press(isMac ? "Meta+BracketLeft" : "Control+Alt+ArrowLeft");
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderServiceImpl.java");
  });

  await check("opens the source of the JDK", async () => {
    await placeAfter("import java.util.ArrayLis");
    await page.keyboard.press(`${mod}+b`);
    await page.locator(".banner", { hasText: "java.util.ArrayList" }).waitFor();
    await page.locator(".cm-activeLine", { hasText: "public class ArrayList<E>" }).waitFor();
    await page.keyboard.press(isMac ? "Meta+w" : "Control+F4");
  });

  await check("finds usages", async () => {
    await page.locator(".tab-title", { hasText: /^Order\.java$/ }).click();
    await placeAfter("public long getI");
    await page.keyboard.press("Alt+F7");
    await page.locator(".usages", { hasText: "Order.getId()" }).waitFor();
    await page.locator(".bottom .row.match", { hasText: "order.getId()" }).waitFor();
  });

  await check("completes members with the right types", async () => {
    await page.locator(".tab", { hasText: "OrderServiceImpl.java" }).click();
    await placeAfter("orders.add(order);");
    await page.keyboard.press("Enter");
    await page.keyboard.type("order.getIte");
    const first = page.locator(".cm-tooltip-autocomplete li").first();
    // The list may open at "order." and only then follow what is typed.
    await first.filter({ hasText: "getItems()" }).waitFor();
    assert.match(await first.innerText(), /getItems\(\)[\s\S]*List<Item>/);
  });

  await check("adds the import of a class", async () => {
    await acceptFirst();
    await page.keyboard.type(";");
    await page.keyboard.press("Enter");
    await page.keyboard.type("LocalDateTi");
    await page.locator(".cm-tooltip-autocomplete li", { hasText: "java.time" }).first().waitFor();
    await acceptFirst();
    await page.keyboard.type(" now = LocalDateTime.no");
    await page.locator(".cm-tooltip-autocomplete li", { hasText: "now()" }).first().waitFor();
    await acceptFirst();
    await page.keyboard.type(";");
    const text = await lines();
    assert.match(text, /import java\.time\.LocalDateTime;\nimport java\.util\.ArrayList;/);
    assert.match(text, /order\.getItems\(\);\n\s+LocalDateTime now = LocalDateTime\.now\(\);/);
  });

  await check("saves by itself", async () => {
    const path = file("core/src/main/java/shop/core/OrderServiceImpl.java");
    for (let i = 0; i < 50 && !readFileSync(path, "utf8").includes("LocalDateTime.now();"); i++) await page.waitForTimeout(100);
    assert.match(readFileSync(path, "utf8"), /LocalDateTime\.now\(\);/);
  });

  await check("marks a mistake while typing", async () => {
    await page.keyboard.press("Enter");
    await page.keyboard.type("int broken = ;");
    await page.locator(".cm-lintRange-error").first().waitFor();
    for (let i = 0; i < 2; i++) await page.keyboard.press("Backspace");
    await page.keyboard.type(' "text";');
  });

  await check("shows what the compiler says after saving", async () => {
    await page.locator(".strip .mark", { hasText: "1" }).waitFor();
    await page.keyboard.press(isMac ? "Meta+6" : "Alt+6");
    await page.locator(".bottom .row", { hasText: "OrderServiceImpl.java" }).waitFor();
    await page.locator(".cm-lintRange-error", { hasText: "text" }).waitFor();
  });

  await check("clears it when it is fixed", async () => {
    await page.locator(".bottom .row", { hasText: "OrderServiceImpl.java" }).click();
    await placeAfter('"text"');
    for (let i = 0; i < 6; i++) await page.keyboard.press("Backspace");
    await page.keyboard.type("1");
    await page.locator(".bottom .empty").waitFor();
  });

  await check("runs the application", async () => {
    assert.ok(await page.locator(".run-button").first().isDisabled());
    await openFile("ShopApplication.java");
    await page.locator(".run-button").first().click();
    await page.locator(".run-status", { hasText: "退出码 0" }).waitFor();
    await page.locator(".console", { hasText: "Order 1 costs 33.00" }).waitFor();
    await page.locator(".console", { hasText: "Shop 1.0.0 is open" }).waitFor();
  });

  await check("runs it with arguments and follows a stack trace", async () => {
    // The run button made a configuration for the class, as in IDEA.
    await page.locator(".run-box .chooser", { hasText: "ShopApplication" }).click();
    await page.locator(".menu button", { hasText: "编辑配置" }).click();
    await page.locator(".configs-list button.active.temporary", { hasText: "ShopApplication" }).waitFor();
    await page.locator(".modal .form-row", { hasText: "程序参数" }).locator("input").fill("lunch");
    await page.locator(".modal .primary").click();
    await page.locator(".run-status", { hasText: "退出码 1" }).waitFor();
    await page.locator(".console", { hasText: "Closed for lunch" }).waitFor();
  });

  await check("takes over changes made by another program", async () => {
    const path = file("core/src/main/java/shop/core/Order.java");
    await page.locator(".tab-title", { hasText: /^Order\.java$/ }).click();
    writeFileSync(path, readFileSync(path, "utf8").replace("An order with its items.", "Edited by an agent."));
    await page.locator(".cm-content", { hasText: "Edited by an agent." }).waitFor();
  });

  await check("finds text in files", async () => {
    await page.keyboard.press(`${mod}+Shift+f`);
    await page.locator(".find-header input").first().fill("BigDecimal.ZERO");
    await page.locator(".bottom .row.match mark", { hasText: "BigDecimal.ZERO" }).waitFor();
  });

  await check("shows modules and dependencies", async () => {
    await page.locator(".strip button[aria-label=Maven]").click();
    const maven = page.locator("aside").last();
    await maven.locator(".row", { hasText: "shop-app" }).locator(".chevron").click();
    await maven.locator(".row", { hasText: "依赖" }).click();
    await maven.locator(".row", { hasText: "shop-core" }).nth(1).waitFor();
    await maven.locator(".row", { hasText: "生命周期" }).first().click();
    await maven.locator(".row", { hasText: "package" }).waitFor();
  });

  await check("runs commands in a terminal", async () => {
    await page.keyboard.press("Alt+F12");
    await page.locator(".console .xterm-helper-textarea").last().focus();
    await page.waitForTimeout(500);
    await page.keyboard.type("echo sam''pan-$((6*7))\n");
    if (process.platform !== "win32") await page.locator(".console", { hasText: "sampan-42" }).waitFor();
  });

  await check("changes theme and language", async () => {
    await page.locator("button[aria-label^=设置]").click();
    await page.locator(".theme-choice", { hasText: "深色" }).click();
    await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
    await page.locator(".segments button", { hasText: "English" }).click();
    await page.locator(".modal h1", { hasText: "Settings" }).waitFor();
  });
}
