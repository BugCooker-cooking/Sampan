// Translations: the files of a resource bundle side by side, and characters
// written as \uXXXX shown as themselves.

import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";

export default async function bundle({ app, page, check, file, mod, openFile, placeAfter }) {
  const folder = (...name) => file("app", "src", "main", "resources", ...name);
  writeFileSync(folder("messages.properties"), "# Shop\ngreeting=Welcome\nfarewell=Goodbye\ncart.empty=Your cart is empty\n");
  writeFileSync(folder("messages_zh_CN.properties"), "# 商店\ngreeting=\\u6B22\\u8FCE\ncart.empty=\\u8D2D\\u7269\\u8F66\\u662F\\u7A7A\\u7684\n");
  writeFileSync(folder("messages_en.properties"), "greeting=Welcome\nfarewell=Goodbye\n");
  const zh = () => readFileSync(folder("messages_zh_CN.properties"), "utf8");
  const grid = page.locator(".bundle-grid");
  const row = (key) => grid.locator(".bundle-row", { has: page.locator(".bundle-key", { hasText: new RegExp(`^${key.replace(".", "\\.")}$`) }) });
  // The columns are the file without a language, then en, then zh_CN.
  const cell = (key, column) => row(key).locator(".bundle-cell").nth(column);
  const missing = (key, column) => cell(key, column).filter({ hasText: "缺少翻译" }).waitFor();
  const until = async (read, pattern) => {
    for (let i = 0; i < 50 && !pattern.test(read()); i++) await page.waitForTimeout(100);
    assert.match(read(), pattern);
  };

  await check("shows escaped characters as they are", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("messages_zh_CN.properties");
    await page.locator(".cm-escaped", { hasText: "欢" }).waitFor();
    assert.equal(await page.locator(".cm-line", { hasText: "greeting=" }).innerText(), "greeting=欢迎");
    await page.locator(".mode-bar", { hasText: "messages 的 3 个文件" }).waitFor();
  });

  await check("keeps them escaped when something is typed", async () => {
    await placeAfter("greeting=");
    await page.keyboard.press("End");
    await page.keyboard.type("光临");
    await page.keyboard.press(`${mod}+s`);
    await until(zh, /^greeting=\\u6B22\\u8FCE\\u5149\\u4E34$/m);
    assert.equal(await page.locator(".cm-line", { hasText: "greeting=" }).innerText(), "greeting=欢迎光临");
  });

  await check("lays the languages side by side", async () => {
    await page.locator(".mode-bar button", { hasText: "资源包" }).click();
    await page.locator(".bundle-head .bundle-language", { hasText: "中文（中国）" }).waitFor();
    assert.deepEqual(await page.locator(".bundle-head .bundle-language").allInnerTexts(), ["默认", "英语", "中文（中国）"]);
    // Rows are drawn when they come into view, so wait for the text rather than read it at once.
    await cell("greeting", 2).filter({ hasText: /^欢迎光临$/ }).waitFor();
    await page.locator(".bundle-bar .tag", { hasText: "\\u 转义" }).waitFor();
    await missing("farewell", 2);
    await page.locator(".bundle-filter", { hasText: "2 个键缺少翻译" }).waitFor();
  });

  await check("fills in what is missing", async () => {
    await page.locator(".bundle-filter").click();
    assert.equal(await grid.locator(".bundle-row:not(.bundle-head)").count(), 2);
    await cell("farewell", 2).click();
    await page.keyboard.type("再见");
    // Tab saves it and goes on, here to the next row that lacks something.
    await page.keyboard.press("Tab");
    await page.locator(".bundle-cell.editing textarea").waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".bundle-filter", { hasText: "1 个键缺少翻译" }).waitFor();
    assert.match(zh(), /^farewell=\\u518D\\u89C1$/m);
    // Where it belongs: after the key that comes before it in the bundle.
    assert.ok(zh().indexOf("farewell") < zh().indexOf("cart.empty"));
    await cell("cart.empty", 1).click();
    await page.keyboard.type("Your cart is empty");
    await page.keyboard.press("Enter");
    await page.locator(".bundle-filter", { hasText: "都已翻译" }).waitFor();
    assert.match(readFileSync(folder("messages_en.properties"), "utf8"), /^cart\.empty=Your cart is empty$/m);
  });

  await check("adds, renames and deletes keys", async () => {
    await page.locator(".bundle-bar button", { hasText: "添加键" }).click();
    await page.keyboard.type("greeting");
    await page.locator(".bundle-new small", { hasText: "已有名为 greeting 的键" }).waitFor();
    await page.locator(".bundle-new input").fill("order.paid");
    await page.keyboard.press("Enter");
    await page.locator(".bundle-cell.editing textarea").waitFor();
    await page.keyboard.type("Paid, thank you");
    await page.keyboard.press("Enter");
    await missing("order.paid", 2);
    await until(() => readFileSync(folder("messages.properties"), "utf8"), /^order\.paid=Paid, thank you$/m);
    await row("order.paid").locator(".bundle-key").dblclick();
    await page.locator(".bundle-key.editing input").fill("order.done");
    await page.keyboard.press("Enter");
    await row("order.done").waitFor();
    await row("order.done").locator(".bundle-key").click({ button: "right" });
    await page.locator(".menu button", { hasText: "从所有文件中删除" }).click();
    await row("order.done").waitFor({ state: "detached" });
    assert.doesNotMatch(readFileSync(folder("messages.properties"), "utf8"), /order/);
  });

  await check("searches keys and text, and goes to a line", async () => {
    await page.locator(".bundle-search input").fill("再见");
    assert.equal(await grid.locator(".bundle-row:not(.bundle-head)").count(), 1);
    await row("farewell").locator(".bundle-key").click({ button: "right" });
    await page.locator(".menu button", { hasText: "在“messages_zh_CN.properties”中查看" }).click();
    await page.locator(".editor-box:not([hidden]) .cm-activeLine", { hasText: "farewell=再见" }).waitFor();
    await page.locator(".mode-bar button.active", { hasText: "文本" }).waitFor();
  });
}
