// Real preview, resolution, disk write, edit buffer and undo for each operation.
import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";

export default async function revise({ app, page, file, check, mod, isMac, openFile, placeAfter, lines, search }) {
  const src = file("core/src/main/java/shop/core/Tags.java");
  const user = file("app/src/main/java/shop/app/TagUser.java");
  const next = file("core/src/main/java/shop/domain/Tags.java");
  const tags = "package shop.core;\n\npublic class Tags {\n    private int discarded = 0;\n\n    public static String tag(String prefix, int code) {\n        return prefix + code;\n    }\n}\n";
  const uses = 'package shop.app;\nimport shop.core.Tags;\nclass TagUser {\n    String use(int n) {\n        return Tags.tag("编号", n);\n    }\n}\n';
  writeFileSync(src, tags);
  writeFileSync(user, uses);
  const read = (path) => readFileSync(path, "utf8");
  const dialog = page.locator(".modal");
  const button = (name) => dialog.getByRole("button", { name, exact: true });
  const toast = (text) => page.locator(".toast", { hasText: text });
  const undo = async () => {
    await page.keyboard.press(mod + "+z");
    await toast("已全部恢复原样").waitFor();
    assert.equal(read(src), tags);
    assert.equal(read(user), uses);
  };
  const safe = () => page.keyboard.press(isMac ? "Meta+Delete" : "Alt+Delete");

  await check("changes a Java signature starting from its use in another module", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("TagUser.java");
    await placeAfter("Tags.ta");
    await page.keyboard.press(mod + "+F6");
    await button("下移参数").first().click();
    await dialog.getByLabel("名称", { exact: true }).first().fill("number");
    await button("添加参数").click();
    const name = dialog.getByLabel("名称", { exact: true }).last();
    const literal = dialog.getByLabel("调用时的默认值");
    await literal.waitFor();
    assert.ok(await name.evaluate((field) => field === document.activeElement));
    await page.keyboard.type("suffix");
    await page.keyboard.press("Tab");
    assert.ok(await literal.evaluate((field) => field === document.activeElement));
    await literal.fill('"!"');
    assert.equal(await name.inputValue(), "suffix");
    assert.equal(await literal.inputValue(), '"!"');
    assert.equal(read(src), tags);
  });
  await check("previews both files with a real diff and does not write before confirmation", async () => {
    await button("预览更改").click();
    await dialog.locator(".revise-diff nav button", { hasText: "Tags.java" }).click();
    await dialog.locator(".code-view", { hasText: "int number" }).waitFor();
    assert.equal(await dialog.locator(".revise-diff nav button").count(), 2);
    assert.equal(read(user), uses);
  });
  await check("applies and undoes declaration, bound names and call-site arguments as one step", async () => {
    // Check at dialog removal, before the next animation frame can mask
    // a lost first keystroke when the submit button becomes disabled.
    await page.evaluate(() => {
      const observer = new MutationObserver(() => {
        if (document.querySelector(".modal")) return;
        window.editorFocusedOnClose = !!document.activeElement?.closest(".editor .cm-content");
        observer.disconnect();
      });
      observer.observe(document.body, { childList:true, subtree:true });
    });
    await button("应用重构").click();
    await toast("已更新 2 个文件").waitFor();
    assert.equal(await page.evaluate(() => window.editorFocusedOnClose), true);
    assert.match(read(src), /int number, String prefix, String suffix/);
    assert.match(read(user), /Tags\.tag\(n, "编号", "!"\)/);
    assert.doesNotMatch(await lines(), /Tags\.tag\(prefix:n/);
    await page.locator(".editor .cm-hint", { hasText: "suffix:" }).waitFor();
    await undo();
  });
  await check("blocks safe deletion of an in-use type and links to the referring code", async () => {
    await openFile("Tags.java");
    await placeAfter("class Ta");
    await safe();
    await dialog.getByText(/仍有引用/).waitFor();
    assert.equal(await button("确认删除").count(), 0);
    assert.ok((await dialog.locator(".revise-places button").count()) > 0);
    assert.equal(read(src), tags);
  });
  await check("moves a class across packages and shows where it will go", async () => {
    await page.keyboard.press("Escape");
    await page.keyboard.press("F6");
    await dialog.getByLabel("目标包").fill("shop.domain");
    await page.keyboard.press("Enter");
    await dialog.locator(".revise-diff nav button", { hasText: "Tags.java" }).click();
    await dialog.locator(".revise-path", { hasText: /shop[\/\\]domain/ }).waitFor();
    assert.ok(!existsSync(next));
  });
  await check("keeps the editor linked to the new path and restores the original on undo", async () => {
    await button("应用重构").click();
    await toast("已更新 2 个文件").waitFor();
    assert.ok(existsSync(next) && !existsSync(src));
    assert.match(await lines(), /package shop.domain;/);
    assert.match(read(user), /import shop.domain.Tags;/);
    await undo();
    assert.ok(!existsSync(next));
  });
  await check("inspects unused private members on demand and navigates to the declaration", async () => {
    await search("查找未使用的私有成员");
    await page.locator(".picker .row.selected", { hasText: "查找未使用" }).waitFor();
    await page.keyboard.press("Enter");
    await page.locator(".picker .row", { hasText: "discarded" }).click();
    await page.locator(".picker").waitFor({ state: "hidden" });
    await page.locator(".editor .cm-content:focus").waitFor();
    await safe();
    await button("确认删除").waitFor();
    assert.equal(read(src), tags);
  });
  await check("deletes exactly the unused member and offers an undo", async () => {
    await button("确认删除").click();
    await toast("已删除 discarded").waitFor();
    assert.equal(read(src), tags.replace("    private int discarded = 0;\n", ""));
    await toast("已删除 discarded").getByText("撤销", { exact: true }).click();
    await toast("已全部恢复原样").waitFor();
    assert.equal(read(src), tags);
  });
}
