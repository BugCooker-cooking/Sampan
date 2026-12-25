// Exercise the gap between a terminal click, its RPC, and the next paint.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

export default async function terminalLinks({ app, page, check, tab }) {
  const term = page.locator(".console .xterm-helper-textarea").last();
  const row = (text) => page.locator(".console .xterm-rows > div", { hasText: text }).last();
  const path = "core/src/main/java/shop/core/Order.java:46:10";
  const frame = "at shop.core.Order.total(Order.java:40)";
  const hover = async (text) => {
    const point = await row(text).evaluate((el) => {
      const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let node; (node = walker.nextNode());) {
        const offset = node.data.indexOf("Order.java");
        if (offset < 0) continue;
        const range = document.createRange();
        range.setStart(node, offset);
        range.setEnd(node, offset + 5);
        const { x, y, width, height } = range.getBoundingClientRect();
        return { x: x + width / 2, y: y + height / 2 };
      }
      throw new Error("missing link text");
    });
    // Pass through a different xterm cell when revisiting the same link.
    await page.mouse.move(point.x, point.y + 21);
    await page.mouse.move(point.x, point.y);
    await page.locator(".console .xterm-cursor-pointer").waitFor();
  };
  const click = async () => {
    await page.mouse.down();
    await page.mouse.up();
  };
  const paint = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const focused = () => term.evaluate((el) => el === document.activeElement);
  await check("offers a source path and a Java stack frame in one shell", async () => {
    writeFileSync(join(app.tmp, "links.cjs"), `console.log(${JSON.stringify(path)}); console.log(${JSON.stringify(frame)})`);
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await page.locator(".activity [data-launch=shell]").click();
    await term.focus();
    await page.keyboard.type("node ../links.cjs\n");
    await row(frame).waitFor();
    await row(path).waitFor();
  });

  for (const [text, method] of [[path, "fs.read"], [frame, "search.everywhere"]]) {
    await check("leaves the shell alone if input resumes during " + method, async () => {
      await hover(text);
      const waiting = Promise.withResolvers();
      const matches = (r) => r.url().endsWith("/api/call") && r.postDataJSON().method === method;
      const hold = async (route) => {
        if (matches(route.request())) await waiting.promise;
        await route.continue();
      };
      await page.route("**/api/call", hold);
      try {
        await Promise.all([page.waitForRequest(matches), click()]);
        await term.focus();
        await page.keyboard.type("ec");
        const finished = page.waitForEvent("requestfinished", { predicate: matches });
        waiting.resolve();
        await finished;
        await paint();
        assert.ok(await focused());
        const marker = method === "fs.read" ? "file-input" : "stack-input";
        await page.keyboard.type("ho " + marker + "\n");
        await row(new RegExp("^" + marker)).waitFor();
        assert.equal(await page.locator(".tab.active").count(), 0);
      } finally {
        waiting.resolve();
        await page.unroute("**/api/call", hold);
      }
    });
  }

  await check("still opens the right file and focuses it on a normal stack frame click", async () => {
    await hover(frame);
    await click();
    await page.locator(".status-bar .place", { hasText: "40:1" }).waitFor();
    await page.locator(".editor .cm-content:focus").waitFor();
    assert.equal(await tab(), "Order.java");
  });

  await check("does not split one command between the shell and the editor", async () => {
    await hover(path);
    // Hold the paint after the click, without delaying RPC or keyboard events.
    const resume = await page.evaluateHandle(() => {
      const frame = window.requestAnimationFrame;
      const queued = [];
      window.requestAnimationFrame = (fn) => -queued.push(fn);
      return () => {
        window.requestAnimationFrame = frame;
        for (const fn of queued) frame.call(window, fn);
      };
    });
    try {
      await click();
      await page.waitForFunction(() => document.querySelector(".status-bar .place")?.textContent.includes("46:10"), null, { polling: 20 });
      await term.focus();
      await page.keyboard.type("ex");
    } finally {
      await resume.evaluate((start) => start());
      await resume.dispose();
    }
    await paint();
    assert.ok(await focused());
    await page.keyboard.type("it 7\n");
    await page.locator(".bottom .run-status", { hasText: "退出码 7" }).waitFor();
    assert.equal(await page.locator(".tab.active .dirty").count(), 0);
  });
}
