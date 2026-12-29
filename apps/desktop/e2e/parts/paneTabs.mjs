import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";

export default async function paneTabs({ app, page, check, file, isMac, mod, openFile }) {
  const path = file("core/src/main/java/shop/core/Order.java");
  const panes = page.locator(".editor-pane");
  const a = panes.first(), b = panes.last();
  const content = pane => pane.locator(".cm-content");
  const tab = (pane, name) => pane.locator(".tab", { hasText: name });
  const titles = pane => pane.locator(".tab-title").allTextContents();
  const marker = (pane, text) => content(pane).getByText(text, { exact: true });
  const insert = async (pane, text) => {
    await content(pane).click();
    await page.keyboard.press(mod + "+a");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.insertText(text + "\n");
  };
  await check("two tab bars can show the same document with text cursors", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Order.java");
    await page.getByRole("button", { name: "同一文件并排打开" }).click();
    await page.locator(".secondary .cm-line").first().waitFor();
    assert.equal(await page.locator(".editor [role=tablist]").count(), 2);
    for (const pane of [a, b]) {
      assert.deepEqual(await titles(pane), ["Order.java"]);
      assert.equal(await content(pane).locator(".cm-line").first().evaluate(el => getComputedStyle(el).cursor), "text");
      assert.equal(await content(pane).locator(".cm-line span").first().evaluate(el => getComputedStyle(el).cursor), "text");
    }
  });
  await check("typing, undo, save and external changes synchronize once across both panes", async () => {
    await insert(a, "// first");
    await marker(b, "// first").waitFor();
    await insert(b, "// second");
    await marker(a, "// second").waitFor();
    await page.keyboard.press(mod + "+z");
    await marker(a, "// second").waitFor({state:"detached"});
    await marker(b, "// first").waitFor();
    await insert(b, "// saved");
    await Promise.all([page.waitForResponse(r => r.url().endsWith("/api/call") && r.request().postDataJSON().method === "fs.write"), page.keyboard.press(mod + "+s")]);
    const saved = readFileSync(path, "utf8");
    assert.match(saved, /^\/\/ saved\r?\n\/\/ first/);
    writeFileSync(path, saved.replace("// saved", "// outside"));
    for (const pane of [a,b]) await marker(pane, "// outside").waitFor();
  });
  await check("each group opens new files locally and accepts tabs dragged from the other group", async () => {
    await openFile("ShopApplication.java");
    await content(a).click();
    await openFile("OrderService.java");
    assert.deepEqual(await titles(a), ["Order.java", "OrderService.java"]);
    assert.deepEqual(await titles(b), ["Order.java", "ShopApplication.java"]);
    await tab(a, "OrderService.java").dragTo(tab(b, "Order.java"), {targetPosition:{x:5, y:12}});
    assert.deepEqual(await titles(a), ["Order.java"]);
    assert.deepEqual(await titles(b), ["OrderService.java", "Order.java", "ShopApplication.java"]);
    await page.getByRole("button", {name:"向下分屏"}).click();
    // Drop on the visible surface: scrolling the whole virtual document into
    // view before the drag would itself change the saved scroll position.
    await tab(b, "ShopApplication.java").dragTo(a.locator(".editor-box"));
    await marker(b, "// outside").waitFor();
    assert.deepEqual(await titles(a), ["Order.java", "ShopApplication.java"]);
    assert.deepEqual(await titles(b), ["OrderService.java", "Order.java"]);
  });
  await check("stacked tab order persists, closing a duplicate leaves its peer intact", async () => {
    await page.reload();
    await page.locator(".editor-panes.stacked").waitFor();
    assert.deepEqual(await titles(a), ["Order.java", "ShopApplication.java"]);
    assert.deepEqual(await titles(b), ["OrderService.java", "Order.java"]);
    await tab(b, "Order.java").click();
    await marker(b, "// outside").waitFor();
    await tab(a, "Order.java").hover();
    await tab(a, "Order.java").locator("button").click();
    assert.deepEqual(await titles(a), ["ShopApplication.java"]);
    await marker(b, "// outside").waitFor();
    await page.getByRole("button", {name:"取消分屏"}).click();
    assert.equal(await panes.count(), 1);
    assert.equal(await page.locator(".editor .tab").count(), 3);
    await content(a).getByText("// outside", {exact:true}).waitFor();
  });
  await check("a parked tab keeps its own selection when the other pane edits the same file", async () => {
    await page.getByRole("button", {name:"同一文件上下打开"}).click();
    await page.locator(".editor-panes.stacked").waitFor();
    await marker(a, "// first").click();
    await page.keyboard.press("End");
    await tab(a, "ShopApplication.java").click();
    await insert(b, "// before");
    await tab(a, "Order.java").click();
    await marker(a, "// before").waitFor();
    await a.locator(".cm-focused").waitFor();
    await page.keyboard.insertText(" kept");
    for (const pane of [a,b]) await marker(pane, "// first kept").waitFor();
    await tab(b, "Order.java").locator("button").click();
    await page.locator(".secondary").waitFor({ state:"detached" });
    await marker(a, "// first kept").waitFor();
    await page.keyboard.press(mod + "+s");
  });
  await check("reopening a shared file restores a different reading position in each editor", async () => {
    await page.getByRole("button", {name:"同一文件并排打开"}).click();
    await marker(a, "// first kept").click();
    await marker(b, "// before").click();
    await page.reload();
    await a.locator(".cm-activeLine", { hasText: "// first kept" }).waitFor();
    await b.locator(".cm-activeLine", { hasText: "// before" }).waitFor();
    await page.getByRole("button", {name:"取消分屏"}).click();
    await a.locator(".cm-activeLine", { hasText: "// before" }).waitFor();
  });
  await check("dragging with a key held copies a tab, reordering stays local, and moving the last tab merges groups", async () => {
    await page.getByRole("button", {name:"同一文件并排打开"}).click();
    // Control and a click are a right click on a Mac, which drags nothing.
    const copy = isMac ? "Alt" : "Control";
    await page.keyboard.down(copy);
    try {
      await tab(a, "OrderService.java").dragTo(b.locator(".editor-box"));
    } finally { await page.keyboard.up(copy); }
    assert.equal((await titles(a)).length, 3);
    assert.deepEqual(await titles(b), ["Order.java", "OrderService.java"]);
    await tab(b, "OrderService.java").dragTo(tab(b, "Order.java"), {targetPosition: {x:5,y:12}});
    assert.deepEqual(await titles(b), ["OrderService.java", "Order.java"]);
    await tab(b, "OrderService.java").locator("button").click();
    await tab(b, "Order.java").dragTo(a.locator(".editor-box"));
    await page.locator(".secondary").waitFor({state:"detached"});
    assert.equal(await page.locator(".editor .tab").count(), 3);
    await marker(a, "// first kept").waitFor();
  });
  await check("at minimum width the two tab bars scroll independently", async () => {
    await page.getByRole("button", {name:"同一文件并排打开"}).click();
    await openFile("OrderServiceImpl.java");
    await page.setViewportSize({ width: 820, height: 520 });
    const left = a.locator(".tabs"), right = b.locator(".tabs");
    await a.locator(".tabs[data-more-left]").waitFor();
    await b.locator(".tabs[data-more-left]").waitFor();
    const offset = await right.evaluate(el => el.scrollLeft);
    await left.hover();
    await page.mouse.wheel(0, -await left.evaluate(el => el.scrollWidth * devicePixelRatio));
    await a.locator(".tabs[data-more-right]:not([data-more-left])").waitFor();
    assert.equal(await right.evaluate(el => el.scrollLeft), offset);
    assert.equal(await b.locator(".tab.active .tab-title").innerText(), "OrderServiceImpl.java");
  });
}
