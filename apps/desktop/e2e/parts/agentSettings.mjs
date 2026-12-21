// Configure a local, inert test program. Opening the settings must never
// execute it. No installed CLI, account, or remote model is needed.
import assert from "node:assert/strict";
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";

async function preset() {
  const { default: assert } = await import("node:assert/strict");
  const { writeFileSync } = await import("node:fs");
  const { SAMPAN_AGENT_URL: base, SAMPAN_MCP_URL: url, SAMPAN_AGENT_TOKEN: token } = process.env;
  const [flag, config] = process.argv.slice(2);
  assert.ok(!config.includes(token));
  const name = flag === "-c" ? "codex" : "claude";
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
    body: JSON.stringify({ message: name + " local test", step: 1, total: 1 }),
  });
  assert.ok(response.ok);
  writeFileSync(name + ".txt", name + " edit\n");
}

export default async function agentSettings({ app, page, check, file }) {
  const tool = page.locator(".tool-strip [aria-label=改动跟踪]");
  const panel = page.locator(".activity");
  const settings = () => page.locator(".tool-strip [aria-label=插件]").click();
  const toggle = (name) => page.locator(".settings-check", { hasText: name }).locator("input");
  const save = (method) => page.waitForResponse((r) => r.url().endsWith("/api/call") && r.request().postDataJSON().method === method && r.ok());
  const script = join(app.tmp, "test agent.mjs");
  const command = process.platform === "win32" ? join(app.tmp, "test agent.cmd") : script;
  const setPath = async (name, path) => {
    const field = page.getByRole("textbox", { name, exact: true });
    await field.fill(path);
    await Promise.all([save("settings.agents"), field.press("Enter")]);
  };
  writeFileSync(script, "#!/usr/bin/env node\nawait (" + preset.toString() + ")();", { mode: 0o755 });
  if (process.platform === "win32") writeFileSync(command, '@echo off\r\nnode "%~dp0test agent.mjs" %*\r\n');
  await check("checks paths without executing anything and never launches a project program", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await tool.click();
    await panel.getByRole("button", { name: "Agent 命令行设置" }).click();
    const local = file("untrusted");
    writeFileSync(local, "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    await setPath("Codex", local);
    await page.locator(".settings .hint", { hasText: "找不到可执行文件" }).first().waitFor();
    await page.keyboard.press("Escape");
    await panel.locator("[data-launch=codex]", { hasText: "未找到命令" }).click();
    await setPath("Codex", command);
    await setPath("Claude Code", command);
    await Promise.all([save("settings.agents"), toggle("开始跟踪时自动跟随").click()]);
    assert.equal(await toggle("开始跟踪时自动跟随").isChecked(), false);
    assert.equal(existsSync(file("codex.txt")), false);
    assert.equal(existsSync(file("claude.txt")), false);
    await page.keyboard.press("Escape");
    await page.waitForFunction((path) => document.querySelector("[data-launch=codex]")?.title === path, command);
  });
  for (const name of ["codex", "claude"]) {
    await check("passes the temporary configuration to " + name + " as a single argument", async () => {
      await panel.locator("[data-launch=" + name + "]").click();
      await panel.getByText(name + " local test").waitFor();
      await panel.getByText("跟踪已结束").waitFor();
      await panel.getByText(name + ".txt").waitFor();
      assert.equal(await page.locator(".tab").count(), 0);
      await panel.locator(".activity-review").click();
      await page.locator(".diff .cm-changedLine", { hasText: name + " edit" }).waitFor();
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
}
