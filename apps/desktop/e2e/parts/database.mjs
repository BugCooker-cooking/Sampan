// Databases, from the line in `application.yml` to a changed row and a class for
// it. The driver for SQLite has to be on this computer, because nothing is
// downloaded here. Without it there is nothing to walk through.

import assert from "node:assert/strict";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";

const TABLES = `create table customer (id integer primary key, name varchar(20) not null unique, level int default 1);
create table orders (id integer primary key, customer_id int not null references customer (id), total decimal(10, 2), note text);
insert into customer values (1, '张三', 1), (2, 'O''Neil', 5), (3, 'Li Si', null);
insert into orders values (10, 1, 9.5, null), (11, 1, 20, 'fast'), (12, 2, 1, '😀');
`;

/** The driver, wherever it is. */
function findDriver() {
  const below = (folder, depth) => {
    if (!existsSync(folder)) return undefined;
    const entries = readdirSync(folder, { withFileTypes: true });
    const jar = entries.find((e) => /^sqlite-jdbc-[\d.]+\.jar$/.test(e.name));
    if (jar) return join(folder, jar.name);
    for (const entry of depth > 0 ? entries.filter((e) => e.isDirectory()) : []) {
      const found = below(join(folder, entry.name), depth - 1);
      if (found) return found;
    }
  };
  return below(join(homedir(), ".m2/repository/org/xerial/sqlite-jdbc"), 1) ?? below("/Applications/Android Studio.app/Contents/plugins/android/lib", 0);
}

