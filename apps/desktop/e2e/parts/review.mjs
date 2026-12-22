import assert from "node:assert/strict";
import { realpathSync, readFileSync, writeFileSync, existsSync, unlinkSync } from "node:fs";

export default async function review({ app, page, file, check }) {
  const path = file("core/src/main/java/shop/core/Review.java");
  const text = (a,b) => "package shop.core;\r\nclass Review {\r\n  int a = "+a+";\r\n  String name;\r\n  int b = "+b+";\r\n}\r\n";
  const panel = page.locator(".panel.activity");
  const actions = page.locator(".review-actions");
  const choose = async (button, label) => {
    await button.getByText(label,{exact:true}).click();
    await page.locator(".modal").getByRole("button",{name:label,exact:true}).click();
    await page.locator(".modal").waitFor({state:"hidden"});
  };
  writeFileSync(path, text(1,2));
  await check("previews two disjoint hunks and their exact line numbers",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await panel.locator("[data-launch=watch]").click();
    await panel.getByText("跟踪中",{exact:true}).waitFor();
    writeFileSync(path,text(11,22));
    await actions.locator("select").waitFor();
    assert.equal(await actions.locator("option").count(),2);
    await actions.locator("select").selectOption("1");
    await page.locator(".status-bar .place",{hasText:"5:1"}).waitFor();
    await actions.locator("select").selectOption("0");
    await page.locator(".status-bar .place",{hasText:"3:1"}).waitFor();
  });
  await check("opens the matching diff from the source gutter",async()=>{
    await page.locator(".diff-bar [aria-label='打开文件']").click();
    await page.locator(".cm-review-gutter .review-mark").nth(1).click();
    await actions.getByText("撤销此段").waitFor();
    assert.equal(await actions.locator("select").inputValue(),"1");
    await actions.locator("select").selectOption("0");
  });
  await check("keeps just one hunk without changing the file on disk", async()=>{
    await choose(actions,"保留此段");
    await actions.locator("select").waitFor({state:"hidden"});
    await actions.getByText("撤销文件改动").waitFor();
    assert.equal(readFileSync(path,"utf8"),text(11,22));
    assert.equal(await panel.locator(".activity-file .activity-counts").textContent(),"+1−1");
  });
  await check("restores the other edit and uses that version for later reviews",async()=>{
    await choose(actions,"撤销文件改动");
    await panel.locator(".activity-file").waitFor({state:"hidden"});
    assert.equal(readFileSync(path,"utf8"),text(11,2));
    writeFileSync(path,text(11,23));
    await panel.locator(".activity-review",{hasText:"Review.java"}).click();
    await actions.getByText("撤销文件改动").waitFor();
    assert.equal(await actions.locator("select").count(),0);
    await panel.locator("button[aria-label^=结束跟踪]").click();
    await panel.getByText("跟踪已结束").waitFor();
  });
  await check("refuses a stale frozen review and preserves the later editor content", async()=>{
    app.expectRefusal("activity.decide",realpathSync.native(path),"conflict");
    writeFileSync(path,text(11,24));
    await choose(actions,"撤销文件改动");
    await page.getByText(/文件或审查版本已变化/).waitFor();
    assert.equal(readFileSync(path,"utf8"),text(11,24));
  });
  await check("can restore deleted files, move additions to trash and undo the remaining session together",async()=>{
    await panel.locator("button[aria-label^=清除本次]").click();
    await panel.locator("[data-launch=watch]").click();
    await panel.getByText("跟踪中",{exact:true}).waitFor();
    app.expectRefusal("fs.read",realpathSync.native(path),"notFound");
    unlinkSync(path);
    writeFileSync(file("new-draft.txt"),"created by external program");
    await panel.locator(".activity-file").nth(1).waitFor();
    await choose(panel.locator(".review-all"),"全部撤销");
    await panel.locator(".activity-file").first().waitFor({state:"hidden"});
    assert.equal(readFileSync(path,"utf8"),text(11,24));
    assert(!existsSync(file("new-draft.txt")));
  });
}
