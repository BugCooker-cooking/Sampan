// A real shell and local MCP client. No installed assistant or account is needed.
import assert from "node:assert/strict";
import { copyFileSync, readFileSync, realpathSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const order = "core/src/main/java/shop/core/Order.java";

async function client() {
  const { default: assert } = await import("node:assert/strict");
  const { readFileSync, writeFileSync } = await import("node:fs");
  const { SAMPAN_MCP_URL: url, SAMPAN_AGENT_URL: base, SAMPAN_AGENT_TOKEN: token } = process.env;
  assert.equal(url, base + "/mcp");
  const post = (target, value, headers) => fetch(target, {
    method: "POST", body: JSON.stringify(value),
    headers: { "Content-Type": "application/json", Authorization: "Bearer " + token, ...headers },
  });
  const mcp = async (method, params) => {
    const answer = await post(url, { jsonrpc: "2.0", id: 1, method, params });
    return (await answer.json()).result;
  };
  const tool = (name, args) => mcp("tools/call", { name, arguments: args });
  const context = async () => JSON.parse((await tool("get_context", {})).content[0].text).location;
  const path = "core/src/main/java/shop/core/Order.java";
  switch (process.argv[2]) {
    case "keys": {
      process.stdin.setRawMode(true);
      let keys = "";
      console.log("waiting-for-control-keys");
      for await (const data of process.stdin) {
        keys += data;
        if (keys.length >= 2) break;
      }
      process.stdin.setRawMode(false);
      assert.equal(keys, "\x12\x04");
      console.log("received-control-keys");
      break;
    }
    case "connect": {
      assert.equal((await post(base + "/open", { path }, { Authorization: "Bearer invalid" })).status, 403);
      assert.equal((await post(base + "/open", { path }, { Origin: "https://example.org" })).status, 403);
      assert.equal((await post(base + "/open", { path: ".git/config" })).status, 422);
      assert.equal((await post(base + "/progress", { message: "invalid", step: 3, total: 1 })).status, 422);
      assert.equal((await post(base + "/progress", { message: "x".repeat(33000) })).status, 413);
      assert.equal((await post(base + "/api/call", { method: "project.status" })).status, 404);
      const info = await mcp("initialize", { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "test", version: "1" } });
      assert.equal(info.serverInfo.name, "sampan");
      assert.match(info.instructions, /your own editing tools/);
      assert.equal((await post(url, { jsonrpc: "2.0", method: "notifications/initialized" })).status, 202);
      assert.deepEqual((await mcp("tools/list")).tools.map((t) => t.name), ["open_file", "report_progress", "get_context"]);
      assert.equal(await context(), null);
      assert.equal((await tool("open_file", { path: "../agent.mjs" })).isError, true);
      const missing = await tool("open_file", { path: "new-file.java" });
      assert.equal(missing.isError, true);
      assert.match(missing.content[0].text, /existing project text file/);
      assert.equal((await tool("open_file", { path, line: 20, column: 8 })).isError, false);
      assert.equal((await tool("report_progress", { message: "检查订单状态", step: 1, total: 3 })).isError, false);
      break;
    }
    case "edit": {
      const text = readFileSync(path, "utf8");
      writeFileSync(path, text.replace("state = State.PAID;", "if (state != State.NEW) {\n            throw new IllegalStateException(\"Order is already paid\");\n        }\n        state = State.PAID;"));
      const response = await post(base + "/progress", { message: "避免重复支付", step: 2, total: 3 });
      assert.ok(response.ok);
      break;
    }
    case "context": {
      assert.deepEqual(await context(), { path, startLine: 20, endLine: 20 });
      await tool("report_progress", { message: "已检查所选位置", step: 3, total: 3 });
      break;
    }
    case "disconnected": {
      await assert.rejects(post(base + "/open", { path }));
      console.log("session-revoked");
      break;
    }
    case "link": {
      console.log("订单 " + path + ":46:10");
      break;
    }
    case "finish": {
      writeFileSync("last.md", "Saved just before exit.\n");
      break;
    }
  }
}

