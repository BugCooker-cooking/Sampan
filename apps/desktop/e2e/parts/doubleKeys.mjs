// Exercise real key events and focus transitions. The build commands stop at
// the RPC boundary, so this suite never invokes Maven or Gradle.
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";

export default async function doubleKeys({ app, page, check, openFile, file, isMac }) {
  const press = (key) => page.keyboard.press(key);
  const twice = async (key) => { await press(key); await press(key); };
  const input = page.locator(".picker-input input");
  const picker = page.locator(".picker");
  const run = async (key = "Control") => {
    await twice(key);
    await picker.getByText("运行任意内容", { exact: true }).waitFor();
    await page.locator(".picker-input input:focus").waitFor();
  };
  const cancel = async () => {
    await press("Escape");
    await picker.waitFor({ state: "detached" });
  };
  const calls = [];
  page.on("request", (r) => {
    if (r.url().endsWith("/api/call") && r.method() === "POST") calls.push(r.postDataJSON());
  });
  const count = (method) => calls.filter((c) => c.method === method).length;
  const starts = () => calls.filter((c) => /^(run\.(start|java|select|maven|gradle)|terminal\.(open|write))$/.test(c.method));
  const builds = [];
  let pendingBuild;
  await page.route("**/api/call", async (route) => {
    const { method, params } = route.request().postDataJSON();
    if (method === "run.configure") builds.push(...params.list.filter((c) => c.kind === "maven" || c.kind === "gradle"));
    if (method === "run.maven" || method === "run.gradle" || (method === "run.start" && builds.some((c) => c.id === params.id))) {
      if (method === "run.start" && pendingBuild) await pendingBuild.promise;
      await route.fulfill({ json: { id: 99999 } });
    } else await route.continue();
  });

  await check("ignores modifier chords, interrupted taps, and IME composition", async () => {
    mkdirSync(file("gradle-qa"));
    writeFileSync(file("gradle-qa/build.gradle"), "plugins { id 'java' }\n");
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await press("Shift+KeyA");
    await press("Shift");
    await press("Control+KeyC");
    await press("Control");
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    await press("Control");
    await page.evaluate(() => document.activeElement.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true })));
    await twice("Shift");
    await twice("Control");
    await page.evaluate(() => document.activeElement.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })));
    await twice("Shift"); // commit and switch back, not a search
    assert.equal(await picker.count(), 0);
    await page.waitForTimeout(350);
    assert.deepEqual(starts(), []);
  });

  await check("switches from search to Run Anything without inheriting its query", async () => {
    await twice("Shift");
    await input.fill("OrderService");
    await picker.locator(".row.selected", { hasText: "OrderService" }).waitFor();
    await run();
    assert.equal(await input.inputValue(), "");
    assert.equal(await picker.getByText("ShopApplication", { exact: true }).count(), 0);
    await picker.getByText("Maven", { exact: true }).waitFor();
    await picker.getByText("Gradle", { exact: true }).waitFor();
    const first = await input.getAttribute("aria-activedescendant");
    await press("Tab");
    assert.notEqual(await input.getAttribute("aria-activedescendant"), first);
    await press("Shift+Tab");
    assert.equal(await input.getAttribute("aria-activedescendant"), first);
    assert.deepEqual(starts(), []);
  });

  await check("labels shell commands separately and never launches on IME or modified Enter", async () => {
    for (const query of ["echo sampan", "mvn test && echo hello", "gradle test | cat"]) {
      await input.fill(query);
      await picker.getByRole("option", { name: /在新终端运行/ }).waitFor();
      await press("Shift+Enter");
      assert.equal(count("terminal.open"), 0);
    }
    await input.fill("mvn");
    await press("Enter");
    assert.equal(await input.inputValue(), "mvn ");
    await picker.locator(".row.selected", { hasText: "mvn test" }).waitFor();
    assert.equal(await picker.getByText("mvn clean package", { exact: true }).count(), 1);
    await input.fill("mvn clean test");
    await input.dispatchEvent("compositionstart");
    await press("Enter");
    await input.dispatchEvent("compositionend");
    await input.dispatchEvent("keydown", { key: "Enter", code: "Enter", keyCode: 229 });
    await input.dispatchEvent("keydown", { key: "Enter", code: "Enter", repeat: true });
    await press("Shift+Enter");
    assert.equal(await input.inputValue(), "mvn clean test");
    assert.deepEqual(starts(), []);
  });

  await check("only sends the selected tool its exact arguments after Enter", async () => {
    for (const [text, method, field] of [
      ['mvn clean test -Dmessage="two words"', "run.maven", "goals"],
      ["gradle :app:check -x test", "run.gradle", "tasks"],
    ]) {
      if (method === "run.gradle") await run();
      await input.fill(text);
      assert.equal(count(method), 0);
      const [req] = await Promise.all([
        page.waitForRequest((r) => r.url().endsWith("/api/call") && r.postDataJSON().method === method),
        press("Enter"),
      ]);
      assert.equal(req.postDataJSON().params[field], text.slice(text.indexOf(" ") + 1));
      assert.equal(count(method), 1);
      await picker.waitFor({ state: "detached" });
    }
    assert.equal(count("terminal.open"), 0);
    assert.equal(count("terminal.write"), 0);
  });

  await check("offers and starts only the current file's main on an explicit selection", async () => {
    await openFile("ShopApplication.java");
    await page.locator(".run-box .chooser", { hasText: "ShopApplication" }).waitFor();
    await run("ControlRight");
    const current = picker.locator(".row.selected", { hasText: "ShopApplication" });
    await current.getByText(/当前文件/).waitFor();
    assert.equal(count("run.start"), 0);
    await press("Enter");
    await page.locator(".console", { hasText: "Paid: 1" }).waitFor();
    assert.equal(count("run.start"), 1);
    await openFile("Order.java");
    await run();
    assert.equal(await picker.getByText("ShopApplication", { exact: true }).count(), 0);
    assert.equal(count("run.targets"), 0);
    await cancel();
  });

  await check("lists saved launch configurations even in a file without main", async () => {
    await page.locator(".run-box .chooser").click();
    await page.locator(".run-box .menu button", { hasText: "编辑配置" }).click();
    const modal = page.locator(".modal");
    await modal.locator(".configs-tools button[aria-label=添加配置]").click();
    await modal.locator(".menu button", { hasText: "Spring Boot" }).click();
    await modal.locator(".form-row", { hasText: "主类" }).locator("input").first().fill("shop.app.ShopApplication");
    await modal.locator(".configs-head input").fill("Keyboard QA");
    await modal.locator("footer button", { hasText: /^保存$/ }).click();
    await modal.waitFor({ state: "detached" });
    await run();
    await input.fill("keyboard");
    await picker.getByText("Keyboard QA", { exact: true }).waitFor();
    assert.equal(count("run.start"), 1);
  });

  await check("keeps global commands out of a terminal and returns focus after either picker", async () => {
    await input.fill("terminal");
    await press("Enter");
    const shell = page.locator(".terminal-panel .xterm-helper-textarea:focus");
    await shell.waitFor({ state: "attached" });
    await twice("Shift");
    await input.waitFor();
    await cancel();
    await shell.waitFor({ state: "attached" });
    await run();
    await cancel();
    await shell.waitFor({ state: "attached" });
    await run();
    await picker.getByText("打开终端", { exact: true }).click();
    await shell.waitFor({ state: "attached" });
    assert.equal(count("terminal.open"), 1);
    const [sent] = await Promise.all([
      page.waitForRequest((r) => r.url().endsWith("/api/call") && r.postDataJSON().method === "terminal.write"
        && r.postDataJSON().params.text.startsWith("\x1b[")),
      press("F8"),
    ]);
    assert.equal(sent.postDataJSON().params.text, "\x1b[19~");
    assert.equal(count("debug.step"), 0);
    await press("Alt+F12");
    await page.locator(".terminal-panel").waitFor({ state: "detached" });
    await page.locator(".editor .cm-content:focus").waitFor();
  });

  await check("runs an explicit system command in a fresh project terminal", async () => {
    await run();
    const text = process.platform === "win32" ? "Write-Output (21 * 2 + 123400)" : "echo $((21 * 2 + 123400))";
    await input.fill(text);
    await picker.locator(".row.selected", { hasText: "在新终端运行" }).waitFor();
    await press("Enter");
    await page.locator(".terminal-panel .console", { hasText: "123442" }).waitFor();
    assert.equal(count("terminal.open"), 2);
    const writes = calls.filter(c => c.method === "terminal.write" && c.params.text === text + "\r");
    assert.equal(writes.length, 1);
    assert.notEqual(writes[0].params.terminal, calls.find(c => c.method === "terminal.write").params.terminal);
    await press("Alt+F12");
    await page.locator(".terminal-panel").waitFor({ state: "detached" });
  });

  const binding = (id) => page.locator('[data-binding="' + id + '"]');
  const keymap = async () => {
    await press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await page.locator(".settings nav button", { hasText: "快捷键" }).click();
  };
  const save = async (button) => {
    await Promise.all([
      page.waitForResponse((r) => r.url().endsWith("/api/call") && r.request().postDataJSON().method === "settings.keymap"),
      button.click(),
    ]);
    await page.locator(".record-key").waitFor({ state: "detached" });
    await press("Escape");
    await page.locator(".settings").waitFor({ state: "detached" });
  };
  const start = binding("runAnything");
  await check("records double Control as a first-class binding and can disable it", async () => {
    await keymap();
    assert.equal(await start.locator("kbd").innerText(), isMac ? "⌃⌃" : "Ctrl Ctrl");
    await start.locator(".key-edit").click();
    await save(start.getByText("移除快捷键"));
    await twice("Control");
    assert.equal(await picker.count(), 0);
  });

  await check("detects a double-Shift conflict and reassigns it without opening either picker while recording", async () => {
    await keymap();
    await start.locator(".key-edit").click();
    await twice("Shift");
    await start.getByText(/已用于.*随处搜索/).waitFor();
    assert.equal(await picker.count(), 0);
    await save(start.locator(".button.primary"));
    assert.equal(await page.locator(".search-box").locator("kbd").allTextContents().then((a) => a.join("")), "");
    await run("Shift");
    await cancel();
  });

  await check("leaves even a rebound Ctrl+R to the shell's reverse search", async () => {
    await keymap();
    await start.locator(".key-edit").click();
    await press("Control+KeyR");
    await save(start.locator(".button.primary"));
    await press("Control+KeyR");
    await picker.getByText("运行任意内容", { exact: true }).waitFor();
    await cancel();
    await press("Alt+F12");
    await page.locator(".terminal-panel .xterm-helper-textarea:focus").waitFor({ state: "attached" });
    await Promise.all([
      page.waitForRequest((r) => r.url().endsWith("/api/call") && r.postDataJSON().method === "terminal.write"
        && r.postDataJSON().params.text === "\x12"),
      press("Control+KeyR"),
    ]);
    assert.equal(await picker.count(), 0);
    await press("Control+KeyC");
    await press("Alt+F12");
    await page.locator(".terminal-panel").waitFor({ state: "detached" });
  });

  await check("restores both defaults after a custom binding", async () => {
    await keymap();
    await page.locator(".reset-keys").click();
    await binding("search").locator("kbd").waitFor();
    assert.equal(await binding("search").locator("kbd").innerText(), isMac ? "⇧⇧" : "Shift Shift");
    await press("Escape");
    await page.locator(".settings").waitFor({ state: "detached" });
    assert.equal(await page.locator(".search-box kbd").innerText(), isMac ? "⇧⇧" : "Shift Shift");
    await twice("Shift");
    await picker.getByText("全部", { exact: true }).waitFor();
    await cancel();
    await run();
    await cancel();
  });

  await check("keeps a named build ahead of the identical project command and runs only the selected row", async () => {
    await page.locator(".run-box .chooser").click();
    await page.locator(".run-box .menu button", { hasText: "编辑配置" }).click();
    const modal = page.locator(".modal");
    const add = async (kind) => {
      await modal.locator(".configs-tools button[aria-label=添加配置]").click();
      await modal.locator(".menu button", { hasText: kind }).click();
    };
    await add("Maven");
    await modal.locator('input[placeholder="clean install"]').fill("test");
    await modal.locator(".form-row", { hasText: "模块" }).locator("select").selectOption("core");
    await modal.locator(".configs-fields textarea").fill("KEYBOARD_QA=core");
    await add("Gradle");
    await modal.locator('input[placeholder="build"]').waitFor();
    await modal.locator("footer button", { hasText: /^保存$/ }).click();
    await modal.waitFor({ state: "detached" });
    assert.equal(builds.length, 2);
    const byKind = (kind) => builds.find((config) => config.kind === kind);
    assert.equal(byKind("maven").module, "core");
    assert.equal(byKind("maven").env.KEYBOARD_QA, "core");

    const confirm = async () => {
      const [request] = await Promise.all([
        page.waitForRequest((r) => r.url().endsWith("/api/call") && ["run.start", "run.maven", "run.gradle"].includes(r.postDataJSON().method)),
        press("Enter"),
      ]);
      await picker.waitFor({ state: "detached" });
      return request.postDataJSON();
    };
    for (const [kind, name, detail, field] of [
      ["maven", "mvn test", "Maven · core", "goals"],
      ["gradle", "gradle build", "Gradle · 整个项目", "tasks"],
    ]) {
      const saved = byKind(kind);
      assert.equal(saved.name, name);
      const before = starts().length;
      await run();
      await input.fill(name);
      const rows = picker.getByRole("option");
      await rows.nth(1).waitFor();
      assert.equal(await rows.count(), 2);
      assert.deepEqual(await rows.locator(".name").allTextContents(), [name, name]);
      assert.equal(await rows.first().locator(".detail").innerText(), detail);
      assert.equal(await rows.first().getAttribute("aria-selected"), "true");
      assert.equal(starts().length, before);
      if (kind === "maven") pendingBuild = Promise.withResolvers();
      const config = await confirm();
      assert.equal(config.method, "run.start");
      assert.equal(config.params.id, saved.id);
      assert.equal(starts().length, before + 1);

      // Deliver the previous run after the next picker has taken focus.
      try { await run(); }
      finally { pendingBuild?.resolve(); }
      if (pendingBuild) {
        pendingBuild = undefined;
        await page.locator('[data-part="run"] .console .xterm').waitFor();
        await page.locator(".picker-input input:focus").waitFor();
      }
      await input.fill(name);
      await press("Tab");
      assert.equal(await rows.last().getAttribute("aria-selected"), "true");
      assert.match(await rows.last().locator(".detail").innerText(), /^整个项目 · /);
      assert.equal(starts().length, before + 1);
      const command = await confirm();
      assert.equal(command.method, "run." + kind);
      assert.equal(command.params.module, null);
      assert.equal(command.params[field], saved.command);
      assert.equal(starts().length, before + 2);
    }
  });
}
