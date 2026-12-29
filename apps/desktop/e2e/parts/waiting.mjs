// What one sees and hears of an agent at work. A small program plays the agent:
// it redraws one line while it is busy, as the real ones do, and then stands still.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const order = "core/src/main/java/shop/core/Order.java";

async function agent(order) {
  const { readFileSync, writeFileSync } = await import("node:fs");
  const say = (text) => process.stdout.write(text + "\r\n");
  // Pasted text arrives as a whole and is only sent with Enter.
  process.stdout.write("\x1b[?2004h");
  process.stdin.setRawMode(true);
  const work = async (message, seconds) => {
    say("asked: " + message);
    for (let i = 0; i < seconds * 5; i++) {
      process.stdout.write("\r* Thinking " + i);
      if (i === 30) writeFileSync(order, readFileSync(order, "utf8").replace("state = State.PAID;", "state = State.PAID; // agent"));
      await new Promise((done) => setTimeout(done, 200));
    }
    say("\r* Done            ");
    if (draft) say("not sent yet: " + draft);
  };
  let draft = "";
  process.stdin.on("data", (data) => {
    draft += String(data).replace(/\x1b\[(200|201)~/g, "").replace(/\x1b\[[IO]/g, "");
    if (!draft.endsWith("\r")) return;
    const message = draft.slice(0, -1);
    draft = "";
    if (message === "bye") process.exit();
    void work(message, 9);
  });
  const from = process.argv.indexOf("--");
  if (from > 0) await work(process.argv[from + 1], 22);
}

export default async function waiting({ app, page, check, file, openFile }) {
  const isWindows = process.platform === "win32";
  const script = join(app.tmp, "agent.mjs");
  const command = isWindows ? join(app.tmp, "agent.cmd") : script;
  writeFileSync(script, `#!/usr/bin/env node\nawait (${agent.toString()})(${JSON.stringify(order)});`, { mode: 0o755 });
  if (isWindows) writeFileSync(command, '@echo off\r\nnode "%~dp0agent.mjs" %*\r\n');

  const chip = page.locator(".status-bar .agent-chip");
  const card = page.locator(".agent-card");
  const line = page.locator(".activity .agent-line");
  const pause = page.locator(".modal", { has: page.locator(".breath") });
  const terminal = page.locator(".terminal-panel .console");
  const field = page.locator(".terminal-panel .xterm-helper-textarea").last();
  const composer = page.locator(".composer textarea");

  await check("greets on the first page of a project, next to the ways into the code", async () => {
    await app.open();
    await composer.waitFor();
    assert.ok((await page.locator(".start h1").innerText()).length > 0);
    assert.equal(await page.locator(".start-actions button").count(), 4);
    assert.equal(await chip.count(), 0);
    // Nothing that is only needed later has been loaded yet.
    const loaded = await page.evaluate(() => performance.getEntriesByType("resource").map((r) => new URL(r.name).pathname));
    assert.deepEqual(loaded.filter((path) => /\/(Break|AgentCard|Updates|bell|xterm)-.*\.(js|css)$/.test(path)), []);
  });

  await check("starts an agent with one line, exactly as it was written", async () => {
    await page.locator(".tool-strip [aria-label=插件]").click();
    const path = page.getByRole("textbox", { name: "Claude Code", exact: true });
    await path.fill(command);
    await Promise.all([page.waitForResponse((r) => r.url().endsWith("/api/call") && r.request().postDataJSON().method === "settings.agents" && r.ok()), path.press("Enter")]);
    await page.keyboard.press("Escape");
    await page.locator(".settings").waitFor({ state: "detached" });
    const message = 'pay() "已付款" & $HOME %PATH%; 一次';
    await composer.fill(message);
    await composer.press("Enter");
    await field.waitFor({ state: "attached" });
    // A shell stands between Sampan and the shims of npm on Windows. The line is kept instead of being changed by it.
    if (isWindows) {
      assert.equal(await line.locator("textarea").inputValue(), message);
      await line.locator("textarea").fill("");
      await field.focus();
      await page.keyboard.type("begin\r");
      await terminal.getByText("asked: begin").waitFor();
    } else await terminal.getByText(`asked: ${message}`).waitFor();
  });

  await check("the status bar and the panel show how long it has been at work, and what changed", async () => {
    await page.locator(".agent-chip[data-state=busy]", { hasText: "Agent 工作中" }).waitFor();
    await page.locator(".agent-line[data-state=busy] .agent-clock", { hasText: "1 个文件有变化" }).waitFor();
    assert.match(await chip.locator("b").innerText(), /^0:\d\d$/);
    assert.match(readFileSync(file(order), "utf8"), /agent/);
    assert.ok((await line.locator(".agent-words").innerText()).length > 0);
  });

  await check("the next message waits on a note, and is put at the prompt without being sent", async () => {
    await chip.click();
    await card.locator("textarea").fill("再补一个测试");
    await card.getByRole("button", { name: "放进终端" }).click();
    assert.equal(await card.locator("textarea").inputValue(), "");
    await page.waitForFunction(() => document.activeElement?.classList.contains("xterm-helper-textarea"));
  });

  await check("a break has a breath to follow, and says when the agent has stopped", async () => {
    if (!await card.count()) await chip.click();
    await card.getByRole("button", { name: "歇会儿" }).click();
    await pause.locator(".breath[data-phase=out]").waitFor();
    assert.equal(await card.count(), 0);
    await pause.locator(".done", { hasText: "Agent 停下了，改了 1 个文件" }).waitFor({ timeout: 40000 });
    await page.keyboard.press("Escape");
    await pause.waitFor({ state: "detached" });
    await terminal.getByText("not sent yet: 再补一个测试").waitFor();
    await page.locator(".agent-line[data-state=done]", { hasText: "已停下" }).waitFor();
  });

  await check("offers its card when the user is elsewhere, counts the day and leads to the review", async () => {
    await field.focus();
    await page.keyboard.press("Enter");
    await terminal.getByText("asked: 再补一个测试").waitFor();
    if (await card.count()) await card.getByRole("button", { name: "收起" }).click();
    await openFile("Order.java");
    await page.locator(".activity .tools").getByRole("button", { name: "收起" }).click();
    await page.locator(".agent-chip[data-state=busy]").waitFor();
    await card.waitFor({ timeout: 30000 });
    // It comes by itself, so it must not take the keyboard from the editor.
    assert.ok(await page.evaluate(() => !document.activeElement.closest(".agent-card")));
    await card.getByText(/^今天跑了 2 轮，共 1 分钟，改了 \d 个文件$/).waitFor();
    await card.getByRole("button", { name: "看改动" }).click();
    await page.locator(".diff .cm-changedLine", { hasText: "agent" }).waitFor();
    await card.waitFor({ state: "detached" });
  });

  await check("does without words, and without any of it, for whoever wants it quiet", async () => {
    const option = (name) => page.locator(".settings-check", { hasText: name }).locator("input");
    const saved = () => page.waitForResponse((r) => r.url().endsWith("/api/call") && r.request().postDataJSON().method === "settings.waiting" && r.ok());
    await page.locator(".title-bar").getByRole("button", { name: "设置" }).click();
    await page.locator(".settings nav button", { hasText: "Agent 状态" }).click();
    await Promise.all([saved(), option("等待时说两句").click()]);
    await Promise.all([saved(), option("显示 Agent 的工作状态").click()]);
    await option("等待时说两句").waitFor({ state: "detached" });
    await page.keyboard.press("Escape");
    await field.focus();
    await page.keyboard.type("once more\r");
    await terminal.getByText("asked: once more").waitFor();
    await terminal.getByText(/Thinking (3[5-9]|4\d)/).waitFor({ timeout: 15000 });
    assert.equal(await page.locator(".agent-chip, .agent-line, .agent-card").count(), 0);
  });
}
