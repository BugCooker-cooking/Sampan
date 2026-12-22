import assert from "node:assert/strict";
import {readFileSync, writeFileSync, unlinkSync} from "node:fs";

export default async function workspace({app,page,check,openFile,placeAfter,mod,file}) {
  const path = file("core/src/main/java/shop/core/Order.java");
  const original = readFileSync(path,"utf8");
  const tab = (name) => page.locator(".tab-title",{hasText:name});
  const content = page.locator(".editor-box .cm-content");
  const modal = page.locator(".local-history");
  const history = async () => {
    await tab("Order.java").click({button:"right"});
    await page.getByRole("menuitem",{name:"本地历史记录"}).click();
    await modal.locator(".history-diff .cm-editor").waitFor();
  };
  const reopen = async () => {
    await page.locator(".chooser.project").click();
    await page.locator(".menu button",{hasText:"关闭项目"}).click();
    await page.locator(".editor").waitFor({state:"detached"});
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
  };
  await check("keeps a previous version locally before an IDE save",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await openFile("ShopApplication.java");
    await openFile("Order.java");
    await placeAfter("public class Order {");
    await page.keyboard.insertText("\n    // temporary edit");
    await Promise.all([page.waitForResponse(r=>r.url().endsWith("/api/call") && r.request().postDataJSON().method==="fs.write"),page.keyboard.press(mod+"+s")]);
    await history();
    await modal.locator(".history-items strong",{hasText:"Order.java"}).waitFor();
    assert.match(readFileSync(path,"utf8"),/temporary edit/);
  });
  await check("restores from local history, then offers the replaced version",async()=>{
    await page.locator(".modal footer .primary").click();
    await content.getByText("// temporary edit",{exact:true}).waitFor({state:"detached"});
    assert.equal(readFileSync(path,"utf8"),original);
    await history();
    assert.equal(await modal.locator(".history-items strong").count(),2);
    await page.keyboard.press("Escape");
  });
  await check("reopens the selected tab, its caret, folded ranges and side panel",async()=>{
    await placeAfter("public class Order {");
    await page.locator(".cm-foldGutter .fold-marker.open").last().click({force:true});
    await page.locator(".cm-foldPlaceholder").first().waitFor();
    const at = await page.locator(".status-bar .place").innerText();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await reopen();
    await page.locator(".activity").waitFor();
    await page.locator(".tab.active .tab-title",{hasText:"Order.java"}).waitFor();
    assert.deepEqual(await page.locator(".tab-title").allTextContents(),["ShopApplication.java","Order.java"]);
    await page.locator(".cm-foldPlaceholder").first().waitFor();
    assert.equal(await page.locator(".status-bar .place").innerText(),at);
  });
  await check("skips missing tabs and stale folds after external changes",async()=>{
    await page.locator(".chooser.project").click();
    await page.locator(".menu button",{hasText:"关闭项目"}).click();
    await page.locator(".editor").waitFor({state:"detached"});
    unlinkSync(file("app/src/main/java/shop/app/ShopApplication.java"));
    writeFileSync(path, "package shop.core;\npublic class Order {}\n");
    await app.open();
    await content.getByText(/public class Order/).waitFor();
    assert.equal(await page.locator(".cm-foldPlaceholder").count(),0);
    assert.equal(await page.locator(".tab-title").count(),1);
  });
}
