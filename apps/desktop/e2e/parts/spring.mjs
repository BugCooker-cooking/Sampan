// Spring tools run against a local echo service and a private fixture copy.
// Neither inspection nor changes of profile may send an HTTP request.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { once } from "node:events";

export default async function spring({ app, page, file, check, openFile }) {
  const requests = [];
  const service = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    requests.push({ method: request.method, path: request.url, headers: request.headers, body: Buffer.concat(chunks).toString() });
    if (request.url === "/api/redirect") {
      response.writeHead(302, { Location: "/do-not-follow" }).end("redirect");
    } else if (request.url === "/large") {
      response.end("x".repeat(1024 * 1024 + 2));
    } else {
      response.writeHead(request.method === "POST" ? 409 : 200, { "Content-Type": "application/json", "Set-Cookie": "private=raw-session-value" });
      response.end(JSON.stringify({ received: requests.length, method: request.method, value: "成功" }));
    }
  });
  service.listen(0, "127.0.0.1");
  await once(service, "listening");
  const address = "http://127.0.0.1:" + service.address().port;
  try {
    writeFileSync(file("app/src/main/java/shop/app/InvoiceController.java"), `package shop.app;
@RestController @RequestMapping("/api")
public class InvoiceController {
    InvoiceController(PaymentService payments) {}
    @GetMapping("/invoices/{id}")
    String lookup(@PathVariable String id, @RequestParam("q") String query) { return ""; }
    @PostMapping("/invoices")
    void submit(@RequestBody Invoice input) {}
    @GetMapping("/redirect")
    String redirect() { return ""; }
}
interface Settlement {}
@Service class LocalSettlement implements Settlement {}
@Service @Profile("prod") class ExternalSettlement implements Settlement {}
@Service class PaymentService {
    @Autowired Settlement gateway;
}
class Invoice {}`);
    writeFileSync(file("app/src/main/resources/application.yml"), "spring.profiles.active: dev\nserver.port: 8080\nstore.password: very-private\nstore.alias: ${store.password}\n");
    writeFileSync(file("app/src/main/resources/application-dev.properties"), "server.port=" + service.address().port + "\n");
    writeFileSync(file("app/src/main/resources/application-prod.yml"), "server.port: 9443\n");
    const workspace = page.locator(".spring-work");
    const radio = (name) => workspace.getByRole("radio", { name, exact: true });
    const row = (name) => workspace.locator(".spring-row", { hasText: name });
    const send = workspace.locator(".spring-send");
    const response = workspace.locator(".spring-response");
    const inspect = [];
    page.on("response", async (r) => {
      if (r.url().endsWith("/api/call") && r.request().postDataJSON()?.method === "spring.inspect") inspect.push(await r.text());
    });
    await check("opens Spring at the selected controller method without sending a request", async () => {
      await app.open();
      await page.locator(".status-bar", { hasText: "个类" }).waitFor();
      await openFile("InvoiceController.java");
      assert.equal(inspect.length, 0);
      await page.locator(".cm-line", { hasText: "String lookup" }).click({ button: "right" });
      await page.locator(".menu", { hasText: "在 Spring 中查看" }).getByText("在 Spring 中查看").click();
      await workspace.locator(".spring-jump", { hasText: "InvoiceController.lookup" }).waitFor();
      assert.equal(await workspace.locator(".spring-url").inputValue(), address + "/api/invoices/{id}");
      assert.equal(requests.length, 0);
      assert.equal(await row("submit").count(), 1);
    });
    await check("shows navigation markers without offering a controller as a Java launch target", async () => {
      await workspace.locator(".spring-jump").click();
      const marker = page.locator('.cm-run-gutter .spring-marker[title*="GET /api/invoices"]');
      await marker.waitFor();
      assert.equal(await page.locator(".cm-run-gutter .spring-marker").count(), 3);
      assert.equal(await page.locator(".run-box .run-button").first().isDisabled(), true);
      await marker.click();
      await workspace.locator(".spring-jump", { hasText: "InvoiceController.lookup" }).waitFor();
      assert.equal(requests.length, 0);
    });
    await check("requires parameters and encodes path and query components", async () => {
      await send.click();
      await workspace.getByRole("alert", { name: "" }).waitFor();
      assert.equal(requests.length, 0);
      await workspace.getByLabel("id", { exact: true }).fill("A/B");
      await workspace.getByLabel("q", { exact: true }).fill("中文 &");
      await radio("请求头").click();
      await workspace.locator(".spring-payload").fill("X-Test: invoice");
      await send.click();
      await response.getByText("HTTP 200").waitFor();
      assert.equal(requests.length, 1);
      assert.equal(requests[0].path, "/api/invoices/A%2FB?q=%E4%B8%AD%E6%96%87+%26");
      assert.equal(requests[0].headers["x-test"], "invoice");
      await response.getByRole("radio", { name: "响应头" }).click();
      assert.doesNotMatch(await response.innerText(), /raw-session-value/);
      await response.getByRole("radio", { name: "响应", exact: true }).click();
      await response.getByText(/成功/).waitFor();
      await response.getByText("原文", { exact: true }).click();
      assert.equal(await response.locator("pre").innerText(), JSON.stringify({ received: 1, method: "GET", value: "成功" }));
      await response.getByText("格式化 JSON").click();
    });
    await check("keeps unfinished drafts in this tab and never replays a request on navigation", async () => {
      await row("redirect").click();
      await row("lookup").click();
      assert.equal(await workspace.locator(".spring-payload").inputValue(), "X-Test: invoice");
      await radio("参数 · 2").click();
      assert.equal(await workspace.getByLabel("id", { exact: true }).inputValue(), "A/B");
      assert.equal(requests.length, 1);
      assert.equal(await response.locator("pre").count(), 0);
    });
    await check("previews mutating requests, allows cancellation and displays HTTP errors", async () => {
      await row("submit").click();
      await workspace.locator(".spring-payload").fill('{"amount":42}');
      await send.click();
      const confirm = page.getByRole("dialog", { name: /POST/ });
      await confirm.getByText("取消").click();
      assert.equal(requests.length, 1);
      await send.click();
      await confirm.getByText("发送", { exact: true }).click();
      await response.getByText("HTTP 409").waitFor();
      assert.equal(requests[1].body, '{"amount":42}');
      assert.equal(requests[1].headers["content-type"], "application/json");
    });
    await check("does not follow a redirect or make background requests", async () => {
      await row("redirect").click();
      await send.click();
      await response.getByText("HTTP 302").waitFor();
      assert.equal(requests.length, 3);
    });
    await check("links forward and reverse bean dependencies and excludes unselected profiles", async () => {
      await radio("Bean").click();
      await row("invoiceController").click();
      await workspace.locator(".spring-bean-link", { hasText: "paymentService" }).click();
      await workspace.locator(".spring-bean-link", { hasText: "localSettlement" }).waitFor();
      await workspace.locator(".spring-bean-link", { hasText: "invoiceController" }).waitFor();
      assert.equal(await row("externalSettlement").count(), 0);
    });
    await check("previews the effective configuration and keeps secrets out of the RPC result", async () => {
      await radio("生效配置").click();
      await row("store.alias").click();
      await workspace.locator(".spring-effective", { hasText: "敏感值已隐藏" }).waitFor();
      assert.ok(inspect.length > 0);
      assert.ok(inspect.every((json) => !json.includes("very-private")));
      await row("server.port").click();
      assert.equal(await workspace.locator(".spring-origins li").count(), 2);
      const preview = workspace.locator('input[aria-label="预览环境"]');
      await preview.fill("prod");
      await preview.press("Enter");
      await workspace.locator(".spring-effective", { hasText: "9443" }).waitFor();
      assert.equal(requests.length, 3);
    });
    await check("opens an overridden declaration at its exact line", async () => {
      await workspace.locator(".spring-origin .spring-source", { hasText: "application.yml:2" }).click();
      await page.locator(".tab.active", { hasText: "application.yml" }).waitFor();
      await page.locator(".status-bar", { hasText: "2:" }).waitFor();
    });
    await check("opens the standalone request editor and caps large response bodies", async () => {
      await page.locator(".tool-strip button[aria-label=Spring]").click();
      await radio("HTTP 客户端").click();
      await workspace.locator(".spring-url").fill(address.replace("127.0.0.1", "localhost") + "/manual");
      await send.click();
      const remote = page.getByRole("dialog", { name: /GET/ });
      await remote.getByText("取消").click();
      assert.equal(requests.length, 3);
      await workspace.locator(".spring-url").fill(address + "/large");
      await send.click();
      await response.getByText("仅显示前 1 MiB").waitFor();
      assert.equal(requests.length, 4);
      assert.equal(await response.locator("pre").evaluate((el) => el.textContent.length), 1024 * 1024);
      await workspace.getByLabel("清空请求").click();
    });
    await check("confirms private reads and clears credentials across destinations and drafts", async () => {
      const url = workspace.locator(".spring-url");
      const headers = workspace.locator(".spring-payload");
      const secret = "Authorization: Bearer session-private";
      await url.fill(address + "/a");
      await headers.fill(secret);
      await url.fill(address + "/b");
      assert.equal(await headers.inputValue(), secret);
      await send.click();
      const dialog = page.getByRole("dialog", { name: /GET/ });
      await dialog.getByText("取消").click();
      assert.equal(requests.length, 4);
      await url.fill("");
      await url.fill(address + "/c");
      assert.equal(await headers.inputValue(), secret);
      const other = new URL(address);
      other.port = other.port === "8070" ? "8080" : "8070";
      await url.fill(other.href);
      assert.equal(await headers.inputValue(), "");
      await headers.fill(secret);
      await radio("接口").click();
      await radio("HTTP 客户端").click();
      assert.equal(await headers.inputValue(), "");
      assert.equal(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]).includes("session-private")), false);
      assert.equal(requests.length, 4);
    });
    await check("uses the selected Spring Boot launch without executing it", async () => {
      await radio("接口").click();
      await row("lookup").click();
      await page.locator(".run-box .chooser").click();
      await page.locator(".menu button", { hasText: "编辑配置" }).click();
      const modal = page.locator(".modal");
      await modal.locator(".configs-tools button[aria-label=添加配置]").click();
      await modal.locator(".menu button", { hasText: "Spring Boot" }).click();
      const fill = (label, value) => modal.locator(".form-row", { hasText: label }).locator("input").first().fill(value);
      await fill("主类", "shop.app.ShopApplication");
      await fill("Spring 配置", "prod");
      await fill("程序参数", "--server.port=9355");
      await modal.locator(".configs-head input").fill("Invoice QA");
      await modal.locator("footer button", { hasText: /^保存$/ }).click();
      await workspace.locator("select", { hasText: "Invoice QA" }).waitFor();
      await page.waitForFunction(() => document.querySelector(".spring-url")?.value.includes(":9355/"));
      assert.equal(await page.locator(".run-box .stop-button").isDisabled(), true);
      assert.equal(requests.length, 4);
      await radio("生效配置").click();
      await row("server.port").click();
      await workspace.locator(".spring-origin").first().getByText("程序参数").waitFor();
      assert.equal(await workspace.locator(".spring-origins li").count(), 3);
      assert.equal(await workspace.locator(".spring-effective code").innerText(), "9355");
    });
    await check("keeps request controls accessible at narrow editor widths", async () => {
      await page.setViewportSize({ width: 820, height: 520 });
      await radio("接口").click();
      await row("lookup").click();
      await workspace.locator(".spring-url").waitFor();
      await send.scrollIntoViewIfNeeded();
      const bounds = await send.boundingBox();
      assert.ok(bounds && bounds.x + bounds.width < 820);
      assert.equal(requests.length, 4);
    });
    await check("disabling the Spring plugin closes the tool and removes its controller markers", async () => {
      await page.setViewportSize({ width: 1360, height: 860 });
      await workspace.locator(".spring-jump").click();
      await page.locator(".cm-run-gutter .spring-marker").first().waitFor();
      await page.locator(".tool-strip [aria-label=插件]").click();
      const toggle = page.locator(".settings-check", { hasText: "Spring" }).locator("input");
      await toggle.click();
      await workspace.waitFor({ state: "detached" });
      await page.locator(".cm-run-gutter .spring-marker").first().waitFor({ state: "detached" });
      assert.equal(await page.locator(".tool-strip button[aria-label=Spring]").count(), 0);
      assert.equal(requests.length, 4);
    });
  } finally {
    service.closeAllConnections();
    service.close();
  }
}
