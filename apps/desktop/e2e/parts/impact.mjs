// Inspect an edit in a service module, follow it across the module boundary
// and run only the directly requested JUnit method.
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const controller = `package shop.app;

import shop.core.Order;
import shop.core.OrderService;

@RestController
@RequestMapping("/orders")
class Checkout {
    OrderService orders;

    @PostMapping("/{id}/pay")
    void pay(Order order) {
        orders.pay(order);
    }

    @PostMapping("/{id}/cancel")
    void cancel(Order order) {}
}
`;
const tests = `package shop.core;
import org.junit.jupiter.api.Test;
import static org.junit.jupiter.api.Assertions.*;

class PaymentTest {
    @Test void updatesState() {
        Order order = new Order(1);
        order.pay();
        assertEquals(Order.State.PAID, order.getState());
    }

    @Test void rejectsDuplicatePayment() {
        Order order = new Order(2);
        order.pay();
        assertThrows(IllegalStateException.class, () -> order.pay());
    }

    @Test void unrelated() { fail("not selected"); }
}
`;

export default async function impact({ app, page, check, file }) {
  const junit = existsSync(join(homedir(), ".m2/repository/org/junit/jupiter/junit-jupiter/5.8.2/junit-jupiter-5.8.2.jar"));
  const api = file("app/src/main/java/shop/app/Checkout.java");
  const order = file("core/src/main/java/shop/core/Order.java");
  const panel = page.locator(".hierarchy");
  const paths = panel.locator(".impact-paths");
  const payment = paths.locator("li", { hasText: "/orders/{id}/pay" });
  const changed = readFileSync(order, "utf8").replace("state = State.PAID;", `if (state != State.NEW) {
            throw new IllegalStateException("Already paid");
        }
        state = State.PAID;`);
  writeFileSync(api, controller);
  if (junit) {
    const pom = file("core/pom.xml");
    writeFileSync(pom, readFileSync(pom, "utf8").replace("</project>", `  <dependencies>
    <dependency>
      <groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId>
      <version>5.8.2</version><scope>test</scope>
    </dependency>
  </dependencies>
</project>`));
    mkdirSync(file("core/src/test/java/shop/core"), { recursive: true });
    writeFileSync(file("core/src/test/java/shop/core/PaymentTest.java"), tests);
  } else assert.ok(!process.env.SAMPAN_REQUIRE_JUNIT, "JUnit 5.8.2 is not in the local Maven repository");

  await check("follows a changed method through a service interface to HTTP handlers and tests", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await page.locator(".activity [data-launch=watch]").click();
    await page.locator(".activity").getByText("跟踪中").waitFor();
    writeFileSync(order, changed);
    await page.getByRole("button", { name: "查看调用 Order.pay() 的接口和测试" }).click();
    await payment.waitFor();
    assert.equal(await paths.locator("li").count(), junit ? 3 : 1);
    assert.deepEqual(await payment.locator(".impact-chain button").allTextContents(), ["Checkout.pay(Order order)", "OrderServiceImpl.pay(Order order)", "Order.pay()"]);
    assert.equal(await page.locator(".tests-tree").count(), 0);
  });
  await check("opens an intermediate declaration and switches back to direct callers", async () => {
    await payment.locator(".impact-chain button", { hasText: "OrderServiceImpl" }).click();
    await page.locator(".tab.active", { hasText: "OrderServiceImpl.java" }).waitFor();
    await page.locator(".editor .cm-activeLine", { hasText: "public void pay" }).waitFor();
    await panel.getByRole("radio", { name: "谁调用它" }).click();
    await panel.locator(".calls .row", { hasText: "OrderServiceImpl" }).waitFor();
    await panel.getByRole("radio", { name: "接口与测试" }).click();
    await payment.waitFor();
  });
  await check("marks results as stale until the user requests another scan", async () => {
    writeFileSync(api, controller.replace("/{id}/pay", "/{id}/charge"));
    await panel.getByText("项目已经改变，请刷新或重新选择方法").waitFor();
    assert.equal(await paths.count(), 0);
    await panel.getByRole("button", { name: "刷新" }).click();
    await paths.getByText("POST /orders/{id}/charge", { exact: true }).waitFor();
    assert.equal(await payment.count(), 0);
  });
  if (junit) await check("runs only one selected impacted test", async () => {
    await panel.getByRole("button", { name: "运行“PaymentTest.rejectsDuplicatePayment()”" }).click();
    await page.locator(".tests-summary", { hasText: "1 个通过" }).waitFor();
    const tree = await page.locator(".tests-tree").innerText();
    assert.match(tree, /rejectsDuplicatePayment/);
    assert.doesNotMatch(tree, /unrelated|updatesState/);
  });
}
