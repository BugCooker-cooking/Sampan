// Running tests, seeing what went wrong, and writing new ones. Needs JUnit in
// the local Maven repository, like the tests of the host.

import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const junit = join(homedir(), ".m2/repository/org/junit/jupiter/junit-jupiter/5.8.2/junit-jupiter-5.8.2.jar");

const orderTest = `package shop.core;

import org.junit.jupiter.api.Disabled;
import org.junit.jupiter.api.Nested;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

import java.math.BigDecimal;

import static org.junit.jupiter.api.Assertions.*;

class OrderTest {

    private final Order order = new Order(1).add("Tea", "4.50", 2).add("Cake", "3.00", 1);

    @Test
    void sumsUp() {
        System.out.println("合计 " + order.total());
        assertEquals(new BigDecimal("12.00"), order.total());
    }

    @Test
    void describesItself() {
        String text = "Order " + order.getId() + "\\n" + order.getItems().size() + " items\\n" + order.getState();
        assertEquals("Order 1\\n3 items\\nNEW", text);
    }

    @ParameterizedTest
    @ValueSource(ints = {1, 2, 3})
    void countsItems(int count) {
        assertTrue(new Order(2).add("Tea", "1", count).total().intValue() < 3);
    }

    @Disabled("需要数据库")
    @Test
    void isStored() {
    }

    @Nested
    class Paying {

        @Test
        void changesTheState() {
            order.pay();
            assertEquals(Order.State.PAID, order.getState());
        }
    }
}
`;

