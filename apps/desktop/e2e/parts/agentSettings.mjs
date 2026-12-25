// Configure a local, inert test program. Opening the settings must never
// execute it. No installed CLI, account, or remote model is needed.
import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

async function preset(edit) {
  const { default: assert } = await import("node:assert/strict");
  const { readFileSync, realpathSync, renameSync, writeFileSync } = await import("node:fs");
  const { SAMPAN_AGENT_URL: base, SAMPAN_MCP_URL: url, SAMPAN_AGENT_TOKEN: token } = process.env;
  const [flag, config, ...options] = process.argv.slice(2);
  assert.equal(realpathSync(process.env.PWD), realpathSync(process.cwd()));
  assert.ok(!config.includes(token));
  const name = flag === "-c" ? "codex" : "claude";
  const mode = options.length ? "edit" : "inherit";
  if (mode === "edit") assert.deepEqual(options, name === "codex" ? ["--sandbox", "workspace-write"] : ["--permission-mode", "default"]);
  if (name === "codex") {
    assert.equal(config, 'mcp_servers.sampan={url="' + url + '",bearer_token_env_var="SAMPAN_AGENT_TOKEN"}');
  } else {
    assert.equal(flag, "--mcp-config");
    const configOf = JSON.parse(config).mcpServers.sampan;
    assert.equal(configOf.url, url);
    assert.equal(configOf.headers.Authorization, "Bearer ${SAMPAN_AGENT_TOKEN}");
  }
  const response = await fetch(base + "/progress", {
    method: "POST", headers: { Authorization: "Bearer " + token, "Content-Type": "application/json" },
    body: JSON.stringify({ message: name + " " + mode + " test", step: 1, total: 1 }),
  });
  assert.ok(response.ok);
  // An existing file replaced atomically, as many editors and CLIs save it.
  const { path, before, after } = edit ?? { path: name + ".txt", before: "before\n", after: name + " " + mode + "\n" };
  assert.equal(readFileSync(path, "utf8"), before);
  writeFileSync(path + ".tmp", after);
  renameSync(path + ".tmp", path);
  // An interactive agent stays around until its terminal has attached.
  // activity.mjs covers a tool that exits immediately after the edit.
  await new Promise((done) => process.stdin.once("data", done));
  process.stdin.pause();
}

