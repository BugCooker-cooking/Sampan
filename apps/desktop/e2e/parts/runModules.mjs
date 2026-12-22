// Projects can have identically named entry points in independent modules.
import assert from "node:assert/strict";
import { mkdirSync, realpathSync, writeFileSync } from "node:fs";

export default async function runModules({ app, page, check, openFile, file }) {
  for (const [module, name] of [["app", "AppExample"], ["core", "CoreExample"]]) {
    const dir = module + "/src/main/java/demo";
    mkdirSync(file(dir), { recursive: true });
    writeFileSync(file(dir, name + ".java"), `package demo;
public class ${name} {}
class Shared {
    public static void main(String[] args) { System.out.println("hello from ${module}"); }
}
`);
  }
  const chooser = page.locator(".run-box .chooser");
  const run = page.locator(".run-box .run-button").first();
  const output = async (module) => {
    await page.locator(".console", { hasText: "hello from " + module }).waitFor();
    await page.locator(".run-status", { hasText: "退出码 0" }).waitFor();
  };
  await check("launches the active file when two modules define demo.Shared", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    for (const [name, module] of [["CoreExample", "core"], ["AppExample", "app"]]) {
      await openFile(name + ".java");
      await chooser.getByText("Shared", { exact: true }).waitFor();
      assert.equal(await chooser.getAttribute("title"), "当前文件 · shop-" + module + " · demo.Shared");
      await run.click();
      await output(module);
    }
  });
  const dialog = page.locator(".configs");
  const source = dialog.getByRole("combobox", { name: "主类源文件" });
  await check("keeps the selected source in the configuration editor", async () => {
    await chooser.click();
    await page.locator(".run-box .menu").getByText("编辑配置…").click();
    await source.locator("option").nth(2).waitFor({ state: "attached" });
    assert.equal(realpathSync(await source.inputValue()), realpathSync(file("app/src/main/java/demo/AppExample.java")));
    await dialog.locator(".configs-head input").fill("App entry");
  });
  await check("offers the other module beside a saved configuration for the same class", async () => {
    await page.locator(".modal footer button", { hasText: /^保存$/ }).click();
    await chooser.getByText("App entry").waitFor();
    await page.locator(".tab-title", { hasText: "CoreExample.java" }).click();
    await page.locator(".cm-run-gutter .run-marker").first().waitFor();
    await chooser.click();
    const menu = page.locator(".run-box .menu");
    assert.deepEqual(await menu.locator("[role=menuitemradio] .menu-label").allTextContents(), ["App entry", "Shared"]);
    await menu.getByText("Shared", { exact: true }).click();
    await chooser.getByText("Shared", { exact: true }).waitFor();
    await run.click();
    await output("core");
  });
}
