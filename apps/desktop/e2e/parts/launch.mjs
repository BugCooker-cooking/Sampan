// Run configurations, and how the JDKs, Maven and Gradle are set up.

import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export default async function launch({ app, page, check, file, isMac }) {
  // Profiles to choose from: one is on until another is chosen.
  const pom = file("pom.xml");
  writeFileSync(pom, readFileSync(pom, "utf8").replace("</project>", `  <profiles>
    <profile><id>dev</id><activation><activeByDefault>true</activeByDefault></activation></profile>
    <profile><id>prod</id></profile>
  </profiles>
</project>`));
  const modal = page.locator(".modal");
  const form = modal.locator(".configs-form");
  const field = (label) => form.locator(".form-row", { hasText: label }).locator("input, select, textarea").first();
  const editConfigurations = async () => {
    await page.locator(".run-box .chooser").click();
    await page.locator(".menu button", { hasText: "编辑配置" }).click();
    await modal.locator(".configs").waitFor();
  };
  const add = async (kind) => {
    await modal.locator(".configs-tools button[aria-label=添加配置]").click();
    await page.locator(".menu button", { hasText: kind }).click();
  };
  const saved = async (pick, expected) => {
    const read = () => pick(JSON.parse(readFileSync(join(app.tmp, "sampan", "data", "settings.json"), "utf8")));
    for (let i = 0; i < 50 && JSON.stringify(read()) !== JSON.stringify(expected); i++) await page.waitForTimeout(100);
    assert.deepEqual(read(), expected);
  };
  const settingsPage = async (name) => {
    await page.keyboard.press(isMac ? "Meta+Comma" : "Control+Alt+s");
    await modal.locator(".settings nav button", { hasText: name }).click();
  };

  await check("has no configurations before something runs", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await page.locator(".run-box .chooser", { hasText: "选择运行配置" }).waitFor();
    assert.ok(await page.locator(".run-button").first().isDisabled());
    assert.ok(await page.locator(".debug-button").isDisabled());
    await editConfigurations();
    await form.locator(".empty", { hasText: "还没有运行配置" }).waitFor();
  });

  await check("adds an application with arguments and runs it", async () => {
    await form.locator(".configs-starters button", { hasText: "应用程序" }).click();
    assert.ok(await modal.locator(".primary").isDisabled());
    await form.locator(".configs-problem", { hasText: "还没有填主类" }).waitFor();
    await page.locator("#configs-main-classes option[value='shop.app.ShopApplication']").waitFor({ state: "attached" });
    await field("主类").fill("shop.app.ShopApplication");
    assert.equal(await form.locator(".configs-head input").getAttribute("placeholder"), "ShopApplication");
    await form.locator(".configs-head input").fill("午休");
    await field("程序参数").fill("lunch");
    await field("环境变量").fill("SHOP_MODE=quiet\nhalf written");
    await modal.locator(".primary").click();
    await page.locator(".run-box .chooser", { hasText: "午休" }).waitFor();
    await page.locator(".run-status", { hasText: "退出码 1" }).waitFor();
    await page.locator(".console", { hasText: "Closed for lunch" }).waitFor();
    await saved((s) => Object.values(s.projects)[0].configurations.map((c) => [c.name, c.kind, c.args, c.env]), [["午休", "application", "lunch", { SHOP_MODE: "quiet" }]]);
  });

  await check("tells how to start a program for remote debugging", async () => {
    await editConfigurations();
    await modal.locator(".configs-list button.active", { hasText: "午休" }).waitFor();
    await add("远程调试");
    await field("端口").fill("5006");
    await form.locator(".copyable code", { hasText: "address=5006" }).waitFor();
    await modal.locator(".configs-list button.active", { hasText: "localhost:5006" }).waitFor();
    // Only the debugger can be started for it.
    await modal.locator("footer .primary", { hasText: "保存并调试" }).waitFor();
    assert.equal(await modal.locator("footer button", { hasText: "保存并运行" }).count(), 0);
  });

  await check("configures a local Tomcat and previews its application URL", async () => {
    await add("Tomcat");
    assert.ok(await modal.locator("footer .primary").isDisabled());
    await field("Tomcat 安装目录").fill("/opt/apache-tomcat");
    await field("部署内容").fill("app/target/shop.war");
    await field("应用上下文").fill("/store");
    await field("HTTP 端口").fill("8090");
    await form.locator(".copyable code", { hasText: "http://127.0.0.1:8090/store" }).waitFor();
    assert.ok(await modal.locator("footer .primary").isEnabled());
  });

  await check("copies and removes configurations", async () => {
    await modal.locator(".configs-tools button[aria-label=删除配置]").click();
    await modal.locator(".configs-list button", { hasText: "午休" }).click();
    await modal.locator(".configs-tools button[aria-label=复制配置]").click();
    await modal.locator(".configs-list button.active", { hasText: "午休 (2)" }).waitFor();
    await modal.locator(".configs-tools button[aria-label=删除配置]").click();
    await modal.locator(".configs-list button", { hasText: "午休 (2)" }).waitFor({ state: "detached" });
    await modal.locator("footer button", { hasText: /^保存$/ }).click();
    await saved((s) => Object.values(s.projects)[0].configurations.map((c) => c.name), ["午休", "localhost:5006"]);
  });

  await check("chooses what the run button starts", async () => {
    await page.locator(".run-box .chooser").click();
    await page.locator(".menu button[aria-checked=true]", { hasText: "localhost:5006" }).waitFor();
    assert.ok(await page.locator(".run-box .run-button").first().isDisabled());
    await page.locator(".menu button", { hasText: "午休" }).click();
    await page.locator(".run-box .chooser", { hasText: "午休" }).waitFor();
    assert.ok(await page.locator(".run-box .run-button").first().isEnabled());
  });

  await check("lists the JDKs of the computer", async () => {
    await settingsPage("JDK");
    await modal.locator(".jdk-row").first().waitFor();
    await modal.locator(".jdk-row .tag.good", { hasText: "项目在用" }).waitFor();
  });

  await check("turns Maven profiles on and off", async () => {
    await modal.locator(".settings nav button", { hasText: "Maven" }).click();
    const profile = (id) => modal.locator(".profile", { hasText: id });
    await profile("dev").locator("small", { hasText: "按 POM 中的条件" }).waitFor();
    assert.ok(await profile("dev").locator("input").isChecked());
    assert.ok(!(await profile("prod").locator("input").isChecked()));
    await profile("prod").locator("input").check();
    await saved((s) => Object.values(s.projects)[0].mavenProfiles, ["prod"]);
    // After the import, the one that was only on by default is off.
    await page.waitForFunction(() => {
      const dev = [...document.querySelectorAll(".profile")].find((p) => p.textContent?.includes("dev"));
      return dev && !dev.querySelector("input")?.checked;
    });
  });

  await check("keeps how Maven and Gradle are run", async () => {
    await modal.locator(".settings-check", { hasText: "离线工作" }).locator("input").check();
    const threads = modal.locator("input[aria-label=线程数]");
    await threads.fill("1C");
    await threads.press("Enter");
    await saved((s) => [s.maven.offline, s.maven.threads], [true, "1C"]);
    await modal.locator(".settings nav button", { hasText: "Gradle" }).click();
    await modal.locator(".form-row", { hasText: "Gradle 用户目录" }).waitFor();
    const args = modal.locator("input[aria-label=命令行参数]");
    await args.fill("--stacktrace");
    await args.blur();
    await saved((s) => s.gradle.arguments, "--stacktrace");
    await page.keyboard.press("Escape");
  });
}
