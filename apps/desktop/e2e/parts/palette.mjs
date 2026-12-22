import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";

export default async function palette({ app, page, check, openFile, isMac }) {
  const open = async () => {
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await page.locator(".scheme").waitFor();
  };
  const mode = async (name) => {
    await page.locator(".theme-picture." + name).click();
    await page.locator('.theme-choice[aria-checked="true"] .theme-picture.' + name).waitFor();
  };
  const scheme = async (name) => {
    await page.locator(`[data-scheme="${name}"]`).click();
    await page.locator(`[data-scheme="${name}"][aria-pressed=true]`).waitFor();
  };
  const value = async (name, value) => {
    await page.waitForFunction(([n, v]) => getComputedStyle(document.documentElement).getPropertyValue(n).trim() === v, [name, value]);
  };
  const colour = async (role, colour) => {
    await page.locator(".scheme-line select").selectOption(role);
    await page.locator(".scheme-hex").fill(colour);
  };
  const saved = async (select, expected) => {
    const read = () => select(JSON.parse(readFileSync(join(app.tmp, "sampan", "data", "settings.json"), "utf8")));
    for (let i = 0; i < 60 && read() !== expected; i++) await page.waitForTimeout(50);
    assert.equal(read(), expected);
  };
  const persisted = (mode, key, colour) => saved((s) => s.palettes?.[mode]?.current?.[key], colour);

  await check("changes the editor, gutters, terminal preview and accent from one palette", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Order.java");
    await open();
    await mode("light");
    await scheme("pine");
    await value("--accent", "#147350");
    const colours = await page.evaluate(() => [".editor-box .cm-editor", ".editor-box .cm-gutters", ".settings-preview .cm-editor", ".scheme-terminal"]
      .map((s) => getComputedStyle(document.querySelector(s)).backgroundColor));
    assert.deepEqual(colours, Array(4).fill("rgb(248, 252, 248)"));
  });

  await check("rejects a partial hex value and edits a role without resetting the others", async () => {
    await page.locator(".scheme-edit").click();
    await colour("keyword", "#fed");
    await page.locator(".scheme-invalid").waitFor();
    await value("--code-keyword", "#814192");
    await colour("keyword", "7B328F");
    await value("--code-keyword", "#7b328f");
    await colour("terminal", "#e2efea");
    await value("--terminal-background", "#e2efea");
    await persisted("light", "terminal", "#e2efea");
    await value("--accent", "#147350");
    assert.equal(await page.locator(".scheme-terminal").evaluate((e) => getComputedStyle(e).backgroundColor), "rgb(226, 239, 234)");
  });

  await check("uses a legible restore control and cursor even if the accent matches the background", async () => {
    await colour("accent", "#ffffff");
    await value("--accent-fill", "#ffffff");
    await persisted("light", "accent", "#ffffff");
    await colour("terminal", "#ffffff");
    await value("--terminal-background", "#ffffff");
    const ink = await page.evaluate(() => [".scheme-default", ".scheme-terminal span", ".scheme-edit"]
      .map((s) => getComputedStyle(document.querySelector(s)).color));
    for (const c of ink) assert.notEqual(c, "rgb(255, 255, 255)");
    await colour("accent", "#147350");
    await colour("terminal", "#e2efea");
    await value("--accent", "#147350");
    await value("--terminal-background", "#e2efea");
  });

  await check("preserves custom colours across preset changes and separates day and night", async () => {
    await scheme("dusk");
    await scheme("custom");
    await value("--code-keyword", "#7b328f");
    await mode("dark");
    await scheme("lagoon");
    await value("--accent", "#5ed5e6");
    await persisted("dark", "accent", "#5ed5e6");
    await value("--terminal-background", "");
    await page.locator(".scheme-edit").click();
    await colour("keyword", "#10202f");
    await page.locator(".scheme-contrast.low").waitFor();
    await page.locator(".scheme-reset").click();
    await value("--code-keyword", "#c69bff");
    await scheme("lagoon");
  });

  await check("restores a saved palette after reload and follows the OS without stale overrides", async () => {
    await page.emulateMedia({ colorScheme: "light" });
    await mode("system");
    await value("--code-keyword", "#7b328f");
    await saved((s) => s.theme, "system");
    await page.reload();
    await page.locator(".status-bar").waitFor();
    await value("--terminal-background", "#e2efea");
    await open();
    await page.emulateMedia({ colorScheme: "dark" });
    await value("--accent", "#5ed5e6");
    await value("--terminal-background", "");
    await page.emulateMedia({ colorScheme: "light" });
    await value("--code-keyword", "#7b328f");
    await page.setViewportSize({ width: 820, height: 520 });
    await page.locator(".scheme-edit").click();
    await page.locator(".scheme-line select").selectOption("keyword");
    assert.ok(await page.locator(".settings-page").evaluate((box) => box.scrollWidth <= box.clientWidth));
  });

  await check("restores the stock colours, retains the custom slot and leaves the font alone", async () => {
    await page.locator(".scheme-default").click();
    await value("--accent", "#135fbe");
    await value("--terminal-background", "");
    await value("--code-background", "");
    await value("--code-keyword", "#8f3ebb");
    await page.locator('[data-scheme=custom]').waitFor();
    await page.keyboard.press("Escape");
    await page.locator(".settings").waitFor({ state: "detached" });
    assert.equal(await page.locator(".editor-box .cm-content").first().evaluate((el) => getComputedStyle(el).fontSize), "13px");
  });

  await check("preserves the final choice through a delayed theme save and closing settings", async () => {
    await open();
    let release;
    const held = new Promise((done) => { release = done; });
    const writes = [];
    const delay = async (route) => {
      const request = route.request();
      const rpc = request.method() === "POST" && request.postDataJSON();
      if (rpc.method === "settings.appearance") {
        writes.push(rpc.params.theme);
        if (writes.length === 1) await held;
      }
      await route.continue();
    };
    await page.route("**/api/call", delay);
    try {
      await mode("dark");
      await mode("system");
      await mode("light");
      await scheme("custom");
      await page.keyboard.press("Escape");
      await page.locator(".settings").waitFor({ state: "detached" });
      await value("--code-keyword", "#7b328f");
      await persisted("light", "keyword", "#7b328f");
      release();
      await saved((s) => s.theme, "light");
      assert.deepEqual(writes, ["dark", "light"]);
    } finally {
      release();
      await page.unroute("**/api/call", delay);
    }
    await page.emulateMedia({ colorScheme: "dark" });
    await page.reload();
    await page.locator(".status-bar").waitFor();
    await value("--code-keyword", "#7b328f");
  });
}
