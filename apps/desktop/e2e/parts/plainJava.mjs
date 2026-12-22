// Run and debug a Java file in an ordinary folder, exactly as an agent may
// leave it. These files live in the test driver's disposable project copy.
import assert from "node:assert/strict";
import { mkdirSync, readdirSync, unlinkSync, writeFileSync } from "node:fs";

export default async function plainJava({ app, page, check, file, openFile, isMac }) {
  for (const name of ["pom.xml", "core/pom.xml", "app/pom.xml"]) unlinkSync(file(name));
  const src = "小例子 & demos/src/demo";
  const helper = file(src, "Helper.java");
  const greet = (message) => writeFileSync(helper, `package demo; class Helper { static String greet() { return ${message}; } }`);
  mkdirSync(file(src), { recursive: true });
  writeFileSync(file(src, "Demo.java"), `package demo;
class Alternate { public static void main(String[] args) { System.out.println("alternate"); } }
public class Demo {
    public static void main(String[] args) {
        System.out.println(Helper.greet());
    }
}
`);
  greet('"Plain project"');
  const original = readdirSync(app.folder, { recursive: true }).sort();
  const run = page.locator(".run-box .run-button").first();
  const output = (line) => page.locator(".console", { hasText: line }).waitFor();
  await check("compiles only the selected plain Java program with its helper", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Demo.java");
    await page.locator(".run-box .chooser", { hasText: "Demo" }).waitFor();
    await run.click();
    await output("Plain project");
    await page.locator(".run-status", { hasText: "退出码 0" }).waitFor();
  });
  await check("reports errors in referenced sources and never launches stale classes", async () => {
    greet("missingMethod()");
    await run.click();
    await output("编译失败");
    assert.equal(await page.locator(".console", { hasText: "Plain project" }).count(), 0);
    greet('"Edited helper"');
    await run.click();
    await output("Edited helper");
  });
  await check("hits a breakpoint in a plain Java file without writing to the project", async () => {
    await page.locator(".editor .cm-lineNumbers .cm-gutterElement", { hasText: /^5$/ }).click();
    await page.locator(".cm-lineNumbers .breakpoint").first().waitFor();
    await page.locator(".run-box .debug-button").click();
    await page.locator(".editor .cm-line.cm-stop-line", { hasText: "Helper.greet()" }).waitFor();
    await page.keyboard.press(isMac ? "Meta+Alt+r" : "F9");
    await page.locator(".debug .run-status", { hasText: "退出码 0" }).waitFor();
    assert.deepEqual(readdirSync(app.folder, { recursive: true }).sort(), original);
  });
}
