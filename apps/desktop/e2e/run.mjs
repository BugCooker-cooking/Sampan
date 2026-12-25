// Walks through a day's work in a real browser, against the real host.
// `pnpm e2e [part ...] [--shots <folder>]`. The parts are the files in `parts`,
// each starts with a fresh copy of its project, `fixtures/shop` unless it names
// another. With `--shots` there are pictures of every step.

import assert from "node:assert/strict";
import { mkdirSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { launch } from "./driver.mjs";

const { values, positionals } = parseArgs({ allowPositionals: true, options: { shots: { type: "string" }, scheme: { type: "string", default: "light" } } });
if (values.shots) mkdirSync(values.shots, { recursive: true });
const all = readdirSync(join(import.meta.dirname, "parts")).map((name) => name.replace(".mjs", "")).sort();
const isMac = process.platform === "darwin";
const mod = isMac ? "Meta" : "Control";

/** What every part needs to find its way around. */
function tools(app, part, progress) {
  const { page, folder } = app;
  const search = async (query) => {
    await page.keyboard.press("Shift");
    await page.keyboard.press("Shift");
    await page.locator(".picker-input input").fill(query);
  };
  return {
    app, page, isMac, mod, search,
    file: (...path) => join(folder, ...path),
    async check(title, body) {
      progress.step = title;
      const start = performance.now();
      await body();
      if (values.shots) await page.screenshot({ path: join(values.shots, `${part}-${String(progress.count + 1).padStart(2, "0")}.png`) });
      progress.count++;
      progress.last = title;
      progress.step = null;
      console.log(`✓ ${title} (${Math.round(performance.now() - start)} ms)`);
    },
    lines: () => page.locator(".cm-content").first().innerText(),
    tab: () => page.locator(".pane-tabs:not(.inactive) .tab.active .tab-title").innerText(),
    /** Opens a class or file by its name. */
    async openFile(name) {
      // The search tests exercise double Shift. Opening a fixture should
      // not depend on two browser round trips fitting the gesture interval.
      await page.locator(".title-bar .search-box").click();
      await page.locator(".picker-input input").fill(name.replace(/\.\w+$/, ""));
      await page.locator(".picker .row.selected", { hasText: name.replace(/\.java$/, "") }).waitFor();
      await page.keyboard.press("Enter");
      await page.waitForFunction((name) => document.querySelector(".pane-tabs:not(.inactive) .tab.active .tab-title")?.textContent === name, name);
    },
    /** Takes the first suggestion, after the moment a person needs to read it. */
    async acceptFirst() {
      await page.waitForTimeout(150);
      await page.keyboard.press("Enter");
    },
    /** Puts the cursor behind some text in the editor. */
    async placeAfter(text) {
      await page.locator(".editor .cm-content").press(`${mod}+f`);
      const field = page.locator(".cm-search input[name=search]");
      await field.fill("");
      await field.pressSequentially(text);
      await page.keyboard.press("Enter");
      await page.keyboard.press("Escape");
      await page.keyboard.press("ArrowRight");
    },
  };
}

let count = 0;
let failures = 0;
for (const part of positionals.length > 0 ? positionals : all) {
  assert.ok(all.includes(part), `there is no part "${part}", only: ${all.join(", ")}`);
  // A part can name the project it works on, which is one in `fixtures`.
  const { default: walk, project } = await import(`./parts/${part}.mjs`);
  console.log(`— ${part}`);
  const progress = { step: null, last: "the start", count: 0 };
  const fixture = project && join(import.meta.dirname, "../../../fixtures", project);
  const app = await launch(fixture, { scheme: values.scheme });
  app.page.setDefaultTimeout(15000);
  try {
    await walk(tools(app, part, progress));
    assert.deepEqual(app.errors, []);
  } catch (e) {
    if (values.shots) await app.page.screenshot({ path: join(values.shots, `${part}-failed.png`) });
    failures++;
    const where = progress.step ? `in "${progress.step}"` : `after "${progress.last}"`;
    console.error(`✗ ${part}, ${where}:`, e.stack ?? e, "\npage errors:", app.errors);
    process.exitCode = 1;
  } finally {
    await app.close();
  }
  count += progress.count;
}
console.log(`${count} steps passed${failures ? `, failed parts: ${failures}` : ""}`);