export default async function activity({ app, page, check, file, tab }) {
  const panel = page.locator(".activity");
  const term = page.locator(".console .xterm-helper-textarea").last();
  const run = async (option) => {
    await term.focus();
    await page.keyboard.type("node ../agent.mjs " + option + "\n");
  };
  const row = (name) => panel.locator(".activity-file", { hasText: name });
  const focusStays = async () => assert.ok(await term.evaluate((e) => e === document.activeElement));
  const path = file(order);
  const controller = file("core/src/main/java/shop/core/Orders.java");
  const source = [
    "package shop.core;", "", "@RestController", "@RequestMapping(\"/api\")",
    "class Orders {", "    @GetMapping(\"/items\")", "    int count() { return 1; }", "}", "",
  ].join("\n");
  writeFileSync(controller, source);
  writeFileSync(path, readFileSync(path, "utf8").replace("An order with its items.", "Local changes before the session."));
  writeFileSync(join(app.tmp, "agent.mjs"), "await (" + client.toString() + ")();");
  copyFileSync(join(import.meta.dirname, "../../../../scripts/sampan-agent.mjs"), join(app.tmp, "sampan-agent.mjs"));
  await check("offers Codex, Claude Code, an integrated shell and standalone tracking", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await panel.locator("[data-launch=shell]").waitFor();
    assert.equal(await panel.locator("[data-launch]").count(), 4);
  });
  await check("the connected tool opens the requested file and column without taking focus", async () => {
    await panel.locator("[data-launch=shell]").click();
    await term.waitFor({ state: "attached" });
    assert.equal(await term.evaluate((el) => getComputedStyle(el).opacity), "0");
    await run("connect");
    await panel.getByText("检查订单状态").waitFor();
    await page.locator(".status-bar .place", { hasText: "20:8" }).waitFor();
    assert.equal(await tab(), "Order.java");
    await focusStays();
  });
  await check("sends Ctrl+R and Ctrl+D to the focused CLI even when they are IDE shortcuts", async () => {
    await run("keys");
    await page.locator(".console", { hasText: "waiting-for-control-keys" }).waitFor();
    await page.keyboard.press("Control+KeyR");
    await page.keyboard.press("Control+KeyD");
    await page.locator(".console", { hasText: "received-control-keys" }).waitFor();
    await focusStays();
  });
  await check("supports ordinary CLI hooks through the standalone helper", async () => {
    await page.keyboard.type("node ../sampan-agent.mjs progress checking-order 1 3\n");
    await panel.getByText("checking-order").waitFor();
    await page.keyboard.type("node ../sampan-agent.mjs open pom.xml 2 1\n");
    await panel.getByText("pom.xml:2:1").waitFor();
    await page.locator(".tab.active .tab-title", { hasText: "pom.xml" }).waitFor();
    await page.keyboard.type("node ../sampan-agent.mjs open " + order + " 20 8\n");
    await page.locator(".status-bar .place", { hasText: "20:8" }).waitFor();
    assert.equal(await page.locator(".tab").count(), 1);
    await focusStays();
  });
  await check("offers a reusable prompt without a project path or session credentials", async () => {
    await panel.getByRole("button", { name: "查看 Agent 协作提示词" }).click();
    const preview = page.locator(".modal .whole-text");
    await preview.waitFor();
    const text = await preview.innerText();
    for (const name of ["get_context", "open_file", "report_progress"]) assert.ok(text.includes(name));
    assert.ok(!text.includes(app.folder));
    assert.doesNotMatch(text, /127\.0\.0\.1|TOKEN|[a-f0-9]{64}/);
    await page.keyboard.press("Escape");
    await term.focus();
  });
  await check("shows the workspace and permission guidance for a manually launched CLI", async () => {
    await panel.getByText("CLI 无法写入文件？").click();
    const help = panel.locator(".activity-write-help");
    await help.getByText(/跟踪不会更改 CLI 权限/).waitFor();
    assert.equal(realpathSync(await help.locator("code").innerText()), realpathSync(app.folder));
    assert.doesNotMatch(await help.innerText(), /127\.0\.0\.1|TOKEN|[a-f0-9]{64}/);
  });
  await check("follows external edits with a read-only session diff and keeps the terminal active", async () => {
    await run("edit");
    await page.locator(".diff.snapshot .cm-changedLine", { hasText: "IllegalStateException" }).waitFor();
    await page.locator(".review-symbols button", { hasText: "Order.pay()" }).waitFor();
    await page.locator(".status-bar .place", { hasText: "47:1" }).waitFor();
    await panel.getByText("避免重复支付").waitFor();
    await row("Order.java").getByText("+3").waitFor();
    assert.equal(await page.locator(".diff .take-over").count(), 0);
    await focusStays();
    await panel.getByText("CLI 无法写入文件？").click();
    await panel.locator(".activity-write-help:not([open])").waitFor();
    await page.getByRole("button", { name: "定位当前文件" }).click();
    await page.locator(".tree .current", { hasText: "Order.java" }).waitFor();
    await term.focus();
    await page.mouse.move(0, 0);
  });
  await check("tracks new and deleted files without piling up preview tabs", async () => {
    writeFileSync(file("policy.md"), "Allow payment only once.\n");
    await row("policy.md").waitFor();
    await page.locator(".diff .cm-changedLine", { hasText: "Allow payment" }).waitFor();
    assert.equal(await page.locator(".tab.preview").count(), 1);
    await row("Order.java").locator("button[aria-label=标为已审阅]").click();
    await row("Order.java").locator(".active").waitFor();
    unlinkSync(file("policy.md"));
    await row("policy.md").waitFor({ state: "detached" });
    writeFileSync(path, readFileSync(path, "utf8").replace("Order is already paid", "Order is not new"));
    await row("Order.java").locator("button[aria-label=标为已审阅]").waitFor();
    await page.locator(".diff .cm-changedLine", { hasText: "Order is not new" }).waitFor();
  });
  await check("lets the user pause and explicitly share only the current file location", async () => {
    await panel.locator(".activity-location").click();
    await page.locator(".status-bar .place", { hasText: "20:8" }).waitFor();
    await panel.locator(".activity-share .link").click();
    await panel.locator(".activity-shared", { hasText: "Order.java:20" }).waitFor();
    await run("context");
    await panel.getByText("已检查所选位置").waitFor();
    await page.keyboard.type("node ../sampan-agent.mjs context\n");
    await page.locator(".console", { hasText: '"startLine":20' }).waitFor();
    await panel.locator(".activity-shared button").click();
    await panel.locator(".activity-shared").waitFor({ state: "detached" });
    writeFileSync(file("notes.md"), "No duplicate payments.\n");
    await row("notes.md").waitFor();
    assert.equal(await tab(), "Order.java");
    await panel.locator(".activity-resume").click();
    await page.locator(".diff .cm-changedLine", { hasText: "No duplicate payments" }).waitFor();
  });
  await check("freezes the review on stop and revokes access while the shell stays open", async () => {
    await panel.locator("button[aria-label^=结束跟踪]").click();
    await panel.getByText("跟踪已结束").waitFor();
    await run("disconnected");
    await page.locator(".console", { hasText: "session-revoked" }).waitFor();
    unlinkSync(file("notes.md"));
    await row("Order.java").locator(".activity-review").click();
    await page.locator(".diff .cm-changedLine", { hasText: "Order is not new" }).waitFor();
    await page.getByRole("radio", { name: "并排" }).click();
    await page.locator(".diff-box.split").waitFor();
    await page.locator(".review-symbols button", { hasText: "Order.pay()" }).click();
    await page.locator(".status-bar .place", { hasText: "47:1" }).waitFor();
    await page.getByRole("radio", { name: "合并" }).click();
  });
  await check("finds Java callers from a changed declaration in the review", async () => {
    await page.getByRole("button", { name: "查找 Order.pay() 的使用处" }).click();
    await page.locator(".bottom .row.match", { hasText: "order.pay()" }).waitFor();
    await page.locator(".activity-agent button[aria-label=显示关联终端]").click();
    await row("notes.md").locator(".activity-review").click();
    await page.locator(".diff .cm-changedLine", { hasText: "No duplicate payments" }).waitFor();
  });
  await check("starts tracking an existing terminal without launching another process", async () => {
    await panel.locator(".activity-restart button").click();
    await page.locator(".diff.snapshot").waitFor({ state: "detached" });
    await page.locator(".terminal-agent").click();
    await page.getByRole("menuitem", { name: "仅跟踪改动" }).click();
    await panel.getByText("跟踪中").waitFor();
    unlinkSync(file("core/src/main/java/shop/core/OrderService.java"));
    await panel.locator(".mark-deleted").waitFor();
    await page.locator(".diff-sides", { hasText: "已删除" }).waitFor();
    assert.equal(await page.locator(".bottom .subtab").count(), 1);
  });
  await check("identifies changed Spring mappings and navigates to the handler", async () => {
    writeFileSync(controller, source.replace("/items", "/orders"));
    await page.locator(".review-route.mark-deleted", { hasText: "/api/items" }).waitFor();
    await page.getByRole("button", { name: "新增 · GET /api/orders · Orders.count" }).click();
    await page.locator(".status-bar .place", { hasText: "7:1" }).waitFor();
    writeFileSync(controller, source.replace("return 1;", "return 2;"));
    await page.getByRole("button", { name: "查看最新差异" }).click();
    await page.getByRole("button", { name: "修改 · GET /api/items · Orders.count" }).waitFor();
    assert.equal(await page.locator(".review-route").count(), 1);
  });
  await check("links a file and column in plain terminal output, including after wide characters", async () => {
    await run("link");
    const line = page.locator(".console .xterm-rows > div", { hasText: "Order.java:46:10" }).last();
    await line.waitFor();
    // xterm's screen receives the pointer on top of the rendered text.
    const bounds = await line.boundingBox();
    await page.mouse.move(bounds.x + 152, bounds.y + bounds.height / 2);
    await page.locator(".console .xterm-cursor-pointer").waitFor();
    await page.mouse.down();
    await page.mouse.up();
    await page.locator(".status-bar .place", { hasText: "46:10" }).waitFor();
    assert.equal(await tab(), "Order.java");
    await page.locator(".editor .cm-content:focus").waitFor();
  });
  await check("keeps the last terminal output and nonzero exit code readable", async () => {
    await term.focus();
    await page.keyboard.type("exit 7\n");
    await page.locator(".bottom .run-status", { hasText: "退出码 7" }).waitFor();
    await page.locator(".console", { hasText: "Order.java:46:10" }).waitFor();
    await panel.getByText("跟踪中").waitFor();
  });
  await check("shows the final edit even when the connected terminal exits immediately", async () => {
    await panel.locator("button[aria-label^=结束跟踪]").click();
    await panel.locator(".activity-restart button").click();
    await panel.locator("[data-launch=shell]").click();
    await panel.getByText("跟踪中").waitFor();
    await page.locator(".bottom .subtab").nth(1).waitFor();
    await term.focus();
    await page.keyboard.type("node ../agent.mjs finish\nexit 0\n");
    await panel.getByText("跟踪已结束").waitFor();
    await page.locator(".diff .cm-changedLine", { hasText: "Saved just before exit." }).waitFor();
    await page.locator(".bottom .run-status", { hasText: "退出码 0" }).waitFor();
    await page.locator(".bottom .subtab.active button").click();
    await page.locator(".bottom .run-status", { hasText: "退出码 7" }).waitFor();
  });
}
