// The previews work offline. SQL is sent only after explicitly asking to run it.
import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { prepareSqlite } from "../sqlite.mjs";

const queries = `package shop.app;
import org.apache.ibatis.annotations.*;
public interface InvoiceQueries {
    String find(@Param("id") int id, @Param("name") String name);
    @Select("SELECT name FROM invoice WHERE id = #{id}")
    String read(@Param("id") long id);
}`;
const xml = `<mapper namespace="shop.app.InvoiceQueries">
    <sql id="columns">id, name</sql>
    <select id="find">
        SELECT <include refid="columns" /> FROM invoice
        <where>
            <if test="id != null"> AND id = #{id} </if>
            <if test="name != null"> AND name = #{name} </if>
        </where>
    </select>
    <select id="missing">SELECT i.misspelled FROM invoice i</select>
    <select id="unsafe">SELECT \${literal} FROM invoice</select>
    <delete id="clear">DELETE FROM invoice</delete>
</mapper>
`;

export default async function mapperPreview({ app, page, check, file, openFile, mod, placeAfter }) {
  const sqlite = prepareSqlite(app);
  writeFileSync(file("app/src/main/java/shop/app/InvoiceQueries.java"), queries);
  writeFileSync(file("app/src/main/resources/InvoiceMapper.xml"), xml);
  writeFileSync(file("app/src/main/resources/schema.sql"), "CREATE TABLE invoice(id INTEGER PRIMARY KEY, name VARCHAR(40));");
  if (sqlite) {
    writeFileSync(file("app/src/main/resources/application.yml"), "spring:\n  datasource:\n    url: jdbc:sqlite:${shop.file:shop.db}\n");
    writeFileSync(file("shop.db"), "");
  }
  const calls = [];
  page.on("request", (request) => {
    if (request.url().endsWith("/api/call") && request.method() === "POST") calls.push(request.postDataJSON().method);
  });
  const modal = page.locator(".modal");
  const preview = page.locator(".mapper-preview");
  const previewSql = preview.locator(".cm-content");
  const show = page.locator(".mapper-open");
  const submit = modal.locator("footer .primary");
  const pick = preview.getByRole("combobox", { name: "映射语句" });
  const panel = page.locator(".databases");
  const table = panel.locator(".db-table", { has: page.getByText("invoice", { exact: true }) });
  await check("marks an unknown column against a local script and opens the XML preview by keyboard", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("InvoiceMapper.xml");
    await page.locator(".cm-lintRange-warning", { hasText: "misspelled" }).waitFor();
    await placeAfter("SELECT");
    await page.keyboard.press(`${mod}+Enter`);
    await previewSql.filter({ hasText: "FROM invoice" }).waitFor();
    assert.ok(await submit.isDisabled());
    assert.equal(await preview.locator(".mapper-param").count(), 2);
  });
  await check("simulates a branch and keeps apostrophes inside a string", async () => {
    await preview.getByLabel("id != null").uncheck();
    await preview.getByRole("textbox", { name: "name", exact: true }).fill("O'Neil");
    await previewSql.filter({ hasText: "O''Neil" }).waitFor();
    assert.doesNotMatch(await previewSql.innerText(), /#\{id\}/);
    await page.keyboard.press("Enter");
    assert.ok(await preview.isVisible());
    assert.ok(!calls.includes("database.execute") && !calls.includes("database.connect"));
  });
  await check("refuses raw substitution and links a warning back to the original column", async () => {
    await pick.selectOption({ label: "SELECT · unsafe" });
    await preview.getByText(/原始 SQL 替换/).waitFor();
    assert.ok(await submit.isDisabled());
    await pick.selectOption({ label: "SELECT · missing" });
    await preview.locator(".mapper-warnings button", { hasText: "misspelled" }).click();
    await preview.waitFor({ state: "hidden" });
    assert.ok(!calls.includes("database.openConsole"));
  });
  await check("offers the same preview for an annotated Java method", async () => {
    await openFile("InvoiceQueries.java");
    await placeAfter("String read");
    await show.click();
    await previewSql.filter({ hasText: "SELECT name" }).waitFor();
    await preview.getByRole("textbox", { name: "id", exact: true }).fill("7");
    await previewSql.filter({ hasText: "= 7" }).waitFor();
    assert.ok(!calls.includes("database.execute") && !calls.includes("database.connect"));
    await page.keyboard.press("Escape");
  });
  await check("resolves a Java mapper method to its XML and navigates to the statement", async () => {
    await placeAfter("String find");
    await page.keyboard.press(`${mod}+Enter`);
    await previewSql.filter({ hasText: "SELECT id, name" }).waitFor();
    await preview.locator(".mapper-linked", { hasText: "InvoiceMapper.xml" }).click();
    await page.locator(".tab.active .tab-title", { hasText: "InvoiceMapper.xml" }).waitFor();
    assert.ok(!calls.includes("database.execute") && !calls.includes("database.connect"));
  });
  if (!sqlite) return;
  await check("sets up an isolated local database", async () => {
    await page.locator(".strip button[aria-label^=数据库]").click();
    const source = panel.locator(".db-source").first();
    await source.dblclick();
    await panel.getByText("没有表").waitFor();
    await source.hover();
    await source.locator(".db-action").click();
    await page.locator(".editor-box .cm-content").click();
    await page.keyboard.insertText("CREATE TABLE invoice(id INTEGER PRIMARY KEY, name VARCHAR(40));\nINSERT INTO invoice VALUES(7, 'Example');");
    await page.locator(".grid-bar button[aria-label='执行全部语句']").click();
    await page.locator(".sql-log", { hasText: "影响 1 行" }).waitFor();
    await table.waitFor();
  });
  await check("runs the filled statement only on demand in the console", async () => {
    await openFile("InvoiceQueries.java");
    await placeAfter("String read");
    await show.click();
    await preview.getByRole("textbox", { name: "id", exact: true }).fill("7");
    await submit.click();
    await page.locator(".grid:visible .grid-cell", { hasText: "Example" }).first().waitFor();
  });
  await check("retains the DELETE without WHERE confirmation before execution", async () => {
    await openFile("InvoiceMapper.xml");
    await show.click();
    await pick.selectOption({ label: "DELETE · clear" });
    await previewSql.filter({ hasText: "DELETE FROM invoice" }).waitFor();
    const before = calls.filter((method) => method === "database.execute").length;
    await submit.click();
    await modal.getByText(/没有 WHERE/).waitFor();
    await page.keyboard.press("Escape");
    assert.equal(calls.filter((method) => method === "database.execute").length, before);
  });
  const generate = async () => {
    await table.click({ button: "right" });
    await page.locator(".menu button", { hasText: "生成实体类" }).click();
    await modal.getByLabel("同时生成 MyBatis 接口和 XML").check();
    await modal.locator(".entity-files-list button", { hasText: "InvoiceMapper.xml" }).click();
    await modal.locator(".cm-content", { hasText: "resultMap" }).waitFor();
  };
  const outputs = [];
  await check("previews all three generated files without touching the project", async () => {
    await generate();
    for (const button of await modal.locator(".entity-files-list button").all()) outputs.push(await button.getAttribute("title"));
    assert.equal(outputs.length, 3);
    assert.ok(outputs.every((p) => !existsSync(p)));
  });
  await check("creates one matching entity, mapper and XML group", async () => {
    await submit.click();
    await modal.waitFor({ state: "hidden" });
    assert.ok(outputs.every((p) => existsSync(p)));
    assert.match(readFileSync(outputs[1], "utf8"), /interface InvoiceMapper/);
    assert.match(readFileSync(outputs[2], "utf8"), /WHERE id = #\{id\}/);
  });
  await check("prevents a second generation from overwriting existing files", async () => {
    await generate();
    await modal.getByText(/有同名文件/).waitFor();
    assert.ok(await submit.isDisabled());
  });
  await check("undo from the generated tab removes the whole unedited group", async () => {
    await page.keyboard.press("Escape");
    await page.locator(".editor-box .cm-content").click();
    await page.keyboard.press(`${mod}+z`);
    await page.locator(".toast-text", { hasText: "已全部恢复原样" }).waitFor();
    assert.ok(outputs.every((p) => !existsSync(p)));
  });
}
