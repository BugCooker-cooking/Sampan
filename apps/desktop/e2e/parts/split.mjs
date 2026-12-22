import assert from "node:assert/strict";
import {readFileSync,writeFileSync} from "node:fs";

export default async function split({app,page,check,openFile,mod,file}) {
  const path = file("app/src/main/java/shop/app/ShopApplication.java");
  const order = file("core/src/main/java/shop/core/Order.java");
  const tabs = page.locator(".tabs");
  const panes = page.locator(".editor-pane");
  const chooser = page.locator(".run-box .chooser");
  const left = panes.first().locator(".cm-content");
  const right = panes.last().locator(".cm-content");
  const start = async (which, marker) => {
    await which.click();
    await page.keyboard.press(mod+"+a");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.insertText("// "+marker+"\n");
    await Promise.all([page.waitForResponse(r=>r.url().endsWith("/api/call")&&r.request().postDataJSON().method==="fs.write"),page.keyboard.press(mod+"+s")]);
  };
  await check("splits two editors and runs only the focused Java file",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await openFile("Order.java");
    await openFile("ShopApplication.java");
    await tabs.getByText("ShopApplication.java").click({button:"right"});
    await page.getByRole("menuitem",{name:"向右分屏"}).click();
    await panes.last().getByText("ShopApplication.java",{exact:true}).waitFor();
    await chooser.getByText("ShopApplication").waitFor();
    await left.click();
    await chooser.getByText("选择运行配置").waitFor();
    assert.equal(await panes.count(),2);
  });
  await check("resizes the split by keyboard and restores equal widths without moving either tab",async()=>{
    const handle = page.locator(".editor-panes > .splitter");
    const width = () => panes.first().evaluate((el)=>el.clientWidth);
    const initial = await width();
    await handle.press("Shift+ArrowRight");
    assert.ok(await width() > initial + 28);
    await handle.press("Enter");
    assert.ok(Math.abs(await width() - initial) <= 2);
    await handle.press("ArrowLeft");
    assert.ok(await width() < initial);
    await handle.dblclick();
    assert.ok(Math.abs(await width() - initial) <= 2);
    await chooser.getByText("选择运行配置").waitFor();
  });
  await check("saves each side separately and accepts a disk update in the inactive pane",async()=>{
    await start(left,"left");
    await start(right,"right");
    await chooser.getByText("ShopApplication").waitFor();
    assert.ok(readFileSync(order,"utf8").startsWith("// left"));
    assert.ok(readFileSync(path,"utf8").startsWith("// right"));
    writeFileSync(order,readFileSync(order,"utf8").replace("// left","// edited outside"));
    await left.getByText("// edited outside",{exact:true}).waitFor();
    await right.getByText("// right",{exact:true}).waitFor();
    await page.getByRole("button",{name:"向下分屏"}).click();
    await page.locator(".editor-panes.stacked").waitFor();
  });
  await check("restores a stacked layout and merges the panes without losing the selection",async()=>{
    await page.reload();
    await page.locator(".editor-panes.stacked").waitFor();
    await right.getByText("// right",{exact:true}).waitFor();
    await chooser.getByText("ShopApplication").waitFor();
    writeFileSync(order,readFileSync(order,"utf8").replace("// edited outside","// CLI after reload"));
    await left.getByText("// CLI after reload",{exact:true}).waitFor();
    await page.getByRole("button",{name:"取消分屏"}).click();
    await page.locator(".secondary").waitFor({state:"detached"});
    await left.getByText("// right",{exact:true}).waitFor();
    await tabs.getByText("Order.java").click();
    await left.getByText("// CLI after reload",{exact:true}).waitFor();
    await start(left,"again");
    assert.ok(readFileSync(order,"utf8").startsWith("// again\n// CLI after reload"));
  });
  await check("leaves space for code after moving a saved layout to a small display",async()=>{
    const viewport = page.viewportSize();
    await page.setViewportSize({width:2100,height:1400});
    await page.locator(".tool-strip button[aria-label^=数据库]").click();
    await page.locator(".strip button[aria-label='服务']").click();
    const handles = page.locator(".upper > .splitter");
    const upper = page.locator(".upper");
    const center = page.locator(".centre");
    const bottom = page.locator(".islands > .splitter");
    const dimension = (locator, axis) => locator.evaluate((el,axis) => el.getBoundingClientRect()[axis], axis);
    const leftSide = page.locator(".upper > aside").first();
    for (let i=0;i<7;i++) {
      await handles.first().press("Shift+ArrowRight");
      await handles.last().press("Shift+ArrowLeft");
      await bottom.press("Shift+ArrowUp");
    }
    const large = await dimension(leftSide,"width");
    assert.ok(large > 500);
    await page.setViewportSize({width:820,height:520});
    assert.ok(await dimension(center,"width") > 300);
    assert.ok(await dimension(upper,"height") >= 200);
    assert.ok(await dimension(page.locator(".editor-box .cm-content").first(),"width") > 100);
    await page.setViewportSize({width:2100,height:1400});
    assert.equal(await dimension(leftSide,"width"),large);
    await page.setViewportSize(viewport);
    await page.locator(".panel.services .link").waitFor();
    // Let the compositor present the restored size before --shots captures it.
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  });
}
