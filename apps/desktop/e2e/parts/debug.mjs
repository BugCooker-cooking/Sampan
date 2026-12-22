// Stopping a program, looking into it, changing it and letting it go on.

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";

export default async function debug({ app, page, check, file, isMac, mod, openFile, tab, acceptFirst, placeAfter }) {
  const keys = isMac
    ? { resume: "Meta+Alt+r", evaluate: "Alt+F8", breakpoints: "Meta+Shift+F8", stop: "Meta+F2", build: "Meta+F9" }
    : { resume: "F9", evaluate: "Alt+F8", breakpoints: "Control+Shift+F8", stop: "Control+F2", build: "Control+F9" };
  const gutter = (line) => page.locator(".editor .cm-lineNumbers .cm-gutterElement", { hasText: new RegExp(`^${line}$`) });
  const marks = () => page.locator(".editor .cm-lineNumbers .breakpoint");
  // Inline hints can arrive before or after a frame changes. Match the
  // source text, independent of parameter names and debugger decorations.
  const atLine = (kind, text) => page.waitForFunction(({ kind, text }) => {
    const line = document.querySelector(".editor .cm-line." + kind)?.cloneNode(true);
    if (!line) return false;
    line.querySelectorAll(".cm-hint, .cm-values").forEach((node) => node.remove());
    return line.textContent.includes(text);
  }, { kind, text });
  const stopped = (text) => atLine("cm-stop-line", text);
  /** A row with a value: what it is called, and how it ends. */
  const value = (name, text = "") =>
    page.locator(".debug-values .row").filter({ has: page.getByText(name, { exact: true }) }).filter({ hasText: text }).first();
  const inline = (text) => page.locator(".editor .cm-values > span", { hasText: text }).first().waitFor();

  // A build can finish before its debugger notification reaches the toolbar.
  // Exercise this order without depending on the speed of the event stream.
  await page.addInitScript(() => {
    window.EventSource = class extends EventSource {
      constructor(...args) {
        super(...args);
        this.addEventListener("message", (message) => {
          if (!message.data.includes('"outdated"')) return;
          const event = JSON.parse(message.data);
          if (event.type === "debug" && event.state.outdated > 0) message.stopImmediatePropagation();
        });
      }
    };
  });

  await check("stops at a breakpoint", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "6 个类" }).waitFor();
    await openFile("Order.java");
    await gutter(33).click();
    await marks().first().waitFor();
    assert.ok(await page.locator(".debug-button").isDisabled());
    await openFile("ShopApplication.java");
    await page.locator(".debug-button").click();
    await stopped("items.add(new Item");
    await value("name", '"Tea"').waitFor();
    await inline('price: "12.50"');
    assert.deepEqual(await page.locator(".debug-frames .frame .name").allInnerTexts(), ["add", "main"]);
  });

  await check("answers questions and completes them", async () => {
    await page.keyboard.press(keys.evaluate);
    await page.keyboard.type("price.le");
    await page.locator(".cm-tooltip-autocomplete li", { hasText: "length()" }).waitFor();
    await acceptFirst();
    await page.keyboard.type(" * count");
    await page.keyboard.press("Enter");
    await value("price.length() * count", /=10$/).waitFor();
    await page.keyboard.press(`${mod}+Shift+Enter`);
    await page.locator(".debug-values .ask .cm-placeholder").waitFor();
  });

  await check("works out what only a compiler understands", async () => {
    // The Java 8 fixture can select an older installed JDK than the CI shell.
    await page.keyboard.insertText('java.util.stream.Stream.of(name, price).map(s -> s + "!").collect(java.util.stream.Collectors.toList())');
    await page.keyboard.press("Enter");
    const answer = page.locator(".debug-values .row", { hasText: "size = 2" });
    await answer.locator(".chevron").click();
    await value("0", '"Tea!"').waitFor();
  });

  await check("says what is wrong with a question", async () => {
    await page.keyboard.press(keys.evaluate);
    await page.keyboard.press(`${mod}+a`);
    await page.keyboard.type("nothing.here");
    await page.keyboard.press("Enter");
    await value("nothing.here", "找不到 nothing.here").waitFor();
  });

  await check("steps, and shows what has changed", async () => {
    await page.keyboard.press("F8");
    await stopped("return this;");
    await page.locator(".editor .cm-values .changed", { hasText: "items: size = 1" }).waitFor();
    await value("price.length() * count", /=10$/).waitFor();
  });

  await check("changes a variable", async () => {
    await value("count", /=2$/).click();
    const height = await value("count", /=2$/).locator(".value-text").evaluate((e) => e.clientHeight);
    assert.ok(height > 0 && height <= 24, "the value should fit inside its row");
    await page.keyboard.press("F2");
    await page.locator(".debug-values .value-field .cm-content[aria-label=count]").waitFor();
    await page.keyboard.press(`${mod}+a`);
    await page.keyboard.type("price.length() - 1");
    await page.keyboard.press("Enter");
    await value("count", /=4$/).waitFor();
    await value("price.length() * count", /=20$/).waitFor();
  });

  await check("shows the value the pointer is on", async () => {
    const line = page.locator(".editor .cm-line", { hasText: "items.add(new Item" });
    // Highlighting and inline debugger values can redraw this line. Point
    // at the identifier in the source text, regardless of its decorations.
    const position = await line.evaluate((element) => {
      const text = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
      while (text.nextNode()) {
        const node = text.currentNode;
        const at = node.textContent.indexOf("items");
        if (at < 0) continue;
        const range = new Range();
        range.setStart(node, at);
        range.setEnd(node, at + 5);
        const box = range.getBoundingClientRect();
        const row = element.getBoundingClientRect();
        return { x: box.left + box.width / 2 - row.left, y: box.top + box.height / 2 - row.top };
      }
      throw new Error("items is missing from the line");
    });
    await line.hover({ position });
    await page.locator(".cm-tooltip .row", { hasText: "size = 1" }).waitFor();
    await page.locator(".cm-tooltip .row .chevron").first().click();
    await page.locator(".cm-tooltip .row", { hasText: "Item" }).first().waitFor();
    await page.mouse.move(300, 4);
    await page.locator(".cm-tooltip .row").first().waitFor({ state: "detached" });
  });

  await check("shows who has called", async () => {
    await page.locator(".debug-frames .frame", { hasText: "main" }).click();
    await atLine("cm-call-line", 'orders.create("舢板")');
    assert.equal(await tab(), "ShopApplication.java");
    await value("settings").waitFor();
    await page.locator(".debug-frames .frame", { hasText: "add" }).click();
    await stopped("return this;");
  });

  await check("repeats a method", async () => {
    await page.locator(".debug button[aria-label^=退回到调用处]").click();
    await stopped('orders.create("舢板")');
    await page.keyboard.press(keys.resume);
    await stopped("items.add(new Item");
    // What the method has done to its parameters stays.
    await value("count", /=4$/).waitFor();
  });

  await check("stops only if a condition holds", async () => {
    await gutter(33).or(marks().first()).first().click({ button: "right" });
    await page.locator(".popover").waitFor();
    await page.keyboard.type("count < 2");
    await page.keyboard.press("Enter");
    await page.locator(".popover").waitFor({ state: "detached" });
    await page.keyboard.press(keys.resume);
    await value("name", '"Cup"').waitFor();
    await value("count", /=1$/).waitFor();
  });

  await check("runs to the cursor", async () => {
    await page.locator(".tab", { hasText: "ShopApplication.java" }).click();
    await placeAfter("orders.pay(orde");
    await page.keyboard.press("Alt+F9");
    await stopped("orders.pay(order);");
  });

  await check("goes into code of the JDK if asked to", async () => {
    await page.keyboard.press("F8");
    await stopped('"Shop "');
    await page.keyboard.press("Alt+Shift+F7");
    // Some JDKs check package access when ShopApplication first resolves
    // StringBuilder. Step out of that frame before entering the constructor.
    await page.locator(".banner", { hasText: /java\.lang\.(ClassLoader|StringBuilder)/ }).waitFor();
    if (await page.locator(".banner", { hasText: "java.lang.ClassLoader" }).isVisible()) {
      await page.locator(".debug-frames .frame .name", { hasText: "checkPackageAccess" }).first().waitFor();
      await page.keyboard.press("Shift+F8");
      await stopped('"Shop "');
      await page.keyboard.press("Alt+Shift+F7");
    }
    // Java 8 has nothing better than a builder to join strings.
    await page.locator(".banner", { hasText: "java.lang.StringBuilder" }).waitFor();
    await stopped("super(16);");
    await page.keyboard.press("Shift+F8");
    await stopped('"Shop "');
  });

  await check("takes over changed code while the program runs", async () => {
    await page.locator(".tab", { hasText: "Order.java" }).click();
    await placeAfter("return items.stream().map(Item::total).reduce(BigDecimal.ZERO, BigDecimal::add)");
    await page.keyboard.type(".negate()");
    await page.keyboard.press(keys.build);
    await page.locator(".toasts button", { hasText: "已替换" }).waitFor();
    await page.keyboard.press(keys.resume);
    await page.locator(".console", { hasText: "Order 1 costs -83.00" }).waitFor();
  });

  await check("stops where an exception is thrown", async () => {
    await page.locator(".run-box .chooser").click();
    await page.locator(".menu button", { hasText: "编辑配置" }).click();
    await page.locator(".modal .form-row", { hasText: "程序参数" }).locator("input").fill("lunch");
    await page.locator(".modal button", { hasText: "保存并调试" }).click();
    await page.locator(".editor .cm-stop-line", { hasText: "items.add(new Item" }).waitFor();
    await page.locator(".debug button[aria-label^=停用全部断点]").click();
    await page.locator(".debug button[aria-label^=停用全部断点]").click();
    await page.keyboard.press(keys.resume);
    await stopped('"Closed for "');
    await page.locator(".reason.bad", { hasText: "IllegalStateException Closed for lunch" }).waitFor();
    await page.keyboard.press(keys.stop);
    await page.locator(".debug .run-status", { hasText: "退出码" }).waitFor();
  });

  await check("lists the breakpoints", async () => {
    await page.keyboard.press(keys.breakpoints);
    await page.locator(".breakpoint-list .row", { hasText: "Order.java:33" }).click();
    await page.locator(".modal .expression", { hasText: "count < 2" }).waitFor();
    await page.locator(".modal button", { hasText: "全部移除" }).click();
    await page.keyboard.press("Escape");
    await page.locator(".modal").waitFor({ state: "detached" });
    assert.equal(await marks().count(), 0);
  });

  await check("attaches to a program that runs already", async () => {
    const port = await new Promise((done) => {
      const server = createServer().listen(0, "127.0.0.1", () => {
        const { port } = server.address();
        server.close(() => done(port));
      });
    });
    const source = join(app.folder, "..", "Waits.java");
    writeFileSync(source, "public class Waits { public static void main(String[] a) throws Exception { for (int n = 0; ; n++) { Thread.sleep(50); } } }");
    const java = process.env.JAVA_HOME ? join(process.env.JAVA_HOME, "bin", "java") : "java";
    const program = spawn(java, [`-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:${port}`, source], { stdio: ["ignore", "pipe", "inherit"] });
    try {
      await new Promise((done) => program.stdout.once("data", done));
      await page.keyboard.press("Control+Alt+F5");
      await page.locator(".modal input").first().fill(`localhost:${port}`);
      await page.keyboard.press("Enter");
      await page.locator(".debug .run-status", { hasText: "运行中" }).waitFor();
      await page.locator(".debug .stepping button").first().click();
      await page.locator(".debug-frames .frame").first().waitFor();
      await page.locator(".debug button[aria-label^=断开]").click();
      await page.locator(".debug .run-status", { hasText: "已结束" }).waitFor();
      assert.equal(program.exitCode, null);
    } finally {
      program.kill();
    }
  });
}
