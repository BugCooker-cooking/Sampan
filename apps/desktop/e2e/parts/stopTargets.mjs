import assert from "node:assert/strict";
import {writeFileSync} from "node:fs";
export default async function stopTargets({app,file,page,check,openFile}) {
  for (const name of ["ApiService","WorkerService"]) writeFileSync(file("app/src/main/java/shop/app/"+name+".java"),
    'package shop.app; public class '+name+' { public static void main(String[] args) throws Exception { System.out.println("started '+name+'"); System.out.println("'+(name==="ApiService" ? "Tomcat started on port 8999 (http) " : "Netty started on port 9010 (http)")+'"); Thread.sleep(90000); } }');
  const start = async(name) => {
    await openFile(name+".java");
    await page.locator(".run-box .chooser",{hasText:name}).waitFor();
    await page.locator(".run-box .run-button").first().click();
    await page.locator(".console",{hasText:"started "+name}).waitFor();
  };
  const stop = page.locator(".run-box .stop-button");
  await check("offers explicit process targets when two services run",async()=>{
    await app.open();
    await page.locator(".status-bar",{hasText:"个类"}).waitFor();
    await start("ApiService");
    await start("WorkerService");
  });
  const services = page.locator(".strip button[aria-label='服务']");
  const list = page.locator(".service-list");
  const api = list.locator(".service-row", {hasText:"ApiService"});
  const worker = list.locator(".service-row", {hasText:"WorkerService"});
  await check("follows real process output, selects by keyboard and shows only reported ports",async()=>{
    await services.click();
    await api.getByText("8999").waitFor();
    await worker.getByText("9010").waitFor();
    await worker.click();
    await page.keyboard.press("ArrowUp");
    await page.locator(".service-url",{hasText:"http://127.0.0.1:8999/"}).waitFor();
    await page.locator(".service-detail .console",{hasText:"started ApiService"}).waitFor();
  });
  await check("opens only the selected service in the HTTP editor without sending a request",async()=>{
    let sent = false;
    const watch = (r) => { if(r.url().endsWith("/api/call") && r.postDataJSON()?.method==="spring.request") sent=true; };
    page.on("request",watch);
    await page.locator(".services [aria-label='在 HTTP 客户端打开']").click();
    await page.locator(".spring-work .spring-url").waitFor();
    assert.equal(await page.locator(".spring-url").inputValue(),"http://127.0.0.1:8999/");
    assert.equal(sent,false);
    page.off("request",watch);
    await page.locator(".tab-title",{hasText:"WorkerService.java"}).click();
  });
  await check("restarts one process without losing the services panel",async()=>{
    const pid = await api.locator("small").textContent();
    const other = await worker.locator("small").textContent();
    await page.locator(".services [aria-label='重新运行']").click();
    await page.waitForFunction((pid) => {
      const row = [...document.querySelectorAll(".service-row")].find(e=>e.textContent.includes("ApiService"));
      return row && row.textContent.includes("8999") && row.querySelector("small").textContent !== pid;
    },pid);
    assert.equal(await worker.locator("small").textContent(),other);
    await worker.click();
    await stop.click();
    const menu = page.locator(".menu");
    await menu.getByText("停止 ApiService").waitFor();
    await menu.getByText("停止 WorkerService").waitFor();
    assert.equal(await menu.getByText(/PID /).count(),2);
  });
  await check("stops only the chosen service and names the last one",async()=>{
    await page.getByText("停止 ApiService").click();
    await page.getByRole("button",{name:"停止 WorkerService",exact:true}).waitFor();
    await page.locator(".console",{hasText:"started WorkerService"}).waitFor();
    await page.locator(".services [aria-label='停止']").click();
    await page.waitForFunction(()=>document.querySelector(".run-box .stop-button").disabled);
  });
  await check("links a JVM failure to JDK settings", async () => {
    writeFileSync(file("app/src/main/java/shop/app/ApiService.java"), 'package shop.app; public class ApiService { public static void main(String[] args) { throw new UnsupportedClassVersionError("runtime"); } }');
    await page.locator(".strip button[aria-label='运行']").click();
    await openFile("ApiService.java");
    await page.locator(".cm-content",{hasText:"UnsupportedClassVersionError"}).waitFor();
    await page.locator(".run-box .run-button").first().click();
    await page.locator(".run-issue",{hasText:"Java 版本不兼容"}).getByText("JDK",{exact:true}).click();
    await page.locator(".settings nav button.active",{hasText:"JDK"}).waitFor();
  });
}
