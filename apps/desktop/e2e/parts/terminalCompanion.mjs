import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";

export default async function terminalCompanion({ app, page, check, openFile, file, tab, isMac }) {
  const toggle = () => page.keyboard.press("Alt+Shift+F12");
  const input = page.locator(".terminal-panel .xterm-helper-textarea:focus");
  const picker = page.locator(".picker-input input:focus");
  const twice = async key => { await page.keyboard.press(key); await page.keyboard.press(key); };
  const stillExpanded = async () => {
    assert.equal(await page.locator(".sc-terminal .console").isVisible(), true);
    assert.equal(await page.locator(".main").isVisible(), false);
  };
  await check("can assign a companion shortcut and use it from a running agent shell", async () => {
    await app.open();
    await page.locator(".status-bar .counts").waitFor();
    await openFile("Order.java");
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await page.locator(".settings nav button", { hasText: "快捷键" }).click();
    const row = page.locator('[data-binding="terminalCompanion"]');
    await row.locator(".key-edit").click();
    await toggle();
    await row.locator(".button.primary").click();
    await row.locator("kbd", { hasText: "F12" }).waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await page.locator(".activity [data-launch=shell]").click();
    await input.waitFor({ state: "attached" });
    await toggle();
    await page.locator(".sc-terminal .console").waitFor();
    await input.waitFor({ state: "attached" });
  });
  await check("keeps the expanded shell mounted under Search Everywhere", async () => {
    await twice("Shift");
    await picker.waitFor();
    await stillExpanded();
  });
  await check("switches pickers and returns keyboard input to the same companion on Escape", async () => {
    await twice("Control");
    await page.locator(".picker", { hasText: "运行任意内容" }).waitFor();
    await picker.fill("mvn ");
    await page.locator(".picker .row", { hasText: "mvn clean package" }).waitFor();
    await stillExpanded();
    await page.keyboard.press("Escape");
    await page.locator(".picker").waitFor({ state: "detached" });
    await input.waitFor({ state: "attached" });
    await stillExpanded();
  });
  await check("dismisses Find Action and Settings without losing the terminal or project panel", async () => {
    await page.keyboard.press(isMac ? "Meta+Shift+a" : "Control+Shift+a");
    await picker.waitFor();
    await page.locator(".overlay").click({ position: { x: 12, y: 16 } });
    await input.waitFor({ state: "attached" });
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await page.locator(".settings").waitFor();
    await stillExpanded();
    await page.keyboard.press("Escape");
    await input.waitFor({ state: "attached" });
    await stillExpanded();
  });
  await check("tracks shell changes without replacing the hidden editor or taking focus", async () => {
    writeFileSync(file("core/src/main/java/shop/core/Parcel.java"), "package shop.core; class Parcel {}\n");
    await page.locator(".sc-file", { hasText: "Parcel.java" }).waitFor();
    await page.keyboard.type("echo companion-kept-focus");
    await page.keyboard.press("Enter");
    await page.locator(".sc-terminal .console", { hasText: "companion-kept-focus" }).waitFor();
    await toggle();
    await page.locator(".companion").waitFor({ state: "detached" });
    await page.locator(".activity", { hasText: "Parcel.java" }).waitFor();
    assert.equal(await tab(), "Order.java");
    assert.equal(await page.locator(".diff.snapshot").count(), 0);
  });
  await check("runs a command in a new companion tab without writing into the agent", async () => {
    await toggle();
    await page.locator(".sc-terminal .console").waitFor();
    await twice("Control");
    await picker.fill("echo companion-command");
    await page.keyboard.press("Enter");
    await page.locator(".sc-terminal .console", { hasText: "companion-command" }).waitFor();
    await stillExpanded();
    assert.equal(await page.locator(".sc-terminal .subtab").count(), 2);
    await page.locator(".sc-terminal .subtab.active button").click();
    await page.locator(".sc-terminal .console", { hasText: "companion-kept-focus" }).waitFor();
    await input.waitFor({ state: "attached" });
  });
  await check("reveals the editor only after committing to a search hit", async () => {
    await twice("Shift");
    await picker.fill("Parcel");
    await page.locator(".picker .row.selected", { hasText: "Parcel" }).waitFor();
    await stillExpanded();
    await page.keyboard.press("Enter");
    await page.locator(".companion").waitFor({ state: "detached" });
    await page.locator(".tab.active .tab-title", { hasText: "Parcel.java" }).waitFor();
    await page.locator(".editor-box .cm-content:focus").waitFor();
  });
}
