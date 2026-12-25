import assert from "node:assert/strict";

export default async function paneSearch({ app, page, check, openFile, search, isMac }) {
  const panes = page.locator(".editor-pane");
  const a = panes.first(), b = panes.last();
  const position = (pane) => pane.locator(".cm-scroller").evaluate((el) => [el.scrollTop, el.scrollLeft]);
  const tabs = (pane) => pane.locator(".tab-title").allTextContents();
  const focused = (pane, name) => pane.locator(".pane-tabs:not(.inactive) .tab.active .tab-title", { hasText: name }).waitFor();
  const close = async (pane, name) => {
    const tab = pane.locator(".tab", { hasText: name });
    await tab.hover();
    await tab.locator("button").click();
    await tab.waitFor({ state: "detached" });
  };
  const order = "Order.java", shop = "ShopApplication.java";
  await check("Double Shift over the other pane opens a second view without a click", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile(order);
    await openFile(shop);
    await page.locator(".tabs").getByText(shop).click({ button: "right" });
    await page.getByRole("menuitem", { name: "向右分屏" }).click();
    await focused(b, shop);
    await a.locator(".cm-line", { hasText: "private final long id" }).getByText("long", { exact: true }).click();
    const before = await position(a);
    await b.locator(".editor-box").hover();
    await focused(a, order);
    await search("Order:3");
    await page.locator(".picker .row.selected .name", { hasText: /^Order$/ }).waitFor();
    await page.locator(".picker-destination", { hasText: "右侧打开" }).waitFor();
    // Moving the pointer over the picker must not change the destination.
    await page.locator(".picker-input input").hover();
    await page.keyboard.press("Enter");
    await page.locator(".picker").waitFor({ state: "detached" });
    assert.deepEqual(await tabs(a), [order]);
    assert.deepEqual(await tabs(b), [shop, order]);
    await focused(b, order);
    await a.locator(".cm-activeLine", { hasText: "private final long id" }).waitFor();
    await b.locator(".cm-activeLine", { hasText: "import java.math.BigDecimal" }).waitFor();
    await b.locator(".cm-focused").waitFor();
    assert.deepEqual(await position(a), before);
  });
  await check("search reuses a local tab; cancel leaves the previous focus and selection alone", async () => {
    await b.locator(".tab-title", { hasText: shop }).click();
    await a.locator(".editor-box").hover();
    await search("Order");
    await page.keyboard.press("Escape");
    await focused(b, shop);
    await b.locator(".cm-focused").waitFor();
    await a.locator(".cm-activeLine", { hasText: "private final long id" }).waitFor();
    await page.locator(".status-bar").hover();
    await search("Order.java:10");
    await page.getByRole("tab", { name: "文件", exact: true }).click();
    await page.locator(".picker .row .name", { hasText: /^Order\.java$/ }).first().click();
    await b.locator(".cm-activeLine", { hasText: "public enum State" }).waitFor();
    assert.deepEqual(await tabs(b), [shop, order]);
    await a.locator(".cm-activeLine", { hasText: "private final long id" }).waitFor();
  });
  await check("stacked panes honour the original hover target for recent files too", async () => {
    await close(b, order);
    await page.getByRole("button", { name: "向下分屏" }).click();
    await page.locator(".editor-panes.stacked").waitFor();
    await b.locator(".cm-line", { hasText: "Properties settings" }).getByText("new", { exact: true }).click();
    await a.locator(".pane-tabs").hover();
    await search("");
    await page.locator(".picker-destination", { hasText: "上方打开" }).waitFor();
    await page.locator(".picker .row .name", { hasText: /^ShopApplication\.java$/ }).click();
    await focused(a, shop);
    assert.deepEqual(await tabs(a), [order, shop]);
    assert.deepEqual(await tabs(b), [shop]);
    await b.locator(".cm-activeLine", { hasText: "Properties settings" }).waitFor();
    await a.locator(".cm-focused").waitFor();
  });
  await check("when the pointer is outside both editors Double Shift targets the focused group", async () => {
    await close(a, shop);
    await a.locator(".tab-title", { hasText: order }).click();
    await a.locator(".cm-activeLine", { hasText: "private final long id" }).waitFor();
    await page.locator(".status-bar").hover();
    await search("ShopApplication");
    await page.keyboard.press("Enter");
    await focused(a, shop);
    assert.deepEqual(await tabs(a), [order, shop]);
    assert.deepEqual(await tabs(b), [shop]);
  });
  await check("the destination stays visible with all search tabs at minimum width in English", async () => {
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await page.getByRole("radio", { name: "English" }).click();
    await page.keyboard.press("Escape");
    await page.locator(".settings").waitFor({ state: "detached" });
    await page.setViewportSize({ width: 820, height: 520 });
    await b.locator(".editor-box").hover();
    await search(order);
    await page.locator(".picker-destination", { hasText: "Open below" }).waitFor();
    await page.locator(".picker .row.selected .name", { hasText: /^Order\.java$/ }).waitFor();
    assert.ok(await page.locator(".picker-tabs").evaluate((el) => el.scrollWidth <= el.clientWidth));
  });
  await check("a filename opens in the chosen pane even when the other tab is in the background", async () => {
    await page.locator(".picker .row .name", { hasText: /^Order\.java$/ }).first().click();
    await focused(b, order);
    assert.deepEqual(await tabs(a), [order, shop]);
    assert.deepEqual(await tabs(b), [shop, order]);
    await a.locator(".tab.active .tab-title", { hasText: shop }).waitFor();
  });
  await check("an exact filename restores the chosen pane's previous position rather than the class declaration", async () => {
    await b.locator(".cm-focused").waitFor();
    await page.keyboard.press(isMac ? "Meta+ArrowUp" : "Control+Home");
    await b.locator(".cm-activeLine", { hasText: "package shop.core" }).waitFor();
    await a.locator(".editor-box").hover();
    await search(order);
    await page.keyboard.press("Enter");
    await focused(a, order);
    await a.locator(".cm-activeLine", { hasText: "private final long id" }).waitFor();
    await b.locator(".cm-activeLine", { hasText: "package shop.core" }).waitFor();
    assert.deepEqual(await tabs(a), [order, shop]);
    assert.deepEqual(await tabs(b), [shop, order]);
  });
}
