// Spring Boot's configuration: the keys and values there are, what they mean,
// what is wrong, and where a key is read.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

export default async function config({ app, page, check, file, mod, placeAfter, lines, tab, openFile, acceptFirst }) {
  const path = file("app/src/main/resources/application.yml");
  const saved = async (pattern) => {
    for (let i = 0; i < 50 && !pattern.test(readFileSync(path, "utf8")); i++) await page.waitForTimeout(100);
    assert.match(readFileSync(path, "utf8"), pattern);
  };
  const list = page.locator(".cm-tooltip-autocomplete");

  await check("opens application.yml", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("application.yml");
    await page.locator(".cm-content", { hasText: "name: 舢板" }).waitFor();
  });

  await check("offers keys with what they mean", async () => {
    await page.locator(".cm-content").click();
    await page.keyboard.press(`${mod}+End`);
    await page.keyboard.type("tab");
    await list.locator("li", { hasText: "shop.tables" }).waitFor();
    await page.locator(".cm-completionInfo", { hasText: "How many tables there are." }).waitFor();
    await page.locator(".cm-completionInfo", { hasText: "默认值：6" }).waitFor();
  });

  await check("puts a key where its parent is", async () => {
    await acceptFirst();
    await page.keyboard.type("8");
    assert.match(await lines(), /shop:\n {2}name: 舢板\n {2}tables: 8/);
    await saved(/\n\nshop:\n {2}name: 舢板\n {2}tables: 8\n$/);
  });

  await check("offers the constants of an enum as values", async () => {
    await page.keyboard.press("Enter");
    await page.keyboard.type("sta");
    await list.locator("li", { hasText: "state" }).waitFor();
    await acceptFirst();
    await list.locator("li", { hasText: "shipped" }).waitFor();
    await page.keyboard.type("pa");
    await acceptFirst();
    await saved(/ {2}tables: 8\n {2}state: paid\n$/);
  });

  await check("marks what is wrong", async () => {
    await page.keyboard.press("Enter");
    await page.keyboard.type("open: maybe");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Enter");
    await page.keyboard.type("currency: CNY");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Enter");
    await page.keyboard.type("nmae: x");
    await page.keyboard.press("Escape");
    await page.locator(".cm-lintRange-error", { hasText: "maybe" }).waitFor();
    await page.locator(".cm-lintRange-warning.cm-deprecated", { hasText: "currency" }).waitFor();
    await page.locator(".cm-lintRange-warning", { hasText: "nmae" }).waitFor();
    await page.locator(".cm-lintRange-error", { hasText: "maybe" }).hover();
    await page.locator(".cm-tooltip-lint", { hasText: "maybe 不是 true 或 false" }).waitFor();
  });

  await check("explains a key", async () => {
    await page.mouse.move(0, 0);
    await page.locator(".cm-line", { hasText: "currency: CNY" }).locator("text=currency").hover();
    await page.locator(".hover-doc", { hasText: "已弃用，改用 shop.prices.currency" }).waitFor();
    await page.mouse.move(0, 0);
    await page.locator(".cm-line", { hasText: "name: 舢板" }).locator("text=name").hover();
    const hover = page.locator(".hover-doc", { hasText: "shop.name: String" });
    await hover.waitFor();
    assert.match(await hover.innerText(), /The name on the sign\.[\s\S]*默认值：Sampan/);
  });

  await check("goes to where a key is read", async () => {
    await page.mouse.move(0, 0);
    await placeAfter("  sta");
    await page.keyboard.press(`${mod}+b`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "Order.java");
    await page.locator(".cm-activeLine", { hasText: "private State state" }).waitFor();
    assert.equal(await tab(), "Order.java");
  });
}