export default async function agentSettings({ app, page, check, file, openFile }) {
  const tool = page.locator(".tool-strip [aria-label=改动跟踪]");
  const panel = page.locator(".activity");
  const settings = () => page.locator(".tool-strip [aria-label=插件]").click();
  const toggle = (name) => page.locator(".settings-check", { hasText: name }).locator("input");
  const save = (method) => page.waitForResponse((r) => r.url().endsWith("/api/call") && r.request().postDataJSON().method === method && r.ok());
  const launch = async (name, mode) => {
    await Promise.all([save("terminal.resize"), panel.locator("[data-launch=" + name + "]").click()]);
    await panel.getByText(name + " " + mode + " test").waitFor();
    await page.locator(".console .xterm-helper-textarea").last().press("Enter");
    await panel.getByText("跟踪已结束").waitFor();
  };
  const script = join(app.tmp, "test agent.mjs");
  const command = process.platform === "win32" ? join(app.tmp, "test agent.cmd") : script;
  const setPath = async (name, path) => {
    const field = page.getByRole("textbox", { name, exact: true });
    await field.fill(path);
    await Promise.all([save("settings.agents"), field.press("Enter")]);
  };
  const program = (edit = null) => writeFileSync(script,
    "#!/usr/bin/env node\nawait (" + preset.toString() + ")(" + JSON.stringify(edit) + ");", { mode: 0o755 });
  program();
  const path = "app/src/main/java/shop/app/CliDemo.java";
  const before = "package shop.app;\r\npublic class CliDemo {}\r\n";
  writeFileSync(file(path), before);
  if (process.platform === "win32") writeFileSync(command, '@echo off\r\nnode "%~dp0test agent.mjs" %*\r\n');
  await check("checks paths without executing anything and never launches a project program", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await tool.click();
    await panel.getByRole("button", { name: "Agent 命令行设置" }).click();
    const local = file("untrusted");
    writeFileSync(local, "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    // Let React commit the optimistic edit before the server sees it. A
    // lookup racing ahead of the save would keep reporting the old path.
    const holdSave = async (route) => {
      if (route.request().postDataJSON().method === "settings.agents") {
        await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
      }
      await route.continue();
    };
    await page.route("**/api/call", holdSave);
    try {
      await setPath("Codex", local);
      await page.locator(".settings .hint", { hasText: "找不到可执行文件" }).first().waitFor();
    } finally {
      await page.unroute("**/api/call", holdSave);
    }
    await page.keyboard.press("Escape");
    await panel.locator("[data-launch=codex]", { hasText: "未找到命令" }).click();
    await setPath("Codex", command);
    await Promise.all([save("settings.agents"), page.getByRole("button", {name:"恢复自动查找"}).click()]);
    assert.equal(await page.getByRole("textbox", {name:"Codex",exact:true}).inputValue(), "");
    await setPath("Codex", command);
    await setPath("Claude Code", command);
    await Promise.all([save("settings.agents"), toggle("开始跟踪时自动跟随").click()]);
    assert.equal(await toggle("开始跟踪时自动跟随").isChecked(), false);
    assert.equal(existsSync(file("codex.txt")), false);
    assert.equal(existsSync(file("claude.txt")), false);
    await page.keyboard.press("Escape");
    await page.waitForFunction((path) => document.querySelector("[data-launch=codex]")?.title === "指定路径 · 不跟随 PATH · " + path, command);
  });
  for (const [name, mode] of [["codex", "edit"], ["claude", "edit"], ["codex", "inherit"], ["claude", "inherit"]]) {
    await check("passes the MCP configuration and " + mode + " options to " + name + " in the project directory", async () => {
      const choice = panel.getByRole("radio", { name: mode === "edit" ? "编辑项目" : "沿用 CLI 设置" });
      if (name === "codex" && mode === "inherit") await choice.click();
      assert.equal(await choice.getAttribute("aria-checked"), "true");
      writeFileSync(file(name + ".txt"), "before\n");
      await launch(name, mode);
      await panel.getByText(name + ".txt").waitFor();
      assert.equal(readFileSync(file(name + ".txt"), "utf8"), name + " " + mode + "\n");
      assert.equal(await panel.locator(".activity-review").count(), 1);
      assert.equal(await page.locator(".tab").count(), 0);
      await panel.locator(".activity-review").click();
      await page.locator(".diff .cm-changedLine", { hasText: name + " " + mode }).waitFor();
      await panel.locator(".activity-restart button").click();
      await panel.locator("[data-launch=shell]").waitFor();
    });
  }
  await check("disabling tracking revokes the bridge without closing the user's terminal", async () => {
    await panel.locator("[data-launch=shell]").click();
    await panel.locator(".activity-resume").waitFor();
    const terminal = page.locator(".console .xterm-helper-textarea").last();
    await terminal.focus();
    await settings();
    await toggle("改动跟踪").click();
    await tool.waitFor({ state: "detached" });
    await panel.waitFor({ state: "detached" });
    await page.keyboard.press("Escape");
    writeFileSync(join(app.tmp, "revoked.mjs"), "try { await fetch(process.env.SAMPAN_MCP_URL); } catch { console.log('bridge-revoked'); }");
    await terminal.focus();
    await page.keyboard.type("node ../revoked.mjs\n");
    await page.locator(".console", { hasText: "bridge-revoked" }).waitFor();
    await settings();
    await toggle("改动跟踪").click();
    await tool.waitFor({ state: "attached" });
    await page.keyboard.press("Escape");
    await tool.click();
    await panel.locator("[data-launch=watch]").waitFor();
    assert.equal(await page.locator(".tab").count(), 0);
  });
  await check("runs a main added to the active file by the CLI and removes it after review undo", async () => {
    const after = before.replace("{}", '{\r\n  public static void main(String[] args) { System.out.println("CLI main"); }\r\n}');
    program({ path, before, after });
    await openFile("CliDemo.java");
    const chooser = page.locator(".run-box .chooser");
    const idle = () => chooser.getByText("选择运行配置").waitFor();
    await idle();
    await panel.getByRole("radio", { name: "编辑项目" }).click();
    await launch("codex", "edit");
    await chooser.getByText("CliDemo", { exact: true }).waitFor();
    assert.equal(readFileSync(file(path), "utf8"), after);
    await page.locator(".run-box .run-button").first().click();
    await page.locator(".console", { hasText: "CLI main" }).waitFor();
    await panel.locator(".activity-review", { hasText: "CliDemo.java" }).click();
    await page.locator(".diff .cm-changedLine", { hasText: "CLI main" }).waitFor();
    await idle();
    const undo = "撤销文件改动";
    await page.locator(".review-actions").getByText(undo, { exact: true }).click();
    await page.locator(".modal").getByRole("button", { name: undo, exact: true }).click();
    await panel.locator(".activity-file").waitFor({ state: "hidden" });
    await page.locator(".tabs .tab-title", { hasText: "CliDemo.java" }).first().click();
    await page.locator(".editor .cm-content", { hasText: "public class CliDemo {}" }).waitFor();
    await idle();
    assert.equal(readFileSync(file(path), "utf8"), before);
  });
}
