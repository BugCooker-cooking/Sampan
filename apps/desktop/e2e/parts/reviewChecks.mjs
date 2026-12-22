import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { homedir } from "node:os";

export default async function reviewChecks({ app, check, page, file }) {
  if (!existsSync(join(homedir(), ".m2/repository/org/junit/jupiter/junit-jupiter/5.8.2/junit-jupiter-5.8.2.jar"))) {
    assert.ok(!process.env.SAMPAN_REQUIRE_JUNIT, "JUnit 5.8.2 required");
    return;
  }
  for (const mod of ["core","app"]) {
    const pom=file(mod+"/pom.xml");
    const dep="<dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.8.2</version><scope>test</scope></dependency>";
    let contents=readFileSync(pom,"utf8");
    contents = contents.includes("</dependencies>") ? contents.replace("</dependencies>",dep+"</dependencies>") :
      contents.replace("</project>","<dependencies>"+dep+"</dependencies></project>");
    writeFileSync(pom,contents);
    const dir=mod+"/src/test/java/shop/"+mod;
    mkdirSync(file(dir), {recursive:true});
    const name=mod==="core"?"CoreCheckTest":"AppCheckTest";
    writeFileSync(file(dir,name+".java"),"package shop."+mod+";\nimport shop.core.Order;\nimport org.junit.jupiter.api.Test;\n"+
      "class "+name+" {\n  @Test void related() { new Order(1).getId(); "+
      (mod==="app"?'throw new AssertionError("wrong ID token=secret123");':"")+
      " }\n  @Test void notIncluded() { throw new AssertionError(\"unrelated\"); }\n}\n");
  }
  const path=file("core/src/main/java/shop/core/Order.java");
  const panel=page.locator(".panel.activity");
  const summary=page.locator(".tests-summary");
  await check("shows one test per module and never starts code during analysis",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await page.locator(".tool-strip [aria-label=改动跟踪]").click();
    await panel.locator("[data-launch=watch]").click();
    await panel.getByText("跟踪中",{exact:true}).waitFor();
    writeFileSync(path,readFileSync(path,"utf8").replace("return id;","return id + 1;"));
    await panel.locator("[aria-label='分析本次改动关联的接口与测试']").click();
    await page.locator(".run-related",{hasText:"编译并运行 2 个关联测试"}).waitFor();
    assert.equal(await page.locator(".tests-tree").count(),0);
  });
  await check("runs affected tests together and omits unrelated failures",async()=>{
    await page.locator(".run-related").click();
    await summary.filter({hasText:"1 个通过"}).waitFor({timeout:30000});
    await summary.filter({hasText:"1 个失败"}).waitFor();
    assert.doesNotMatch(await page.locator(".tests-tree").innerText(),/notIncluded/);
  });
  await check("redacts a diagnostic, supports editing it and copies only on request",async()=>{
    await panel.locator("[aria-label='预览失败摘要']").click();
    const draft=page.locator(".modal textarea");
    const message=await draft.inputValue();
    assert.match(message,/wrong ID token=\*\*\*/);
    assert.doesNotMatch(message,/secret123|notIncluded|sampan-e2e/);
    await draft.fill("AppCheckTest.related failed");
    await page.getByRole("button",{name:"复制给 CLI"}).click();
    await page.getByText("已复制错误摘要").waitFor();
    assert.equal(await page.evaluate(()=>navigator.clipboard.readText()),"AppCheckTest.related failed");
  });
  await check("reruns the same multi-module selection",async()=>{
    const sent=page.waitForResponse(r=>r.url().endsWith("/api/call")&&r.request().postDataJSON().method==="tests.again");
    await page.getByRole("button",{name:"重新运行",exact:true}).click();
    assert((await sent).ok());
    await summary.filter({hasText:"1 个通过"}).waitFor();
    await summary.filter({hasText:"1 个失败"}).waitFor();
  });
}
