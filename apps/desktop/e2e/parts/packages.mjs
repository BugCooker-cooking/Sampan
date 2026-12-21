import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

export default async function packages({ app, page, check, file, mod, isMac }) {
  const pom = file("app", "pom.xml");
  const original = readFileSync(pom, "utf8");
  const dialog = page.locator(".packages");
  const add = (text) => dialog.getByRole("button", { name: text, exact: true }).click();
  const field = (label) => dialog.locator(".form-row", { hasText: label }).locator("input,select");
  const primary = page.locator(".modal footer .primary");
  const show = async () => {
    await page.keyboard.press(isMac ? "Meta+Semicolon" : "Control+Alt+Shift+s");
    await dialog.locator("aside button", { hasText: "app/pom.xml" }).click();
    await dialog.locator(".package-entries button", { hasText: "shop:shop-core" }).waitFor();
  };
  await check("lists the direct declarations of one module", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await show();
  });
  await check("previews a scoped dependency without writing", async () => {
    await add("添加依赖");
    await field("依赖坐标").fill("org.example:reports:1.2.3");
    await field("作用域").selectOption("test");
    await primary.click();
    await dialog.locator(".package-preview .added", { hasText: "<scope>test</scope>" }).waitFor();
    assert.equal(readFileSync(pom, "utf8"), original);
  });
  await check("applies and undoes the dependency as one edit", async () => {
    await primary.click();
    await dialog.waitFor({ state: "detached" });
    await page.locator(".editor .cm-content", { hasText: "reports" }).waitFor();
    await page.keyboard.press(`${mod}+z`);
    await page.keyboard.press(`${mod}+s`);
    await page.waitForFunction(() => !document.querySelector(".editor .cm-content")?.textContent.includes("reports"));
    for (let i = 0; i < 40 && readFileSync(pom, "utf8") !== original; i++) await page.waitForTimeout(50);
    assert.equal(readFileSync(pom, "utf8"), original);
  });
  await check("adds a repository after reviewing the generated XML", async () => {
    await show();
    await dialog.getByRole("radio", { name: "仓库" }).click();
    await add("添加仓库");
    await field("仓库 ID").fill("releases");
    await field("仓库地址").fill("https://packages.example.org/releases/");
    await primary.click();
    await dialog.locator(".package-preview .added", { hasText: "<id>releases</id>" }).waitFor();
    await primary.click();
    await page.locator(".editor .cm-content", { hasText: "packages.example.org" }).waitFor();
    for (let i = 0; i < 40 && !readFileSync(pom, "utf8").includes("<id>releases</id>"); i++) await page.waitForTimeout(50);
    assert.match(readFileSync(pom, "utf8"), /<id>releases<\/id>/);
  });
}
