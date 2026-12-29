// Code that the IDE writes: quick fixes, generated methods, extracted and
// inlined code, formatting and imports.

import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";

export default async function code({ app, page, check, file, isMac, mod, openFile, placeAfter, lines, tab }) {
  const core = (name) => file("core", "src", "main", "java", "shop", "core", name);
  const shop = (name) => file("app", "src", "main", "java", "shop", "app", name);
  const popup = page.locator(".popover.pick");
  const choice = (text) => popup.locator("li", { hasText: text });
  const members = page.locator(".modal", { has: page.locator(".members") });
  const toast = (text) => page.locator(".toast", { hasText: text }).waitFor();
  const shows = (text) => page.waitForFunction((text) => document.querySelector(".cm-content").innerText.includes(text), text);
  const gone = (text) => page.waitForFunction((text) => !document.querySelector(".cm-content").innerText.includes(text), text);
  /** Waits until the file on the disk has been saved with something in it. */
  const saved = async (path, pattern) => {
    for (let i = 0; i < 50 && !pattern.test(readFileSync(path, "utf8")); i++) await page.waitForTimeout(100);
    assert.match(readFileSync(path, "utf8"), pattern);
  };
  const choose = async (text) => {
    await choice(text).waitFor();
    await choice(text).click();
    await popup.waitFor({ state: "detached" });
  };

  await check("imports a class with ⌥⏎ and shows what changes", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("OrderServiceImpl.java");
    await placeAfter("orders.add(order);");
    await page.keyboard.press("Enter");
    await page.keyboard.type("Map<String, Integer> counts = new HashMap<>();");
    await placeAfter("Ma");
    await page.locator(".cm-run-gutter .bulb.fix").waitFor();
    await page.keyboard.press("Alt+Enter");
    await choice("导入 java.util.Map").waitFor();
    await popup.locator(".pick-preview .line.added", { hasText: "import java.util.Map;" }).waitFor();
    await page.keyboard.press("Enter");
    await shows("import java.util.Map;");
  });

  await check("offers the same with the light bulb", async () => {
    await placeAfter("new HashM");
    const bulb = page.locator(".cm-run-gutter .bulb.fix");
    await bulb.waitFor();
    await bulb.click();
    await choose("导入 java.util.HashMap");
    await shows("import java.util.HashMap;");
    await saved(core("OrderServiceImpl.java"), /import java\.util\.HashMap;\nimport java\.util\.List;\nimport java\.util\.Map;/);
  });

  await check("creates a method in the interface that is called", async () => {
    await openFile("ShopApplication.java");
    await placeAfter("orders.pay(order);");
    await page.keyboard.press("Enter");
    await page.keyboard.type("orders.cancel(order);");
    await placeAfter("orders.canc");
    await page.keyboard.press("Alt+Enter");
    await choice("新建方法 cancel()").waitFor();
    await popup.locator(".pick-file", { hasText: "OrderService.java" }).waitFor();
    await page.keyboard.press("Enter");
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderService.java");
    await shows("void cancel(Order order);");
    await saved(core("OrderService.java"), /void cancel\(Order order\);/);
  });

  await check("implements what the interface asks for", async () => {
    await openFile("OrderServiceImpl.java");
    await placeAfter("public class OrderServ");
    await page.keyboard.press("Control+i");
    await members.locator("[role=option][aria-selected=true]", { hasText: "cancel" }).waitFor();
    await page.keyboard.press("Enter");
    await shows("public void cancel(Order order) {");
    await saved(core("OrderServiceImpl.java"), /@Override\n {4}public void cancel\(Order order\) \{/);
  });

  await check("creates a class in a new file", async () => {
    await openFile("ShopApplication.java");
    await placeAfter("orders.cancel(order);");
    await page.keyboard.press("Enter");
    await page.keyboard.type("Coupon coupon = new Coupon();");
    await placeAfter("Coup");
    await page.keyboard.press("Alt+Enter");
    await choice("新建类 Coupon").waitFor();
    await popup.locator(".pick-file .tag", { hasText: "新文件" }).waitFor();
    await page.keyboard.press("Enter");
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "Coupon.java");
    assert.match(readFileSync(shop("Coupon.java"), "utf8"), /^package shop\.app;\n\npublic class Coupon \{/);
    await page.locator("button[aria-label=定位当前文件]").click();
    await page.locator(".tree .row.selected", { hasText: "Coupon.java" }).waitFor();
  });

  await check("generates toString() with the fields that are chosen", async () => {
    await openFile("Order.java");
    await placeAfter("void pay() {");
    await page.keyboard.press(isMac ? "Meta+n" : "Alt+Insert");
    await choice("toString()").waitFor();
    await page.keyboard.type("toS");
    await page.keyboard.press("Enter");
    await members.locator("h1", { hasText: "toString()" }).waitFor();
    // All fields are chosen; without the items it is shorter.
    await members.locator("[role=option]", { hasText: "items" }).click();
    await members.locator("footer button.primary").click();
    await shows("public String toString() {");
    await saved(core("Order.java"), /return "Order\{" \+\n\s+"id=" \+ id \+\n\s+", state=" \+ state \+\n\s+'\}';/);
  });

  await check("overrides a method of a superclass", async () => {
    await page.keyboard.press("Control+o");
    await members.locator("[role=option]", { hasText: "hashCode" }).click();
    await page.keyboard.press("Enter");
    await shows("public int hashCode() {");
    await saved(core("Order.java"), /@Override\n {4}public int hashCode\(\) \{\n {8}return super\.hashCode\(\);/);
  });

  await check("extracts a variable from all equal expressions", async () => {
    await openFile("ShopApplication.java");
    await placeAfter("System.ou");
    await page.keyboard.press(`${mod}+Alt+v`);
    await choose("全部替换（3 处）");
    await shows("PrintStream out = System.out;");
    // The new name can be typed right away, in every place at once.
    await page.keyboard.type("console");
    await page.keyboard.press("Escape");
    await shows("console.println(\"Paid: \"");
    assert.equal((await lines()).match(/console\.println/g)?.length, 3);
    await saved(shop("ShopApplication.java"), /import java\.io\.PrintStream;/);
  });

  await check("inlines it again", async () => {
    await placeAfter("PrintStream cons");
    await page.keyboard.press(`${mod}+Alt+n`);
    await gone("PrintStream console");
    assert.equal((await lines()).match(/System\.out\.println/g)?.length, 3);
  });

  await check("removes imports that are not used", async () => {
    await page.keyboard.press("Control+Alt+o");
    await toast("移除了 1 个没有用到的导入");
    await gone("import java.io.PrintStream;");
    await page.keyboard.press("Control+Alt+o");
    await toast("导入已经是最简的");
  });

  await check("extracts a method and takes it back with one undo", async () => {
    const before = await lines();
    await placeAfter("orders.pay(order);");
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press(`${mod}+Alt+m`);
    await shows("private static void extracted(");
    await page.keyboard.type("close");
    await page.keyboard.press("Escape");
    await shows("close(orders, order);");
    await page.keyboard.press(`${mod}+z`);
    await page.keyboard.press(`${mod}+z`);
    await gone("close(");
    assert.equal(await lines(), before);
  });

  await check("surrounds a statement with an if", async () => {
    await placeAfter("orders.pay(order);");
    await page.keyboard.press(`${mod}+Alt+t`);
    await choose("if / else");
    // The condition is chosen, to be typed over.
    await page.keyboard.type("args.length == 0");
    await shows("if (args.length == 0) {");
    await saved(shop("ShopApplication.java"), /if \(args\.length == 0\) \{\n {12}orders\.pay\(order\);\n {8}\} else \{\n\n {8}\}/);
  });

  await check("puts the indentation right", async () => {
    await placeAfter("Properties settings = new Prop");
    await page.keyboard.press("Home");
    await page.keyboard.press("Shift+Tab");
    await shows("\n    Properties settings");
    await page.keyboard.press(`${mod}+Alt+l`);
    await shows("\n        Properties settings");
    await page.keyboard.press(`${mod}+Alt+l`);
    await toast("格式已经是整齐的");
  });

  await check("lists all refactorings with their keys", async () => {
    await placeAfter("Properties sett");
    await page.keyboard.press(isMac ? "Control+t" : "Control+Alt+Shift+t");
    await choice("提取变量…").locator("kbd", { hasText: isMac ? "⌥⌘V" : "Ctrl+Alt+V" }).waitFor();
    await page.keyboard.type("重命名");
    await page.keyboard.press("Enter");
    await page.locator(".popover.rename").waitFor();
    await page.keyboard.press("Escape");
  });

  await check("does the same from the menu of a right click", async () => {
    const menu = page.locator(".menu");
    await openFile("Order.java");
    // Only what is near the screen is drawn, so a line is brought there first.
    await placeAfter("void pa");
    await page.locator(".cm-line", { hasText: "void pay() {" }).click({ button: "right" });
    await menu.locator("button", { hasText: "显示上下文操作" }).locator("kbd", { hasText: isMac ? "⌥⏎" : "Alt+Enter" }).waitFor();
    await menu.locator("button", { hasText: "生成…" }).click();
    await choice("构造方法").waitFor();
    await page.keyboard.press("Escape");
    await popup.waitFor({ state: "detached" });
    // The clipboard works with the mouse too.
    await page.evaluate(() => navigator.clipboard.writeText("/* pasted */"));
    await page.locator(".cm-line", { hasText: "state = State.PAID;" }).click({ button: "right", position: { x: 2, y: 5 } });
    await menu.locator("button", { hasText: "粘贴" }).click();
    await shows("/* pasted */");
    await placeAfter("public class Ord");
    await page.keyboard.press(`${mod}+a`);
    await page.locator(".cm-line", { hasText: "public class Order" }).click({ button: "right" });
    await menu.locator("button", { hasText: "复制" }).click();
    assert.match(await page.evaluate(() => navigator.clipboard.readText()), /^package shop\.core;[^]*\/\* pasted \*\//);
  });

  await check("says why nothing can be extracted", async () => {
    await openFile("ShopApplication.java");
    await placeAfter("public static void ma");
    await page.keyboard.press(`${mod}+Alt+v`);
    await toast("这里没有可以提取的表达式");
    assert.equal(await popup.count(), 0);
    assert.ok(existsSync(shop("Coupon.java")));
    assert.equal(await tab(), "ShopApplication.java");
  });
}
