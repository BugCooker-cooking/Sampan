// Starts the headless server and a browser. Used by the tests and for screenshots.

import { spawn } from "node:child_process";
import { cpSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "playwright-core";

const repository = resolve(import.meta.dirname, "../../..");
// `SAMPAN_BUILD` names a folder with a copy of the server and of `dist`, so that one can go on building meanwhile.
const copy = process.env.SAMPAN_BUILD;
const binary = join(copy ?? join(repository, "target", process.env.SAMPAN_PROFILE ?? "release"), process.platform === "win32" ? "sampan-server.exe" : "sampan-server");
const web = copy ? join(copy, "dist") : join(repository, "apps/desktop/dist");

/** Copies `project`, opens it, and hands over a page. */
export async function launch(project = join(repository, "fixtures/shop"), { width = 1360, height = 860, scheme = "light", locale = "zh-CN" } = {}) {
  // Native realpath expands Windows short names such as RUNNER~1 just as
  // the host does when opening a project.
  const tmp = realpathSync.native(mkdtempSync(join(tmpdir(), "sampan-e2e-")));
  const folder = join(tmp, project.split(/[\\/]/).pop());

  let server, gone, browser;
  async function close() {
    try {
      await browser?.close();
    } finally {
      // SIGINT force-terminates the Windows server, leaving the JDBC JVM
      // holding the cache directory. First let the host shut down cleanly.
      let fallback;
      if (server?.pid && server.exitCode === null && server.signalCode === null) {
        fallback = setTimeout(() => server.kill("SIGKILL"), 15000);
        if (process.platform === "win32") server.stdin.end();
        else server.kill("SIGINT");
      }
      const status = await gone;
      clearTimeout(fallback);
      rmSync(tmp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
      if (server?.pid && status && status.code !== 0) throw new Error(`test host exited with ${status.signal ?? status.code}`);
    }
  }

  try {
    cpSync(project, folder, { recursive: true, filter: (path) => !/[\\/](target|node_modules|\.git)$/.test(path) });

    // Git must neither see nor change the settings and passwords of whoever runs this.
    const env = { ...process.env, GIT_CONFIG_GLOBAL: join(tmp, "gitconfig"), GIT_CONFIG_NOSYSTEM: "1" };
    server = spawn(binary, ["--web", web, "--data", join(tmp, "sampan"), "--exit-on-stdin-close"], { env, stdio: ["pipe", "pipe", "inherit"] });
    gone = new Promise((done) => server.once("close", (code, signal) => done({ code, signal })));
    const address = await new Promise((done, fail) => {
      server.once("error", fail);
      createInterface({ input: server.stdout }).once("line", done);
      server.once("exit", () => fail(new Error("the server did not start")));
    });
    browser = await chromium.launch({ channel: process.env.SAMPAN_BROWSER ?? "chrome", headless: true });
    const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2, colorScheme: scheme, locale, permissions: ["clipboard-read", "clipboard-write"] });
    const page = await context.newPage();
    const { errors, expected } = watch(page);
    await page.goto(address);
    return {
      page, tmp, folder, errors, address, server, env,
      expectRefusal: (method, path, code) => expected.add(JSON.stringify([method, path, code])),
      open: () => page.goto(`${address}&open=${encodeURIComponent(folder)}`),
      close,
    };
  } catch (error) {
    // The caller cannot close an app it never received.
    await close().catch((cleanupError) => console.error(cleanupError));
    throw error;
  }
}

function watch(page) {
  const errors = [];
  const expected = new Set();
  page.on("pageerror", (e) => errors.push(e.stack ?? String(e)));
  page.on("console", (m) => m.type() === "error" && !m.text().startsWith("Failed to load resource") && errors.push(m.text()));
  page.on("response", async (r) => {
    if (r.status() < 400) return;
    const answer = await r.text().catch(() => "");
    if (expected.size && r.status() === 422 && r.url().endsWith("/api/call") && r.request().method() === "POST") {
      const { method, params } = r.request().postDataJSON();
      if (expected.has(JSON.stringify([method, params?.path, JSON.parse(answer || "{}").code]))) return;
    }
    // A program can run on while somebody still asks about its last stop. Git
    // refuses some things, and then there is a dialog with what can be done.
    // Refactorings say why they cannot be done here, and databases what is wrong.
    const refusals = "gone|git|database|inLibrary|noName|noExpression|noStatement|unclearType|notConstant|noPlace|severalResults|jumpsOut|reassigned|captured|severalObjects|setsFinal";
    if (!new RegExp(`"code":"(${refusals})"`).test(answer)) errors.push(`${r.request().postData() ?? r.url()} → ${r.status()} ${answer}`);
  });
  return { errors, expected };
}
