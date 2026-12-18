// Committing, comparing, branches, conflicts, and a server that wants a password.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { serveGit } from "../server.mjs";

export default async function git({ app, page, check, file, isMac, mod, openFile, placeAfter, lines }) {
  const { env, folder, tmp } = app;
  const command = (cwd, ...args) => execFileSync("git", args, { cwd, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trimEnd();
  const here = (...args) => command(folder, ...args);
  const until = async (is, what) => {
    for (let i = 0; i < 100; i++) {
      if (is()) return;
      await page.waitForTimeout(50);
    }
    assert.fail(`waited in vain until ${what}`);
  };
  const order = file("core", "src", "main", "java", "shop", "core", "Order.java");
  const row = (name) => page.locator(".commit .row.change", { hasText: name });
  const toast = (text) => page.locator(".toast", { hasText: text }).first().waitFor();
  const commitAll = async (message) => {
    await page.keyboard.press(`${mod}+k`);
    await page.locator(".commit-message textarea").fill(message);
    await page.keyboard.press(`${mod}+Enter`);
    await until(() => here("log", "-1", "--format=%s") === message, `"${message}" is committed`);
    await page.locator(".commit .empty", { hasText: "没有未提交的改动" }).waitFor();
  };
  /** Opens the menu of a branch, and takes something from it. */
  const branch = async (name, what) => {
    await page.locator(".chooser.branch").click();
    await page.locator(".branches input").fill(name);
    await page.locator(".branches .row", { hasText: name }).last().click();
    await page.locator(".menu button", { hasText: what }).click();
  };
  const sayWho = async () => {
    await page.locator(".modal", { hasText: "的用户名" }).waitFor();
    await page.keyboard.type("ada");
    await page.keyboard.press("Enter");
    await page.locator(".modal input[type=password]").waitFor();
    await page.keyboard.type("secret");
    await page.keyboard.press("Enter");
  };

  await check("starts a repository", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "6 个类" }).waitFor();
    await page.locator(".chooser.branch", { hasText: "版本控制" }).click();
    await page.locator(".commit .row.group", { hasText: "未跟踪的文件" }).waitFor();
    assert.equal(await page.locator(".commit .row.change").count(), 10);
  });

  await check("asks who makes the commits", async () => {
    await page.locator(".commit .row.group input").check();
    await page.locator(".commit-message textarea").fill("第一次提交");
    await page.keyboard.press(`${mod}+Enter`);
    await page.locator(".modal", { hasText: "提交者信息" }).waitFor();
    await page.keyboard.type("Ada");
    await page.keyboard.press("Tab");
    await page.keyboard.type("ada@example.com");
    await page.keyboard.press("Enter");
    await toast("已提交 10 个文件");
    assert.equal(here("log", "--format=%an <%ae> %s"), "Ada <ada@example.com> 第一次提交");
  });

  await check("marks what has changed in the editor", async () => {
    await openFile("Order.java");
    await placeAfter("state = State.PAID;");
    await page.keyboard.press("Enter");
    await page.keyboard.type("items.clear();");
    await page.locator(".change-bar.added").waitFor();
    await page.locator(".tab.active .mark-modified").waitFor();
    await page.locator(".change-bar.added").click();
    await page.locator(".change-popover button", { hasText: "回滚" }).click();
    await page.locator(".change-bar").waitFor({ state: "detached" });
    assert.doesNotMatch(await lines(), /items\.clear/);
  });

  await check("compares a file with the last commit", async () => {
    await placeAfter("private final long id;");
    await page.keyboard.type(" // never changes");
    await page.keyboard.press(`${mod}+k`);
    await row("Order.java").click();
    await page.locator(".diff .cm-merge-b .cm-changedText", { hasText: "never changes" }).waitFor();
    await page.locator(".diff-bar", { hasText: "1 处差异" }).waitFor();
  });

  await check("writes in a comparison", async () => {
    await page.locator(".diff .cm-merge-b .cm-changedLine").click();
    await page.keyboard.press("End");
    await page.keyboard.type("!");
    await until(() => readFileSync(order, "utf8").includes("// never changes!"), "it is saved");
    await page.locator(".diff .segments button", { hasText: "合并" }).click();
    await page.locator(".diff .cm-deletedChunk", { hasText: "private final long id;" }).waitFor();
  });

  await check("commits it and shows the history", async () => {
    await commitAll("The id stays");
    await page.keyboard.press(isMac ? "Meta+9" : "Alt+9");
    await page.locator(".commits .row", { hasText: "The id stays" }).click();
    await page.locator(".log-details .commit-who", { hasText: "ada@example.com" }).waitFor();
    await page.locator(".log-details .row.change", { hasText: "Order.java" }).click();
    await page.locator(".diff .cm-changedText, .diff .cm-insertedLine", { hasText: "never changes!" }).first().waitFor();
  });

  await check("puts changes aside and takes them back", async () => {
    writeFileSync(order, readFileSync(order, "utf8").replace("An order with its items.", "What somebody wants."));
    await row("Order.java").waitFor();
    await page.locator(".commit .panel-header button[aria-label^='储藏']").click();
    await page.keyboard.type("Words");
    await page.keyboard.press("Enter");
    await toast("改动已储藏");
    assert.match(readFileSync(order, "utf8"), /An order with its items/);
    await page.locator(".stashes > .row").click();
    await page.locator(".stash-list .row", { hasText: "Words" }).click({ button: "right" });
    await page.locator(".menu button", { hasText: /^取回$/ }).click();
    await until(() => readFileSync(order, "utf8").includes("What somebody wants."), "the change is back");
    await page.locator(".stashes").waitFor({ state: "detached" });
  });

  await check("works on a branch", async () => {
    await page.locator(".chooser.branch").click();
    await page.locator(".branches .row", { hasText: "新建分支" }).click();
    await page.keyboard.type("feature/words");
    await page.keyboard.press("Enter");
    await page.locator(".chooser.branch", { hasText: "feature/words" }).waitFor();
    await commitAll("Say what it is");
    await branch("main", "切换到这里");
    await page.locator(".chooser.branch", { hasText: "main" }).waitFor();
    assert.match(readFileSync(order, "utf8"), /An order with its items/);
  });

  await check("stops at a conflict and solves it", async () => {
    writeFileSync(order, readFileSync(order, "utf8").replace("An order with its items.", "Something to pay for."));
    await row("Order.java").waitFor();
    await commitAll("Say it in other words");
    await branch("feature/words", "合并到 main");
    await page.locator(".notice", { hasText: "还有 1 个文件有冲突" }).waitFor();
    await row("Order.java").click();
    await page.locator(".cm-conflict-buttons button", { hasText: "feature/words" }).click();
    await page.locator(".notice", { hasText: "冲突都解决了" }).waitFor();
    await page.locator(".notice .primary").click();
    await toast("合并完成");
    assert.match(readFileSync(order, "utf8"), /What somebody wants\./);
    assert.equal(here("log", "-1", "--format=%s %p").split(" ").length, 5);
    assert.equal(await page.locator(".commit-message textarea").inputValue(), "");
  });

  const servers = join(tmp, "servers");
  mkdirSync(servers);
  command(servers, "init", "--quiet", "--bare", "--initial-branch=main", "shop.git");
  const server = await serveGit(servers, env, { user: "ada", password: "secret" });
  try {
    await check("pushes to a server that wants a password", async () => {
      await page.keyboard.press(`${mod}+Shift+k`);
      await page.locator(".modal", { hasText: "远程仓库" }).waitFor();
      await page.locator(".modal input").nth(1).fill(`${server.address}/shop.git`);
      await page.keyboard.press("Enter");
      await page.locator(".push-commits .row", { hasText: "第一次提交" }).waitFor();
      await page.locator(".modal .primary").click();
      await sayWho();
      await toast("已推送");
      assert.equal(command(join(servers, "shop.git"), "log", "-1", "--format=%H", "main"), here("rev-parse", "HEAD"));
      await page.locator(".label-current svg").first().waitFor();
    });

    await check("gets what others have done", async () => {
      const theirs = join(tmp, "grace");
      command(tmp, "clone", "--quiet", join(servers, "shop.git"), theirs);
      const path = join(theirs, "core", "src", "main", "java", "shop", "core", "Order.java");
      writeFileSync(path, readFileSync(path, "utf8").replace("void pay() {", "/** Takes the money. */\n    void pay() {"));
      command(theirs, "-c", "user.name=Grace", "-c", "user.email=grace@example.com", "commit", "--quiet", "--all", "--message=Explain how to pay");
      command(theirs, "push", "--quiet");
      await page.keyboard.press(`${mod}+t`);
      await sayWho();
      await toast("已更新");
      await openFile("Order.java");
      await placeAfter("Takes the money");
    });

    await check("says who has written a line", async () => {
      await page.locator(".tab.active").click({ button: "right" });
      await page.locator(".menu button", { hasText: "显示每行的作者" }).click();
      await page.locator(".blame", { hasText: "Grace" }).click();
      await page.locator(".log-details .commit-subject", { hasText: "Explain how to pay" }).waitFor();
    });

    await check("leaves the line ends of a file alone", async () => {
      const notes = file("notes.txt");
      writeFileSync(notes, "one\r\ntwo\r\nthree\r\n");
      here("add", "notes.txt");
      here("commit", "--quiet", "--message=Notes from another system");
      await openFile("notes.txt");
      await page.locator(".status-bar button", { hasText: "CRLF" }).waitFor();
      await placeAfter("two");
      await page.keyboard.type("!");
      await until(() => readFileSync(notes, "utf8") === "one\r\ntwo!\r\nthree\r\n", "it is saved");
      assert.equal(here("diff", "--numstat"), "1\t1\tnotes.txt");
    });

    await check("clones a repository and opens it", async () => {
      await page.locator(".title-bar .chooser").first().click();
      await page.locator(".menu button", { hasText: "克隆仓库" }).click();
      const fields = page.locator(".modal input");
      await fields.nth(0).fill(`${server.address}/shop.git`);
      await fields.nth(1).fill(tmp);
      await fields.nth(2).fill("again");
      await page.keyboard.press("Enter");
      await sayWho();
      await page.locator(".title-bar .chooser", { hasText: "again" }).waitFor();
      await page.locator(".status-bar", { hasText: "6 个类" }).waitFor();
      await page.locator(".chooser.branch", { hasText: "main" }).waitFor();
    });
  } finally {
    server.close();
  }
}
