// Check appearance through the real controls, including the difference
// between keyboard shortcuts and mouse feedback. No timers or frame counts.
import assert from "node:assert/strict";

export default async function appearance({ app, page, check, openFile, search }) {
  const escape = async (selector) => {
    await page.keyboard.press("Escape");
    await page.locator(selector).waitFor({ state: "detached" });
  };
  const settle = (el) => el.evaluate((node) => Promise.all(node.getAnimations().map((a) => a.finished)));
  const immediate = async (selector) => {
    const fixed = await page.locator(selector).evaluateAll((nodes) => nodes.length > 0 && nodes.every((node) => {
      const style = getComputedStyle(node);
      return style.animationName === "none" && style.transitionDuration === "0s";
    }));
    assert.ok(fixed, selector);
  };
  const fullWidthArt = async () => {
    // A shared two-column layout with the action buttons would clip the scene on wide screens.
    const fits = await page.locator(".welcome-first .harbor svg").evaluate((svg) => {
      const box = svg.parentElement.getBoundingClientRect();
      const image = svg.getBoundingClientRect();
      return Math.abs(image.width - box.width) < 1 && Math.abs(image.height - box.height) < 1;
    });
    assert.ok(fits, "the welcome illustration fills its frame");
  };
  const menu = page.locator(".menu");
  const chooser = page.locator(".run-box .chooser");

  await check("shows the local illustration and opens both welcome actions", async () => {
    await fullWidthArt();
    await page.locator(".welcome img").evaluateAll((images) => Promise.all(images.map((img) => img.decode())));
    const actions = page.locator(".first-step");
    await actions.first().click();
    await page.locator(".folder-path").waitFor();
    await escape(".modal");
    await actions.last().click();
    await page.locator('.modal input[placeholder^="https://"]').waitFor();
    await escape(".modal");
    await page.mouse.move(0, 0);
  });

  await check("switches appearance with the arrow keys at minimum window size", async () => {
    await page.setViewportSize({ width: 820, height: 520 });
    await fullWidthArt();
    await page.locator(".welcome-side nav button").nth(1).click();
    const active = page.locator('.theme-choice[aria-checked="true"]');
    const sample = page.locator(".settings-preview .cm-content", { hasText: "Order(int id" });
    await sample.waitFor();
    assert.equal(await page.locator(".settings").evaluate((el) => getComputedStyle(el).display), "grid");
    await active.press("ArrowLeft");
    const dark = page.locator(':root[data-theme="dark"] .theme-choice[aria-checked="true"] .theme-picture.dark');
    const sky = () => page.locator(".harbor linearGradient stop").first().evaluate((el) => getComputedStyle(el).stopColor);
    await dark.waitFor();
    const night = await sky();
    await active.press("ArrowLeft");
    await page.locator(':root[data-theme="light"] .theme-choice[aria-checked="true"] .theme-picture.light').waitFor();
    assert.notEqual(await sky(), night);
    await active.press("ArrowRight");
    await dark.waitFor();
    assert.equal(await sky(), night);
    assert.ok(await page.locator(".themes").evaluate((el) => el.scrollWidth <= el.clientWidth && new Set([...el.children].map((b) => b.offsetTop)).size === 1));
  });

  await check("keeps the keyboard route to an empty workbench and its quick actions", async () => {
    await page.locator('.theme-choice[aria-checked="true"]').press("ArrowRight");
    await page.locator('.theme-choice[aria-checked="true"] .theme-picture.system').waitFor();
    await page.locator(".settings-preview-head button").click();
    await page.locator(".settings-preview .cm-content", { hasText: "BigDecimal total()" }).waitFor();
    assert.equal(await page.locator(".settings-page").evaluate((el) => el.scrollTop), 0);
    await escape(".modal");
    await page.setViewportSize({ width: 1360, height: 860 });
    await app.open();
    await page.locator(".status-bar .counts").waitFor();
    const startup = await page.evaluate(() => performance.getEntriesByType("resource").map((r) => new URL(r.name).pathname));
    assert.deepEqual(startup.filter((path) => /\/(Harbor|Settings|xterm|Break|AgentCard|Updates|bell)-.*\.(js|css)$/.test(path)), []);
    const actions = page.locator(".start-actions button");
    assert.equal(await actions.count(), 4);
    for (const n of [0, 1, 2]) {
      await actions.nth(n).click();
      await page.locator(".picker-input input:focus").waitFor();
      await immediate(".overlay, .picker");
      await escape(".picker");
    }
    await actions.last().click();
    await page.locator(".find-header input").first().waitFor();
    await page.locator('.strip button[aria-label="查找"]').click();
  });

  await check("keeps search and keyboard run menus instant", async () => {
    await search("Order");
    await page.locator(".picker .row.selected").waitFor();
    await immediate(".overlay, .picker");
    await escape(".picker");
    await openFile("ShopApplication.java");
    await chooser.press("ArrowDown");
    await menu.locator("button:focus").waitFor();
    await immediate(".menu");
  });

  await check("anchors an upward menu to its trigger, including after a resize", async () => {
    await escape(".menu");
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await page.locator(".crumbs button").first().click();
    await menu.waitFor();
    await settle(menu);
    assert.ok(await menu.evaluate((el) => {
      const button = document.querySelector(".crumbs button").getBoundingClientRect();
      const rect = el.getBoundingClientRect();
      const y = parseFloat(getComputedStyle(el).transformOrigin.split(" ")[1]);
      return Math.abs(rect.bottom - button.top + 6) < 1 && Math.abs(y - rect.height) < 1;
    }));
    await page.setViewportSize({ width: 820, height: 520 });
    await page.waitForFunction(() => {
      const rect = document.querySelector(".menu")?.getBoundingClientRect();
      return rect?.left >= 8 && rect.right <= innerWidth - 8 && rect.bottom <= innerHeight - 8;
    });
    await escape(".menu");
    await chooser.click();
    await settle(menu);
    assert.ok(await menu.evaluate((el) => getComputedStyle(el).transitionProperty.includes("transform")));
  });

  await check("keeps active tabs visible on resize and scrolls hidden tabs with one wheel", async () => {
    await escape(".menu");
    await openFile("OrderServiceImpl.java");
    await openFile("Order.java");
    await openFile("OrderService.java");
    const tabs = page.locator(".tabs");
    await page.locator(".tabs[data-more-left]").waitFor();
    await tabs.hover();
    // Send one wheel event large enough to reach the start at the test DPI,
    // even when the split actions leave less room for tabs at minimum width.
    await page.mouse.wheel(0, -await tabs.evaluate(el => el.scrollWidth * devicePixelRatio));
    await page.locator(".tabs[data-more-right]:not([data-more-left])").waitFor();
    await page.setViewportSize({ width: 1360, height: 860 });
    await page.locator(".tabs:not([data-more-right], [data-more-left])").waitFor();
    await page.setViewportSize({ width: 820, height: 520 });
    await page.waitForFunction(() => {
      const bar = document.querySelector(".tabs").getBoundingClientRect();
      const tab = document.querySelector(".tabs .tab.active").getBoundingClientRect();
      return tab.left >= bar.left - 1 && tab.right <= bar.right + 1;
    });
  });

  await check("respects reduced motion for pointer menus, presses and tool windows", async () => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await chooser.click();
    await menu.waitFor();
    await immediate(".menu, .run-button");
    assert.equal(await page.locator(".strip button").first().evaluate((button) => getComputedStyle(button, "::before").transitionDuration), "0s");
    await escape(".menu");
    await page.goto(app.address);
    await page.locator(".welcome-recent .recent").first().waitFor();
    await page.locator(".welcome-side nav .active").click();
    await page.locator(".welcome-bar input:focus").waitFor();
  });

  await check("opens either command from the title bar at minimum width and follows the keyboard selection", async () => {
    await page.keyboard.press("Enter");
    await page.locator(".title-bar").waitFor();
    const commands = page.locator(".command-bar");
    const input = page.locator(".picker-input input:focus");
    const position = page.locator(".picker-position");
    const fits = (selector) => page.locator(selector).evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight);
    assert.ok(await fits(".title-bar"));
    assert.ok(await fits(".title-bar .chooser.project strong"));
    await commands.locator(".command-run").click();
    await input.fill("mvn ");
    await page.locator(".picker .row.selected", { hasText: "mvn test" }).waitFor();
    assert.match(await position.innerText(), /^1 \/ /);
    await page.keyboard.press("ArrowDown");
    assert.match(await position.innerText(), /^2 \/ /);
    assert.ok(await fits(".picker-keys"));
    await escape(".picker");
    await commands.locator(".search-box").click();
    await input.fill("Order");
    await page.locator(".picker .row.selected", { hasText: "Order" }).waitFor();
    await page.locator(".picker-keys kbd", { hasText: "Tab" }).waitFor();
    assert.ok(await fits(".picker"));
  });
}
