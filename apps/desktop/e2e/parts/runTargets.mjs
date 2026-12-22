// The implicit run target belongs to the current Java editor. Configurations
// made by the user stay available independently of editor and run history.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";

export default async function runTargets({ app, page, check, openFile, file, mod, isMac }) {
  const source = file("app/src/main/java/shop/app/Demos.java");
  const multiple = `package shop.app;

class Example {
    public static void main(String[] args) { System.out.println("example program"); }
}

public class Demos {
    public static void main(int[] args) {}
    public static void main(String... args) { System.out.println("demos program"); }
}
`;
  const none = "package shop.app;\npublic class Demos { public static int main(String[] args) { return 0; } }\n";
  writeFileSync(source, multiple);
  const chooser = page.locator(".run-box .chooser");
  const run = page.locator(".run-box .run-button").first();
  const debug = page.locator(".run-box .debug-button");
  const menu = page.locator(".run-box .menu");
  const label = async (name) => chooser.getByText(name, { exact: true }).waitFor();
  const entries = async (names) => {
    await chooser.click();
    await menu.waitFor();
    await menu.evaluate((element) => Promise.all(element.getAnimations().map((a) => a.finished)));
    assert.deepEqual(await menu.locator('[role="menuitemradio"] .menu-label').allTextContents(), names);
  };
  const closeMenu = async () => {
    await page.keyboard.press("Escape");
    await menu.waitFor({ state: "detached" });
  };
  const requests = [];
  page.on("request", (r) => {
    if (r.url().endsWith("/api/call") && r.method() === "POST") requests.push(r.postDataJSON().method);
  });
  const runKey = isMac ? "Control+KeyR" : "Shift+F10";
  const debugKey = isMac ? "Control+KeyD" : "Shift+F9";
  const noTarget = async () => {
    await label("选择运行配置");
    assert.ok(await run.isDisabled());
    assert.ok(await debug.isDisabled());
    const before = requests.length;
    await page.keyboard.press(runKey);
    await page.keyboard.press(debugKey);
    await entries([]);
    await closeMenu();
    assert.ok(!requests.slice(before).some((name) => ["run.start", "run.select", "run.java"].includes(name)));
  };
  await check("keeps the toolbar and shortcuts idle with no active file", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await noTarget();
    await chooser.focus();
    await page.keyboard.press("ArrowDown");
    await menu.locator("button:focus", { hasText: "编辑配置" }).waitFor();
    await closeMenu();
    assert.ok(await chooser.evaluate((e) => e === document.activeElement));
  });
  await check("shows only the active file's main methods and picks the matching class", async () => {
    await openFile("ShopApplication.java");
    await label("ShopApplication");
    await openFile("Demos.java");
    await label("Demos");
    assert.equal(await page.locator(".cm-run-gutter .run-marker").count(), 2);
    await entries(["Example", "Demos"]);
    await menu.locator("[aria-checked=true]", { hasText: "Demos" }).waitFor();
    assert.equal(await menu.getByText("当前文件").count(), 2);
  });
  await check("runs the selected class by keyboard and hides its temporary configuration on a different tab", async () => {
    await menu.getByText("Example", { exact: true }).click();
    await label("Example");
    await page.keyboard.press(runKey);
    await page.locator(".console", { hasText: "example program" }).waitFor();
    await page.locator(".run-status", { hasText: "退出码 0" }).waitFor();
    await page.locator(".tab-title", { hasText: "ShopApplication.java" }).click();
    await label("ShopApplication");
    await entries(["ShopApplication"]);
    await closeMenu();
    await openFile("Order.java");
    await noTarget();
    await page.locator(".tab-title", { hasText: "Demos.java" }).click();
    await label("Example");
  });
  await check("removes stale entry points after an external edit and picks up a new main before running", async () => {
    writeFileSync(source, none);
    await page.locator(".editor .cm-content", { hasText: "return 0;" }).waitFor();
    await noTarget();
    assert.equal(await page.locator(".cm-run-gutter .run-marker").count(), 0);
    await page.locator(".editor .cm-content").click();
    await page.keyboard.press(mod + "+a");
    await page.keyboard.insertText(multiple.replace("class Example", "class Different"));
    await label("Demos");
    await run.click();
    await page.locator(".console", { hasText: "demos program" }).waitFor();
    assert.match(readFileSync(source, "utf8"), /class Different/);
    assert.ok(!requests.includes("run.targets"), "other project mains are not fetched while editing");
  });
  await check("keeps the last run in the console but drops its target after closing the file", async () => {
    await page.keyboard.press(isMac ? "Meta+w" : "Control+F4");
    await page.locator(".tab.active .tab-title", { hasText: "Order.java" }).waitFor();
    await noTarget();
    await page.locator(".console", { hasText: "demos program" }).waitFor();
  });
  await check("keeps saved Spring Boot and Tomcat configurations visible without listing other main classes", async () => {
    await chooser.click();
    await menu.getByText("编辑配置…").click();
    const modal = page.locator(".modal");
    const add = async (kind) => {
      await modal.locator(".configs-tools button[aria-label=添加配置]").click();
      await modal.locator(".menu button", { hasText: kind }).click();
    };
    const fill = (label, text) => modal.locator(".form-row", { hasText: label }).locator("input").first().fill(text);
    await add("Spring Boot");
    await fill("主类", "shop.app.ShopApplication");
    await modal.locator(".configs-head input").fill("Shop Dev");
    await add("Tomcat");
    await fill("Tomcat 安装目录", "/opt/tomcat");
    await fill("部署内容", "app/target/shop.war");
    await modal.locator(".configs-head input").fill("Shop Web");
    await modal.locator("footer button", { hasText: /^保存$/ }).click();
    await label("Shop Web");
    await entries(["Shop Dev", "Shop Web"]);
    await closeMenu();
    await page.locator(".tab-title", { hasText: "ShopApplication.java" }).click();
    await page.locator(".cm-run-gutter .run-marker").first().waitFor();
    await entries(["Shop Dev", "Shop Web"]);
    await closeMenu();
    await openFile("Demos.java");
    await page.locator(".cm-run-gutter .run-marker").first().waitFor();
    await entries(["Shop Dev", "Shop Web", "Different", "Demos"]);
    await menu.locator("[aria-checked=true]", { hasText: "Shop Web" }).waitFor();
  });
}
