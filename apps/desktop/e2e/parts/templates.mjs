import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";

export default async function templates({app,page,check,isMac,mod,openFile,file,placeAfter}) {
  writeFileSync(file("app/src/main/java/shop/app/MyTemplates.java"),
    "package shop.app;\nclass MyTemplates {\n    void send(String title, boolean ready) {\n        \n    }\n\n}\n");
  const content = page.locator(".editor .cm-content");
  const options = page.locator(".cm-tooltip-autocomplete li");
  const expand = async (key) => {
    await page.keyboard.type(key);
    await options.locator(".cm-completionLabel",{hasText:new RegExp("^"+key.split(".").at(-1)+"$")}).first().waitFor();
    await page.keyboard.press("Tab");
  };
  await check("edits and persists a template with tab stops and detects abbreviation conflicts",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await openFile("MyTemplates.java");
    await page.keyboard.press(isMac?"Meta+Comma":"Control+Alt+s");
    await page.locator(".settings nav button",{hasText:"代码模板"}).click();
    const templates=page.locator(".templates");
    await templates.locator(".template-list").getByText("sout",{exact:true}).waitFor();
    await templates.locator("[aria-label='添加模板']").click();
    await templates.locator("input").fill("sout");
    await templates.getByText(/这个缩写已被使用/).waitFor();
    await templates.locator("input").fill("logtitle");
    await templates.locator("textarea").fill('System.out.println(${name});${0}');
  });
  await check("retains a draft across page changes, asks on Escape and accepts an explicit save",async()=>{
    const templates=page.locator(".templates");
    const nav=page.locator(".settings nav");
    await nav.getByText("快捷键",{exact:true}).click();
    const search=nav.locator("input");
    await search.fill("JDK");
    await page.keyboard.press("Escape");
    await page.locator(".template-warning").waitFor();
    assert.equal(await templates.locator("input").inputValue(),"logtitle");
    assert.equal(await templates.locator("textarea").inputValue(),'System.out.println(${name});${0}');
    await page.getByRole("button",{name:"继续编辑"}).click();
    await templates.locator("textarea").focus();
    await page.keyboard.press(mod+"+s");
    await templates.locator(".template-list").getByText("logtitle").waitFor();
  });
  await check("expands a custom Java snippet, selects its placeholder and moves to the last field",async()=>{
    await page.keyboard.press("Escape");
    await page.locator(".modal").waitFor({state:"hidden"});
    await placeAfter("boolean ready) {");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("End");
    await expand("logtitle");
    await content.getByText(/System.out.println\(name\);/).waitFor();
    await page.keyboard.type("title");
    await page.keyboard.press("Tab");
    await content.getByText(/System.out.println\(title\);/).waitFor();
    await page.keyboard.press("Escape");
  });
  await check("rewrites an expression with .sout and avoids a duplicate semicolon",async()=>{
    await placeAfter("println(title);");
    await page.keyboard.press("Enter");
    await page.keyboard.type(";");
    await page.keyboard.press("ArrowLeft");
    await expand("title.sout");
    await page.waitForFunction(()=>document.querySelector(".editor .cm-content").innerText.match(/System.out.println\(title\);/g)?.length===2);
    assert.doesNotMatch(await content.innerText(),/;;|title\.sout/);
  });
  await check("expands a boolean guard with correct block indentation",async()=>{
    await page.keyboard.press("Enter");
    await page.keyboard.type("ready.if");
    await page.keyboard.press("Tab");
    await content.getByText(/if \(ready\)/).waitFor();
    await page.keyboard.type("return;");
    await page.keyboard.press(mod+"+s");
    assert.match(await content.innerText(),/if \(ready\) \{\s+return;\s+\}/);
  });
}
