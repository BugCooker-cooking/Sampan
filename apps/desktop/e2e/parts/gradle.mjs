// A Gradle build: its projects, tasks and dependencies are read without
// running Gradle, Sampan runs its code and tests, and Gradle runs its tasks.

import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export const project = "gradle-shop";

const junit = join(homedir(), ".m2/repository/org/junit/jupiter/junit-jupiter/5.8.2/junit-jupiter-5.8.2.jar");

export default async function gradle({ app, page, check, file, search, openFile }) {
  // A stand-in for Gradle that says what it was asked for.
  writeFileSync(file("gradlew"), '#!/bin/sh\necho "Gradle was asked for: $*"\necho "BUILD SUCCESSFUL"\n', { mode: 0o755 });
  writeFileSync(file("gradlew.bat"), "@echo Gradle was asked for: %~1 %~2 %~3 %~4\r\n@echo BUILD SUCCESSFUL\r\n");
  const panel = page.locator("aside").last();
  const row = (name) => panel.locator(".row", { has: page.locator(".name", { hasText: name }) });

  await check("opens a Gradle build", async () => {
    await app.open();
    await page.locator(".tree .row", { hasText: "core" }).waitFor();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    assert.ok(await page.locator(".run-button").first().isDisabled());
  });

  await check("shows its projects and what they depend on", async () => {
    await page.locator(".strip button[aria-label=Gradle]").click();
    await panel.locator(".panel-header", { hasText: "Gradle" }).waitFor();
    await row(/^core$/).locator(".chevron").click();
    // The root project has no dependencies, so these are those of core.
    await row("依赖").click();
    await panel.locator(".row", { hasText: "junit-jupiter" }).first().waitFor();
    await panel.locator(".row", { hasText: "junit-jupiter" }).first().locator(".detail", { hasText: "5.8.2 · test" }).waitFor();
  });

  await check("runs a task of one project with the wrapper", async () => {
    // Those of the root project come first.
    await row("任务").nth(1).click();
    await row(/^testClasses$/).waitFor();
    await row(/^test$/).dblclick();
    await page.locator(".console", { hasText: "Gradle was asked for: --console=plain :core:test" }).waitFor();
    await page.locator(".console", { hasText: "BUILD SUCCESSFUL" }).waitFor();
  });

  await check("runs the application without Gradle", async () => {
    await openFile("ShopApplication.java");
    await page.locator(".run-button").first().click();
    await page.locator(".run-status", { hasText: "退出码 0" }).waitFor();
    await page.locator(".console", { hasText: "Order costs 33.00, paid: true" }).waitFor();
  });

  if (existsSync(junit)) {
    await check("runs the tests with the settings of the build", async () => {
      await search("OrderTest");
      await page.locator(".picker .row.selected", { hasText: "OrderTest" }).waitFor();
      await page.keyboard.press("Enter");
      await page.locator(".cm-run-gutter .run-marker").first().click();
      await page.locator(".menu button", { hasText: "运行“OrderTest”" }).first().click();
      // One of them needs the system property that the build script sets.
      await page.locator(".tests-summary", { hasText: "3 个通过" }).waitFor();
    });
  } else {
    assert.ok(!process.env.SAMPAN_REQUIRE_JUNIT, "JUnit is not in the local Maven repository");
    console.log("  left out: JUnit 5.8.2 is not in the local Maven repository");
  }

  await check("colors the version catalog", async () => {
    await search("libs.versions");
    await page.locator(".picker .row.selected", { hasText: "libs.versions.toml" }).waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".cm-content", { hasText: "junit-jupiter" }).waitFor();
    const colored = page.locator(".cm-line", { hasText: "[versions]" }).locator("span[class]");
    await colored.first().waitFor();
  });

  await check("reads a changed build script and fetches what is missing", async () => {
    const script = file("core", "build.gradle");
    writeFileSync(script, readFileSync(script, "utf8").replace("dependencies {", "dependencies {\n    implementation 'org.absent:thing:1.0'"));
    const notice = panel.locator(".notice", { hasText: "下载缺失的依赖" });
    await notice.waitFor();
    await panel.locator(".row", { hasText: "thing" }).locator(".missing").waitFor();
    await notice.locator("button").click();
    await page.locator(".console", { hasText: "Gradle was asked for: --console=plain testClasses" }).waitFor();
  });

  await check("says what it could not read and where", async () => {
    const script = file("app", "build.gradle.kts");
    writeFileSync(script, readFileSync(script, "utf8").replace("dependencies {", "dependencies {\n    implementation(computeIt())"));
    await panel.locator(".notice-toggle", { hasText: "构建文件有 1 个问题" }).click();
    const item = panel.locator(".notice-list li", { hasText: "1 个依赖由脚本算出" });
    await item.locator(".detail", { hasText: "app/build.gradle.kts" }).waitFor();
    await item.click();
    await page.locator(".cm-content", { hasText: "computeIt()" }).waitFor();
    assert.equal(await page.locator(".tab.active .tab-title").innerText(), "build.gradle.kts");
  });
}
