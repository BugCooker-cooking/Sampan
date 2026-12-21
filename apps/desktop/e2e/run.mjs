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
function tools(app, part, done) {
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
      const start = performance.now();
      await body();
      done.push(title);
      if (values.shots) await page.screenshot({ path: join(values.shots, `${part}-${String(done.length).padStart(2, "0")}.png`) });
      console.log(`✓ ${title} (${Math.round(performance.now() - start)} ms)`);
    },
    lines: () => page.locator(".cm-content").first().innerText(),
    tab: () => page.locator(".tab.active .tab-title").innerText(),
    /** Opens a class or file by its name. */
    async openFile(name) {
      await search(name.replace(/\.\w+$/, ""));
      await page.locator(".picker .row.selected", { hasText: name.replace(/\.java$/, "") }).waitFor();
      await page.keyboard.press("Enter");
      await page.waitForFunction((name) => document.querySelector(".tab.active .tab-title")?.textContent === name, name);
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
for (const part of positionals.length > 0 ? positionals : all) {
  assert.ok(all.includes(part), `there is no part "${part}", only: ${all.join(", ")}`);
  // A part can name the project it works on, which is one in `fixtures`.
  const { default: walk, project } = await import(`./parts/${part}.mjs`);
  console.log(`— ${part}`);
  const done = [];
  const fixture = project && join(import.meta.dirname, "../../../fixtures", project);
  const app = await launch(fixture, { scheme: values.scheme });
  app.page.setDefaultTimeout(15000);
  try {
    await walk(tools(app, part, done));
    assert.deepEqual(app.errors, []);
  } catch (e) {
    if (values.shots) await app.page.screenshot({ path: join(values.shots, `${part}-failed.png`) });
    console.error(`✗ ${part}, after "${done.at(-1) ?? "the start"}":`, e.message, "\npage errors:", app.errors);
    process.exitCode = 1;
  } finally {
    await app.close();
  }
  count += done.length;
}
console.log(`${count} steps passed`);