export default async function test({ app, page, check, file, isMac, mod, openFile, placeAfter, lines, tab }) {
  if (!existsSync(junit)) {
    assert.ok(!process.env.SAMPAN_REQUIRE_JUNIT, "JUnit is not in the local Maven repository");
    console.log("  left out: JUnit 5.8.2 is not in the local Maven repository");
    return;
  }
  const pom = file("core", "pom.xml");
  writeFileSync(pom, readFileSync(pom, "utf8").replace("</project>", `  <dependencies>
    <dependency>
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>5.8.2</version>
      <scope>test</scope>
    </dependency>
  </dependencies>
</project>`));
  mkdirSync(file("core", "src", "test", "java", "shop", "core"), { recursive: true });
  writeFileSync(file("core", "src", "test", "java", "shop", "core", "OrderTest.java"), orderTest);

  const row = (name) => page.locator(".tests-tree .row", { has: page.locator(".name", { hasText: name }) });
  const menu = (text) => page.locator(".menu button", { hasText: text }).first().click();
  const summary = (text) => page.locator(".tests-summary", { hasText: text }).waitFor();
  const marker = (line) => page.locator(".cm-run-gutter .run-marker").nth(line);

  await check("marks the tests in a file", async () => {
    // Only what is near the screen is drawn, and all marks are counted here.
    await page.setViewportSize({ width: 1360, height: 1200 });
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("OrderTest.java");
    await marker(6).waitFor();
    assert.equal(await page.locator(".cm-run-gutter .run-marker.idle").count(), 7);
  });

  await check("runs a class and shows what went wrong", async () => {
    await marker(0).click();
    await menu("运行“OrderTest”");
    await summary("2 个失败");
    await summary("4 个通过");
    await summary("1 个跳过");
    const progress = await page.locator(".tests-progress").evaluate(async (bar) => {
      await Promise.all(bar.getAnimations({ subtree: true }).map((a) => a.finished));
      const width = bar.getBoundingClientRect().width;
      const count = (selector) => Math.round(7 * bar.querySelector(selector).getBoundingClientRect().width / width);
      return [bar.getAttribute("aria-valuenow"), count(".bad"), count(".good"), count(".calm")];
    });
    assert.deepEqual(progress, ["7", 2, 6, 7]);
    // The first failure that became known is shown without a click.
    await page.locator(".tests-tree .row.selected", { has: page.locator(".said.bad") }).waitFor();
    await row("describesItself").click();
    await page.locator(".comparison-box .cm-changedText", { hasText: "2" }).first().waitFor();
    await page.locator(".tests-detail .console", { hasText: "OrderTest.java:26" }).waitFor();
    assert.equal(await page.locator(".cm-run-gutter .run-marker.failed").count(), 3);
    assert.equal(await page.locator(".cm-run-gutter .run-marker.passed").count(), 3);
  });

  await check("keeps the output of each test apart", async () => {
    await row("sumsUp").click();
    await page.locator(".tests-detail .console", { hasText: "合计 12.00" }).waitFor();
    await row("isStored").click();
    await page.locator(".tests-detail .console", { hasText: "需要数据库" }).waitFor();
    assert.doesNotMatch(await page.locator(".tests-detail .console").innerText(), /合计/);
  });

  await check("leads to the line that has failed", async () => {
    await row("[3] 3").or(row("[3] count=3")).dblclick();
    await page.locator(".cm-activeLine", { hasText: "intValue() < 3" }).waitFor();
  });

  await check("runs only what has failed again", async () => {
    await placeAfter("n3");
    await page.keyboard.press("Backspace");
    await page.keyboard.type("2");
    await placeAfter("intValue() < 3");
    await page.keyboard.press("Backspace");
    await page.keyboard.type("9");
    await page.locator("button[aria-label=重新运行失败的测试]").click();
    await summary("2 个通过");
    await summary("共 2 个");
    await page.locator(".cm-run-gutter .run-marker.failed").first().waitFor({ state: "detached" });
  });

  await check("runs the test at the cursor", async () => {
    await placeAfter("order.pay()");
    await page.keyboard.press(isMac ? "Control+Shift+KeyR" : "Control+Shift+F10");
    await summary("共 1 个");
    await page.locator(".subtab.active", { hasText: "Paying.changesTheState" }).waitFor();
    await page.locator(".run-box .chooser", { hasText: "Paying.changesTheState" }).waitFor();
  });

  await check("debugs a test", async () => {
    await placeAfter("order.pay()");
    await page.keyboard.press(`${mod}+F8`);
    await page.locator(".breakpoint").waitFor();
    await page.locator(".debug-button").click();
    await page.locator(".run-status.stopped").waitFor();
    await page.locator(".frames .row", { hasText: "changesTheState" }).first().waitFor();
    await page.keyboard.press(isMac ? "Meta+Alt+KeyR" : "F9");
    await page.locator(".panel.debug .tests-summary", { hasText: "1 个通过" }).waitFor();
  });

  await check("goes from a test to its class and back", async () => {
    await page.keyboard.press(`${mod}+Shift+KeyT`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "Order.java");
    await page.keyboard.press(`${mod}+Shift+KeyT`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderTest.java");
  });

  await check("writes a new test", async () => {
    await openFile("OrderServiceImpl.java");
    await page.keyboard.press(`${mod}+Shift+KeyT`);
    await page.locator(".modal", { hasText: "JUnit 5" }).waitFor();
    await page.locator(".method-list label", { hasText: "findByState()" }).click();
    await page.locator(".modal .primary").click();
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderServiceImplTest.java");
    assert.match(await lines(), /class OrderServiceImplTest \{\n\n\s+@Test\n\s+void findByState\(\) \{/);
    await page.keyboard.type("assertTrue(true);");
  });

  await check("runs all tests of a package from the tree", async () => {
    await page.locator("button[aria-label=定位当前文件]").click();
    await page.locator(".tree .row.selected", { hasText: "OrderServiceImplTest.java" }).waitFor();
    await page.locator(".tree .row[aria-expanded=true]", { hasText: "shop.core" }).last().click({ button: "right" });
    await menu("运行“shop.core”中的测试");
    await summary("共 8 个");
    await summary("7 个通过");
    await row("OrderServiceImplTest").waitFor();
    assert.equal(await tab(), "OrderServiceImplTest.java");
  });

  await check("keeps tests as a configuration that can be changed", async () => {
    await page.locator(".run-box .chooser").click();
    await page.locator(".menu button", { hasText: "编辑配置" }).click();
    const form = page.locator(".configs-form");
    // The tests that ran are kept for a while, those at the cursor among them.
    await page.locator(".configs-group", { hasText: "JUnit" }).locator("button.temporary", { hasText: "Paying.changesTheState" }).click();
    assert.equal(await form.locator(".form-row", { hasText: "测试类" }).locator("input").inputValue(), "shop.core.OrderTest$Paying");
    assert.equal(await form.locator(".form-row", { hasText: /^方法/ }).locator("input").inputValue(), "changesTheState");
    // All tests of the class, under a name of its own.
    await form.locator(".segments button", { hasText: /^类$/ }).click();
    await form.locator(".form-row", { hasText: "测试类" }).locator("input").fill("shop.core.OrderTest");
    await form.locator(".configs-head input").fill("订单的全部测试");
    await page.locator(".modal .primary").click();
    await page.locator(".run-box .chooser", { hasText: "订单的全部测试" }).waitFor();
    await summary("共 7 个");
  });
}
