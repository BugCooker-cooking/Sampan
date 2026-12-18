// The settings: how code looks, the shortcuts there are, and that it all stays
// for the next time.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";

export default async function settings({ app, page, check, isMac, openFile }) {
  const modal = page.locator(".modal");
  const open = async () => {
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await modal.locator(".settings").waitFor();
  };
  const section = (name) => modal.locator(".settings nav button", { hasText: name }).click();
  const option = (label) => modal.locator(".settings-check", { hasText: label }).locator("input");
  /** Waits until the code in the editor has this style. */
  const styled = (name, value) =>
    page.waitForFunction(([name, value]) => {
      const content = document.querySelector(".editor-box .cm-content");
      return content && getComputedStyle(content)[name] === value;
    }, [name, value]);
  const saved = async (expected) => {
    const file = join(app.tmp, "sampan", "data", "settings.json");
    const read = () => {
      const { fontSize, wrap, whitespace } = JSON.parse(readFileSync(file, "utf8")).editor ?? {};
      return { fontSize, wrap, whitespace };
    };
    for (let i = 0; i < 50 && JSON.stringify(read()) !== JSON.stringify(expected); i++) await page.waitForTimeout(100);
    assert.deepEqual(read(), expected);
  };

  await check("opens the settings with the shortcut of IDEA", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Order.java");
    await page.locator(".cm-content", { hasText: "public class Order" }).waitFor();
    await open();
  });

  await check("changes the size of code at once", async () => {
    await section("编辑器");
    await styled("fontSize", "13px");
    await modal.locator("select[aria-label=字号]").selectOption("16");
    await styled("fontSize", "16px");
    assert.equal(await modal.locator(".settings-preview .cm-content").evaluate((e) => getComputedStyle(e).fontSize), "16px");
  });

  await check("wraps long lines and shows spaces", async () => {
    await option("自动换行").check();
    await styled("whiteSpace", "pre-wrap");
    await option("显示空白字符").check();
    await page.locator(".editor-box .cm-highlightSpace").first().waitFor();
    await option("显示空白字符").uncheck();
    await page.waitForFunction(() => document.querySelectorAll(".editor-box .cm-highlightSpace").length === 0);
  });

  await check("finds a shortcut by what it does", async () => {
    await modal.locator(".settings-search input").fill("重命名");
    await modal.locator(".keymap-row", { hasText: "重命名" }).locator("kbd", { hasText: isMac ? "⇧F6" : "Shift+F6" }).waitFor();
    assert.deepEqual(await modal.locator(".settings nav button span").allInnerTexts(), ["快捷键"]);
    await modal.locator(".settings-search input").fill("没有这样的设置");
    await modal.locator(".settings-page", { hasText: "没有相关的设置" }).waitFor();
  });

  await check("keeps the settings for the next time", async () => {
    await page.keyboard.press("Escape");
    await saved({ fontSize: 16, wrap: true, whitespace: false });
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Order.java");
    await styled("fontSize", "16px");
    await styled("whiteSpace", "pre-wrap");
  });

  await check("goes back to how it was", async () => {
    await open();
    await section("编辑器");
    await modal.locator(".settings-restore").click();
    await styled("fontSize", "13px");
    await styled("whiteSpace", "pre");
    assert.ok(await modal.locator(".settings-restore").isDisabled());
    await saved({ fontSize: 13, wrap: false, whitespace: false });
  });
}
