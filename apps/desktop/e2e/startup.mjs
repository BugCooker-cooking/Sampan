// Compare two release builds against identical, freshly copied local projects.
// Start the clock at web navigation, not when the browser or host is spawned.
// SAMPAN_BUILD and --baseline each refer to a directory with sampan-server + dist.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({ options: {
  panels: { type: "boolean" }, baseline: { type: "string" }, runs: { type: "string", default: "10" },
  classes: { type: "string", default: "250" },
} });
const count = Number(values.runs), classes = Number(values.classes);
assert(Number.isInteger(count) && count >= 1 && count <= 100);
assert(Number.isInteger(classes) && classes >= 0 && classes <= 10000);

// Measure the first visible content, not just creation of an empty container.
// Use fresh tabs but the same project and viewport in both versions. Older
// versions may lack a tool or use different attributes to mark a panel.
const panels = [
  ["servicesMs", "服务", "[data-part=services] header"],
  ["runMs", "运行", "[data-part=run] .panel-header"],
  ["activityMs", "改动跟踪", ".panel.activity"],
  ["databaseMs", "数据库", "[data-part=database] > *"],
  ["mavenMs", "Maven", "[data-part=maven] > *"],
  ["springMs", "Spring", ".spring-work"],
  ["settingsMs", "插件", ".settings-page"],
];

async function firstOpen(page) {
  return page.evaluate(async (panels) => {
    const times = {};
    const painted = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    for (const [metric, name, selector] of panels) {
      const button = Array.from(document.querySelectorAll(".strip button")).find((el) => el.ariaLabel?.startsWith(name));
      if (!button) continue;
      const start = performance.now();
      await new Promise((resolve) => {
        const observer = new MutationObserver(() => {
          if (!document.querySelector(selector)) return;
          times[metric] = performance.now() - start;
          clearTimeout(timeout);
          observer.disconnect();
          resolve();
        });
        const timeout = setTimeout(() => { observer.disconnect(); resolve(); }, 3000);
        observer.observe(document, { childList: true, subtree: true });
        button.click();
      });
      // Keep one tool's layout and rendering out of the next sample.
      await painted();
      if (button.ariaPressed === "true") button.click();
      await painted();
    }
    return times;
  }, panels);
}

async function measure(launch) {
  const app = await launch();
  try {
    const { page } = app;
    page.setDefaultTimeout(15000);
    for (let n = 0; n < classes; n++) {
      writeFileSync(join(app.folder, "app/src/main/java/shop/app/Model" + n + ".java"),
        "package shop.app; public class Model" + n + " { private int n; public int getValue(){return this.n;} }");
    }
    // Record the first DOM commit that exposes a fully loaded project. A
    // polling loop would add up to a frame to every sample.
    await page.addInitScript(() => {
      const observer = new MutationObserver(() => {
        if (document.querySelector(".status-bar .counts")) {
          performance.mark("project-ready");
          observer.disconnect();
        }
      });
      observer.observe(document, { subtree: true, childList: true });
    });
    const methods = new Set();
    page.on("request", (r) => {
      if (r.method() === "POST" && r.url().endsWith("/api/call")) methods.add(r.postDataJSON().method);
    });
    await app.open();
    await page.waitForFunction(() => performance.getEntriesByName("project-ready").length > 0);
    // Paint timing entries can arrive after this DOM commit.
    await page.waitForTimeout(500);
    const metrics = await page.evaluate(() => {
      const resources = performance.getEntriesByType("resource").filter((r) => /\.js$/.test(r.name));
      return {
        paintMs: performance.getEntriesByName("first-contentful-paint")[0]?.startTime,
        readyMs: performance.getEntriesByName("project-ready")[0].startTime,
        jsBytes: resources.reduce((sum, r) => sum + r.decodedBodySize, 0),
        scripts: resources.map((r) => r.name.split("/").at(-1)),
      };
    });
    assert.equal([...methods].some((name) => /^(spring\.|refactor\.|history\.|database\.connect|run\.start|activity\.impact)/.test(name)), false);
    const hostMiB = process.platform === "win32" ? undefined :
      Number(execFileSync("ps", ["-o", "rss=", "-p", String(app.server.pid)], { encoding: "utf8" })) / 1024;
    const interactions = values.panels ? await firstOpen(page) : {};
    assert.deepEqual(app.errors, []);
    return { ...metrics, hostMiB, ...interactions };
  } finally { await app.close(); }
}

const builds = [["current", (await import("./driver.mjs")).launch]];
if (values.baseline) {
  process.env.SAMPAN_BUILD = values.baseline;
  builds.push(["baseline", (await import("./driver.mjs?baseline")).launch]);
}
const results = {};
for (let i = 0; i <= count; i++) {
  // Warm up once, then alternate order to distribute load and filesystem effects.
  for (const [name, launch] of builds) {
    const sample = await measure(launch);
    console.log(name, i, JSON.stringify(sample));
    if (i) (results[name] ??= []).push(sample);
  }
  builds.reverse();
}
for (const [name, samples] of Object.entries(results)) {
  console.log(name, samples.length, "fresh opens after warm-up");
  for (const metric of ["paintMs", "readyMs", "jsBytes", "hostMiB", ...panels.map(([name]) => name)]) {
    const sorted = samples.map((s) => s[metric]).filter(Number.isFinite).sort((a, b) => a - b);
    if (sorted.length === 0) continue;
    const middle = Math.floor(sorted.length / 2);
    const median = (sorted[middle] + sorted[Math.floor((sorted.length - 1) / 2)]) / 2;
    console.log(metric, "median", +median.toFixed(2), "p90", +sorted[Math.ceil(sorted.length * 0.9) - 1].toFixed(2));
  }
}
