// Hold the first load of a local view while the user carries on working.
// Avoid timing assertions: CI can be slower than a local file read.
import assert from "node:assert/strict";

async function hold(page, chunk, open, whileLoading) {
  const pattern = "**/assets/" + chunk + "-*.js";
  const gate = Promise.withResolvers();
  await page.route(pattern, async (route) => {
    await gate.promise;
    await route.continue();
  }, { times: 1 });
  const requested = page.waitForRequest(pattern);
  const loaded = page.waitForResponse(pattern);
  try {
    await open();
    await requested;
    await whileLoading();
  } finally {
    gate.resolve();
  }
  await (await loaded).finished();
}

export default async function loading({ app, page, isMac, check, openFile }) {
  const editor = page.locator(".editor .cm-content").first();
  // CodeMirror mounts more lines as it measures the viewport. Compare the
  // full document so rendering extra rows cannot look like an edit.
  const documentText = () => editor.evaluate((el) => (el.cmTile ?? el.cmView).view.state.doc.toString());
  const settings = () => page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
  const services = page.locator(".strip [aria-label=服务]");
  await app.open();
  await page.locator(".status-bar .counts").waitFor();
  await openFile("Order.java");
  await check("keeps input out of the editor while opening a dialog and honours an early Escape", async () => {
    await editor.focus();
    const before = await documentText();
    assert.match(before, /public class Order\b/);
    await hold(page, "Settings", settings, async () => {
      await page.keyboard.type("x");
      await page.keyboard.press("Escape");
    });
    await editor.evaluate((el) => {
      if (!el.matches(":focus")) throw new Error("the editor lost focus after Escape");
    });
    assert.equal(await documentText(), before);
    assert.equal(await page.locator(".tab.active .dirty").count(), 0);
    assert.equal(await page.locator(".settings").count(), 0);
    await settings();
    await page.locator(".settings").waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".settings").waitFor({ state: "detached" });
  });
  await check("switches panels during their first load and reuses the requested view", async () => {
    await hold(page, "Services", () => services.click(), async () => {
      await page.locator(".strip [aria-label=运行]").click();
      await page.locator("[data-part=run] .panel-header").waitFor();
    });
    assert.equal(await services.getAttribute("aria-pressed"), "false");
    await services.click();
    await page.locator(".panel.services .link").waitFor();
    await services.click();
  });
  await check("can still edit and use other tools after a local panel fails to load", async () => {
    // Block both modulepreload and a browser retry of the import.
    await page.route("**/assets/Activity-*.js", (route) => route.abort());
    const activity = page.locator(".tool-strip [aria-label=改动跟踪]");
    await activity.click();
    await page.locator("[data-part=activity] [role=alert]", { hasText: "无法加载此窗口" }).waitFor();
    await activity.click();
    await services.click();
    await page.locator(".panel.services").waitFor();
    await editor.focus();
    await page.keyboard.type("x");
    await page.locator(".tab.active .dirty").waitFor();
  });
}
