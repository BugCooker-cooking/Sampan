import assert from "node:assert/strict";
export default async function keymap({app,page,check,isMac}) {
  const open = async () => {
    await page.keyboard.press(isMac?"Meta+Comma":"Control+Alt+s");
    await page.locator(".settings nav button",{hasText:"快捷键"}).click();
  };
  const row=page.locator('[data-binding="localHistory"]');
  const edit=async()=>row.locator(".key-edit").click();
  const assign=async()=>{
    await Promise.all([page.waitForResponse(r=>r.url().endsWith("/api/call")&&r.request().postDataJSON().method==="settings.keymap"),row.locator(".button.primary").click()]);
  };
  await check("shows a conflict without executing the old shortcut",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await open();
    await edit();
    await page.keyboard.press("Shift+F6");
    await row.getByText(/已用于.*重命名/).waitFor();
    await page.keyboard.press("Escape");
    await row.locator(".key-edit").waitFor();
  });
  await check("records an unassigned shortcut and restores its default",async()=>{
    await edit();
    await page.keyboard.press("Alt+Shift+KeyH");
    await assign();
    await row.locator("kbd",{hasText:"H"}).waitFor();
    await page.keyboard.press("Escape");
    await page.keyboard.press("Alt+Shift+KeyH");
    await page.locator(".local-history").waitFor();
    await page.keyboard.press("Escape");
    await open();
    await row.locator('[aria-label="恢复默认快捷键"]').click();
    await assign();
    await row.getByText("未分配").waitFor();
    assert.equal(await row.locator("kbd").count(),0);
  });
}
