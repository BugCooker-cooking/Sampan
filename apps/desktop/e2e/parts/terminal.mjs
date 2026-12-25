import assert from "node:assert/strict";

export default async function terminal({ app, page, check, openFile, isMac }) {
  const panel = page.locator(".terminal-panel");
  const shell = panel.locator(".xterm-helper-textarea:focus");
  const bar = panel.locator(".terminal-find");
  const field = bar.locator("input");
  const status = bar.locator('[role="status"]');
  const command = (name) => panel.locator(`button[aria-label^="${name}"]`);
  const press = (key) => page.keyboard.press(key);
  const rpc = (r) => r.url().endsWith("/api/call") && r.method() === "POST" ? r.postDataJSON() : {};
  const writes = [];
  let opens = 0;
  page.on("request", (request) => {
    const { method, params } = rpc(request);
    if (method === "terminal.open") opens++;
    if (method === "terminal.write") writes.push(params);
  });

  await check("shares a pending shell and gives focus to Alt+F12 once", async () => {
    await page.addInitScript(() => {
      let value = "";
      Object.defineProperty(navigator, "clipboard", { value: {
        writeText: async (text) => { value = text; }, readText: async () => value,
      } });
    });
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Order.java");
    let release;
    const held = new Promise((done) => { release = done; });
    await page.route("**/api/call", async (route) => {
      if (rpc(route.request()).method === "terminal.open") await held;
      await route.continue();
    });
    await press("Alt+F12");
    await press("Alt+F12");
    release();
    await shell.waitFor({ state: "attached" });
    assert.equal(opens, 1);
    await page.unroute("**/api/call");
  });

  await check("searches live output without forwarding the query or navigation keys", async () => {
    await page.keyboard.type("echo Sampan-Log-42 Sampan-Log-42");
    await press("Enter");
    await panel.locator(".console", { hasText: "Sampan-Log-42" }).waitFor();
    await press(isMac ? "Meta+f" : "Control+Shift+f");
    await field.waitFor();
    await field.fill("sampan-log-42");
    await status.filter({ hasText: /[2-9] \/ [2-9]/ }).waitFor();
    const count = (await status.textContent()).split(" / ")[1];
    const before = writes.length;
    await press("Enter");
    assert.equal(await status.textContent(), "1 / " + count);
    await press("Shift+Enter");
    assert.equal(await status.textContent(), count + " / " + count);
    await command("区分大小写").click();
    await status.filter({ hasText: "无匹配" }).waitFor();
    assert.equal(writes.length, before);
    await field.fill("Sampan-Log-42");
    await status.filter({ hasText: /[2-9] \/ [2-9]/ }).waitFor();
  });

  await check("copies only the selected hit and pastes through xterm into the active session", async () => {
    const context = async (label) => {
      await panel.locator(".console-box").click({ button: "right" });
      await page.locator(".menu button", { hasText: label }).click();
    };
    await context("复制选中内容");
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "Sampan-Log-42");
    await press("Escape");
    await bar.waitFor({ state: "detached" });
    await shell.waitFor({ state: "attached" });
    const [request] = await Promise.all([
      page.waitForRequest((r) => rpc(r).method === "terminal.write" && rpc(r).params.text.includes("Sampan-Log-42")),
      context("粘贴到终端"),
    ]);
    const pasted = rpc(request).params.text;
    assert.ok(!pasted.includes("\r") && !pasted.includes("\n"));
    await press("Control+c");
    await shell.waitFor({ state: "attached" });
  });

  await check("moves between independent sessions, clears one screen and restores the editor", async () => {
    await command("新终端").click();
    await panel.locator(".subtab.active", { hasText: "2" }).waitFor();
    await shell.waitFor({ state: "attached" });
    assert.equal(opens, 2);
    await press("Control+Tab");
    await panel.locator(".subtab.active", { hasText: "1" }).waitFor();
    await panel.locator(".console", { hasText: "Sampan-Log-42" }).waitFor();
    await command("清除终端").click();
    await shell.waitFor({ state: "attached" });
    await panel.locator(".console", { hasText: "Sampan-Log-42" }).waitFor({ state: "hidden" });
    await press("Control+Shift+Tab");
    await panel.locator(".subtab.active", { hasText: "2" }).waitFor();
    await press("Alt+F12");
    await panel.waitFor({ state: "detached" });
    await page.locator(".editor-box .cm-content:focus").waitFor();
    await press("Alt+F12");
    await shell.waitFor({ state: "attached" });
    assert.equal(opens, 2);
  });

  await check("does not steal the editor when a new shell starts late", async () => {
    let release;
    const paused = new Promise((done) => { release = done; });
    const block = async (route) => {
      if (rpc(route.request()).method === "terminal.open") await paused;
      await route.continue();
    };
    await page.route("**/api/call", block);
    try {
      await Promise.all([
        page.waitForRequest((r) => rpc(r).method === "terminal.open"),
        command("新终端").click(),
      ]);
      await page.locator(".editor-box .cm-content").first().click();
      release();
      await panel.locator(".subtab", { hasText: "3" }).waitFor();
    } finally {
      release();
      await page.unroute("**/api/call", block);
    }
    assert.equal(await panel.locator(".subtab.active").innerText(), "2");
    await page.locator(".editor-box .cm-content:focus").waitFor();
    await press("Alt+F12");
    await shell.waitFor({ state: "attached" });
    assert.equal(opens, 3);
  });

  await check("keeps the query across tabs and restores editing when the last shell closes", async () => {
    await press(isMac ? "Meta+f" : "Control+Shift+f");
    await field.fill("late-command");
    await press("Control+Tab");
    await panel.locator(".subtab.active", { hasText: "3" }).waitFor();
    await panel.locator(".terminal-find input:focus").waitFor();
    assert.equal(await field.inputValue(), "late-command");
    const closeActive = () => panel.locator(".subtab.active button").click();
    await closeActive();
    await panel.locator(".subtab.active", { hasText: "2" }).waitFor();
    await panel.locator(".terminal-find input:focus").waitFor();
    await press("Escape");
    await shell.waitFor({ state: "attached" });
    await closeActive();
    await panel.locator(".subtab.active", { hasText: "1" }).waitFor();
    await shell.waitFor({ state: "attached" });
    await closeActive();
    await panel.waitFor({ state: "detached" });
    await page.locator(".editor-box .cm-content:focus").waitFor();
  });

  await check("toggles the terminal tool button even when the button receives focus before click", async () => {
    const button = page.locator('.strip button[aria-label="终端"]');
    await button.click();
    await shell.waitFor({ state: "attached" });
    await button.focus();
    await button.click();
    await panel.waitFor({ state: "detached" });
    await page.locator(".editor-box .cm-content:focus").waitFor();
    await button.click();
    await shell.waitFor({ state: "attached" });
    assert.equal(opens, 4);
  });

  for (const searching of [false, true]) {
    await check("leaves the editor focused if a shell exits" + (searching ? " during a search" : " in the background"), async () => {
      await command("新终端").click();
      await panel.locator(".subtab.active", { hasText: "2" }).waitFor();
      await shell.waitFor({ state: "attached" });
      let release;
      const paused = new Promise((done) => { release = done; });
      const exits = (r) => rpc(r).method === "terminal.write" && rpc(r).params.text.includes("\r");
      const delay = async (route) => {
        if (exits(route.request())) await paused;
        await route.continue();
      };
      await page.route("**/api/call", delay);
      try {
        await page.keyboard.type("exit");
        await Promise.all([page.waitForRequest(exits), press("Enter")]);
        if (searching) {
          await press(isMac ? "Meta+f" : "Control+Shift+f");
          await field.fill("exit");
        }
        await page.locator(".editor-box .cm-content").first().click();
        release();
        await panel.locator(".subtab.active", { hasText: "1" }).waitFor();
        await page.locator(".editor-box .cm-content:focus").waitFor();
        const before = writes.length;
        await press("ArrowRight");
        assert.equal(writes.length, before);
      } finally {
        release();
        await page.unroute("**/api/call", delay);
      }
    });
  }

  await check("passes Ctrl+C to the shell on Windows with an active search highlight", async () => {
    await panel.locator(".subtab.active button").click();
    await panel.waitFor({ state: "detached" });
    if (isMac) {
      await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "Win32" }));
      await page.reload();
      await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    }
    await press("Alt+F12");
    await shell.waitFor({ state: "attached" });
    await page.keyboard.type("echo sampan-interrupt");
    await press("Enter");
    await panel.locator(".console", { hasText: "sampan-interrupt" }).waitFor();
    await press("Control+Shift+f");
    await field.fill("sampan-interrupt");
    await status.filter({ hasText: /[1-9] \/ [1-9]/ }).waitFor();
    await panel.locator(".xterm-helper-textarea").focus();
    await Promise.all([
      page.waitForRequest((r) => rpc(r).method === "terminal.write" && rpc(r).params.text === "\x03"),
      press("Control+c"),
    ]);
    await bar.waitFor();
  });

  await check("never pastes a delayed clipboard response into a different shell", async () => {
    await press("Escape");
    await shell.waitFor({ state: "attached" });
    await command("新终端").click();
    await panel.locator(".subtab.active", { hasText: "2" }).waitFor();
    await shell.waitFor({ state: "attached" });
    await page.evaluate(() => {
      navigator.clipboard.readText = () => new Promise((resolve) => {
        window.finishPaste = () => resolve("do-not-forward");
      });
    });
    await press("Control+Shift+v");
    await page.waitForFunction(() => typeof window.finishPaste === "function");
    await press("Control+Tab");
    await panel.locator(".subtab.active", { hasText: "1" }).waitFor();
    await shell.waitFor({ state: "attached" });
    await page.evaluate(() => window.finishPaste());
    await Promise.all([
      page.waitForRequest((r) => rpc(r).method === "terminal.write" && rpc(r).params.text === "\x03"),
      press("Control+c"),
    ]);
    assert.ok(!writes.some(({ text }) => text.includes("do-not-forward")));
  });

  await check("keeps input working when clipboard access is unavailable", async () => {
    await page.evaluate(() => { navigator.clipboard.readText = undefined; });
    await press("Control+Shift+v");
    await page.locator(".toast", { hasText: "无法访问剪贴板" }).waitFor();
    await shell.waitFor({ state: "attached" });
    await Promise.all([
      page.waitForRequest((r) => rpc(r).method === "terminal.write" && rpc(r).params.text === "\x03"),
      press("Control+c"),
    ]);
  });

  await check("expands the existing terminal next to the project without starting another shell or watch", async () => {
    const before = opens;
    await page.keyboard.type("echo CompanionPTY42");
    await press("Enter");
    await panel.locator(".console", { hasText: "CompanionPTY42" }).waitFor();
    await command("终端伴随模式").click();
    await page.locator('.sc-terminal .xterm-helper-textarea:focus').waitFor({ state: "attached" });
    await page.locator(".sc-browse .name", { hasText: "pom.xml" }).first().waitFor();
    assert.equal(await panel.count(), 1);
    assert.equal(opens, before);
    await panel.locator(".console", { hasText: "CompanionPTY42" }).waitFor();
    await press("Escape");
    await press("Control+Tab");
    await panel.locator(".subtab.active", { hasText: "2" }).waitFor();
    await press("Control+Shift+Tab");
    await panel.locator(".subtab.active", { hasText: "1" }).waitFor();
    await page.locator(".companion nav button").first().click();
    await page.locator(".sc-empty button", { hasText: "仅跟踪改动" }).waitFor();
    await press("Alt+F12");
    await page.locator(".companion").waitFor({ state: "detached" });
    await panel.locator(".console", { hasText: "CompanionPTY42" }).waitFor();
    assert.equal(opens, before);
  });

  await check("can track changes explicitly and use the full-height terminal at the same time", async () => {
    await command("终端伴随模式").click();
    await page.locator(".companion nav button").first().click();
    await page.locator(".sc-empty button").click();
    await page.locator(".sc-project .live").waitFor();
    await page.locator(".sc-terminal .console").waitFor();
    assert.equal(await page.locator(".sc-console .terminal-panel").count(), 0);
  });

  await check("returns to the IDE when the last expanded terminal is closed", async () => {
    await panel.locator(".subtab.active button").click();
    await panel.locator(".subtab.active button").click();
    await panel.waitFor({ state: "detached" });
    await page.locator(".companion").waitFor({ state: "detached" });
    await page.locator(".editor-box .cm-content").first().waitFor();
    await page.locator(".activity .sc-dock").waitFor();
  });
}