export default async function database({ app, page, check, file, mod }) {
  const driver = findDriver();
  if (!driver) {
    assert.ok(!process.env.SAMPAN_REQUIRE_JDBC, "SAMPAN_REQUIRE_JDBC is set, but there is no driver for SQLite");
    console.log("skipped: there is no driver for SQLite on this computer");
    return;
  }
  // It goes where Sampan keeps those that it downloads.
  const version = /([\d.]+)\.jar$/.exec(driver)[1];
  const place = join(app.tmp, "sampan/data/drivers/org/xerial/sqlite-jdbc", version);
  mkdirSync(place, { recursive: true });
  copyFileSync(driver, join(place, basename(driver)));
  writeFileSync(file("app/src/main/resources/application.yml"), "spring:\n  datasource:\n    url: jdbc:sqlite:${shop.file:shop.db}\n");
  writeFileSync(file("shop.db"), "");
  const before = readdirSync(file(".")).sort();

  const panel = page.locator(".databases");
  const modal = page.locator(".modal");
  const source = panel.locator(".db-source").first();
  const table = (name) => panel.locator(".db-table", { has: page.getByText(name, { exact: true }) });
  const cell = (row, column) => page.locator(`.grid:visible .grid-row[aria-rowindex="${row}"] .grid-cell`).nth(column);
  const menu = (name) => page.locator(".menu button", { hasText: name }).first();
  const bar = (label) => page.locator(`.grid-bar button[aria-label="${label}"]`);
  const shown = () => page.locator(".grid:visible .grid-row").evaluateAll((rows) => rows
    .sort((a, b) => a.getAttribute("aria-rowindex") - b.getAttribute("aria-rowindex"))
    .map((row) => [...row.querySelectorAll(".grid-cell")].map((c) => c.textContent)));
  /** Waits until the table shows this. */
  const shows = async (expected) => {
    for (let i = 0; i < 60 && JSON.stringify(await shown()) !== JSON.stringify(expected); i++) await page.waitForTimeout(100);
    assert.deepEqual(await shown(), expected);
  };
  const content = page.locator(".editor-box .cm-content");
  /** Puts another text in the console, as if it was pasted. */
  const write = async (text) => {
    await content.click({ position: { x: 5, y: 5 } });
    await page.keyboard.press(`${mod}+a`);
    await page.evaluate((text) => {
      const data = new DataTransfer();
      data.setData("text/plain", text);
      document.querySelector(".editor-box .cm-content").dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    }, text);
  };

  await check("finds the database in the configuration", async () => {
    await app.open();
    await page.locator(".strip button[aria-label^=数据库]").click();
    await source.filter({ hasText: "SQLite" }).waitFor();
    assert.equal(await panel.locator(".db-table").count(), 0);
  });

  await check("connects, and creates tables in a console", async () => {
    await source.dblclick();
    await panel.getByText("没有表").waitFor();
    await source.hover();
    await source.locator(".db-action").click();
    await write(TABLES);
    await bar("执行全部语句").click();
    await page.locator(".sql-log", { hasText: "影响 3 行" }).waitFor();
    // What is new is in the tree, too.
    await table("orders").waitFor();
    assert.equal(await page.locator(".sql-entry.bad").count(), 0);
  });

  await check("completes what joins two tables", async () => {
    await write("");
    await page.keyboard.type("select * from orders o join customer c on o.", { delay: 20 });
    await page.locator(".cm-tooltip-autocomplete li[aria-selected]", { hasText: "customer_id = c.id" }).waitFor();
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    assert.equal(await content.innerText(), "select * from orders o join customer c on o.customer_id = c.id");
  });

  await check("completes tables and columns", async () => {
    await write("");
    await page.keyboard.type("select * from cus", { delay: 20 });
    await page.locator(".cm-tooltip-autocomplete li[aria-selected]", { hasText: "customer" }).waitFor();
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    await page.keyboard.type(" where le", { delay: 20 });
    await page.locator(".cm-tooltip-autocomplete li", { hasText: "level" }).first().waitFor();
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    await page.keyboard.type(" >= :least", { delay: 20 });
    assert.equal(await content.innerText(), "select * from customer where level >= :least");
  });

  await check("asks for values, and shows what comes back", async () => {
    await page.keyboard.press(`${mod}+Enter`);
    await modal.getByText("填写参数").waitFor();
    await modal.locator("input").fill("2");
    await page.keyboard.press("Enter");
    await shows([["2", "O'Neil", "5"]]);
  });

  await check("puts statements in order", async () => {
    await write("select id,name from customer c left join orders o on o.customer_id=c.id where level>1 and name like '%i%' ;");
    await page.keyboard.press(`${mod}+Alt+KeyL`);
    const expected = ["select id, name", "from customer c", "left join orders o on o.customer_id = c.id", "where level > 1", "  and name like '%i%';"].join("\n");
    await page.waitForFunction((text) => document.querySelector(".editor-box .cm-content").innerText === text, expected);
    // All of it is in sight.
    assert.equal(await page.locator(".editor-box .cm-scroller").evaluate((box) => box.scrollTop), 0);
    await page.keyboard.press(`${mod}+Alt+KeyL`);
    await page.locator(".toast", { hasText: "格式已经是整齐的" }).waitFor();
  });

  await check("says what is wrong, at the place where it is", async () => {
    await write("select 1;\nselect naem from customer;\nselect 3;");
    await bar("执行全部语句").click();
    await page.locator(".sql-entry.bad", { hasText: "naem" }).waitFor();
    await page.locator(".sql-log", { hasText: "后面 1 条语句没有执行" }).waitFor();
  });

  await check("warns before all rows are gone", async () => {
    await write("delete from orders;");
    await page.keyboard.press(`${mod}+Enter`);
    await modal.getByText("会删除 orders 的所有行").waitFor();
    await modal.locator("button", { hasText: "取消" }).click();
    await modal.waitFor({ state: "detached" });
  });

  await check("changes rows in a table", async () => {
    await table("customer").dblclick();
    await shows([["1", "张三", "1"], ["2", "O'Neil", "5"], ["3", "Li Si", "NULL"]]);
    await cell(1, 1).dblclick();
    await page.keyboard.press(`${mod}+a`);
    await page.keyboard.type("张小三");
    await page.keyboard.press("Enter");
    await cell(3, 0).click();
    await page.locator(".grid-edit button[title^='删除行']").click();
    await page.locator(".grid-edit button[title^='新增行']").click();
    // One is at the first column that needs a value.
    await page.keyboard.type("王五");
    await page.keyboard.press("Enter");
    await page.locator(".grid-edit .primary", { hasText: "提交 3 处修改" }).click();
    await page.locator(".toast", { hasText: "已提交 3 处修改" }).waitFor();
    // The number of the new row comes from the database, and so does its level.
    await shows([["1", "张小三", "1"], ["2", "O'Neil", "5"], ["3", "王五", "1"]]);
  });

  await check("lets one type on while rows are on their way", async () => {
    // As if the database was far away.
    const far = async (route) => {
      if (/"database\.(edit|rows)"/.test(route.request().postData() ?? "")) await new Promise((done) => setTimeout(done, 300));
      await route.continue();
    };
    await page.route("**/api/call", far);
    await cell(1, 2).click();
    await page.keyboard.type("7");
    await page.keyboard.press("Enter");
    await page.keyboard.press(`${mod}+Enter`);
    // This is not among what is being sent.
    await page.keyboard.type("8");
    await page.keyboard.press("Enter");
    await page.locator(".toast", { hasText: "已提交 1 处修改" }).waitFor();
    assert.deepEqual([await cell(1, 2).innerText(), await cell(2, 2).innerText()], ["7", "8"]);
    // And here the rows come while one is typing.
    await page.keyboard.type("9");
    await page.locator(".grid.busy").waitFor({ state: "detached" });
    assert.equal(await page.locator(".grid-input").inputValue(), "9");
    await page.keyboard.press("Enter");
    await page.locator(".grid-edit .primary", { hasText: "提交 2 处修改" }).click();
    await page.locator(".toast", { hasText: "已提交 2 处修改" }).waitFor();
    await page.locator(".grid.busy").waitFor({ state: "detached" });
    await shows([["1", "张小三", "7"], ["2", "O'Neil", "8"], ["3", "王五", "9"]]);
    // A row that is not there any more cannot keep what was typed.
    await cell(1, 0).click({ button: "right" });
    await menu("只看这个值").click();
    await cell(2, 2).click();
    await page.keyboard.type("6");
    await page.keyboard.press("Enter");
    await page.locator(".toast.bad", { hasText: "刚才改过的 1 行已不在这里" }).waitFor();
    await shows([["1", "张小三", "7"]]);
    await page.unroute("**/api/call", far);
  });

  await check("keeps a change that the database refuses", async () => {
    await cell(1, 1).click();
    await page.keyboard.type("王五");
    await page.keyboard.press("Enter");
    await page.keyboard.press(`${mod}+Enter`);
    await page.locator(".grid-trouble", { hasText: "UNIQUE" }).waitFor();
    assert.equal(await cell(1, 1).innerText(), "王五");
    await page.locator(".grid-edit button[title^='放弃全部修改']").click();
    assert.equal(await cell(1, 1).innerText(), "张小三");
  });

  await check("shows only the rows that one asks for", async () => {
    await table("orders").dblclick();
    await page.locator(".grid-name", { hasText: "customer_id" }).waitFor();
    await page.locator(".table-view .grid-filter .cm-content").click();
    await page.keyboard.type("total > 5");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Enter");
    await shows([["10", "1", "9.5", "NULL"], ["11", "1", "20", "fast"]]);
    await page.locator(".grid-name", { hasText: "total" }).locator(".grid-sort").click({ force: true });
    await page.locator(".grid-name", { hasText: "total" }).locator(".grid-sort").click({ force: true });
    await shows([["11", "1", "20", "fast"], ["10", "1", "9.5", "NULL"]]);
  });

  await check("goes to the row that a foreign key means", async () => {
    await cell(1, 1).click();
    await page.keyboard.press(`${mod}+b`);
    await page.locator(".tab.active", { hasText: "customer" }).waitFor();
    await shows([["1", "张小三", "7"]]);
  });

  await check("writes rows to a file, in the order on the screen", async () => {
    await page.locator(".tab", { hasText: "orders" }).click();
    await shows([["11", "1", "20", "fast"], ["10", "1", "9.5", "NULL"]]);
    await page.locator(".grid-bar button[title^=导出]").click();
    await modal.locator(".segments button", { hasText: "CSV" }).click();
    const target = join(app.tmp, "orders.csv");
    await modal.locator(".db-field input").fill(target);
    await modal.locator("footer .primary").click();
    await page.locator(".toast", { hasText: "已导出 2 行" }).waitFor();
    assert.equal(readFileSync(target, "utf8").replace(/^\uFEFF/, "").replaceAll("\r\n", "\n"), "id,customer_id,total,note\n11,1,20,fast\n10,1,9.5,\n");
  });

  await check("writes a class for a table", async () => {
    await table("orders").click({ button: "right" });
    await menu("生成实体类").click();
    await modal.locator(".cm-line", { hasText: "customerId" }).first().waitFor();
    await modal.locator("footer .primary").click();
    await page.locator(".tab.active .tab-title", { hasText: ".java" }).waitFor();
    const text = await page.locator(".editor-box .cm-content").innerText();
    assert.match(text, /private (Integer|Long) customerId;/);
    assert.match(text, /private BigDecimal total;/);
  });

  await check("adds another database by hand, and tries it first", async () => {
    await panel.locator(".panel-header button").first().click();
    await modal.locator("select[aria-label=类型]").selectOption("sqlite");
    const other = join(app.tmp, "other.db");
    await modal.locator("input[aria-label=文件]").fill(other);
    await modal.locator(".db-jar").waitFor();
    await modal.locator("button", { hasText: "测试连接" }).click();
    await modal.locator(".reason.bad").waitFor();
    assert.ok(!existsSync(other), "looking for a database must not make one");
    writeFileSync(other, "");
    await modal.locator("button", { hasText: "测试连接" }).click();
    await modal.locator(".reason.good", { hasText: "SQLite" }).waitFor();
    await modal.locator("label", { hasText: "只读" }).locator("input").check();
    await modal.locator("footer .primary").click();
    await panel.locator(".db-source", { hasText: "other" }).waitFor();
    await panel.getByText("没有表").waitFor();
  });

  await check("leaves nothing behind in the project", async () => {
    assert.deepEqual(readdirSync(file(".")).sort(), before);
  });
}
