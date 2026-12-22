// Writing SQL for MyBatis, in a mapper file and in an annotation. The tables come
// from a script of the project, so that no database is needed.

import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

const MAPPER = `package shop.core;

import java.util.List;
import org.apache.ibatis.annotations.*;

public interface OrderMapper {
    /** The newest ones first. */
    List<Order> search(@Param("status") Integer status, @Param("userIds") List<Long> userIds);

    Order findOne(Long id);

    @Select("SELECT * FROM t_order WHERE status = #{status}")
    List<Order> withStatus(@Param("status") Integer status);
}
`;
const XML = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE mapper PUBLIC "-//mybatis.org//DTD Mapper 3.0//EN" "http://mybatis.org/dtd/mybatis-3-mapper.dtd">
<mapper namespace="shop.core.OrderMapper">
    <select id="findOne" resultType="shop.core.Order">
        select * from t_order where id = #{id}
    </select>
</mapper>
`;
const SCRIPT = `create table t_user (
    id bigint primary key comment '编号',
    nick_name varchar(20) comment '昵称'
) comment '用户';

create table t_order (
    id bigint primary key,
    user_id bigint comment '买家',
    status int comment '状态',
    total decimal(10, 2)
) comment '订单';
`;

export default async function mapper({ app, page, check, file, lines, mod, search, tab }) {
  const put = (path, text) => {
    mkdirSync(dirname(file(path)), { recursive: true });
    writeFileSync(file(path), text);
  };
  put("core/src/main/java/shop/core/OrderMapper.java", MAPPER);
  put("app/src/main/resources/mapper/OrderMapper.xml", XML);
  put("app/src/main/resources/sql/init.sql", SCRIPT);

  /** The mapper file and its interface have the same name up to the dot. */
  const openFile = async (name) => {
    await search(name);
    await page.locator(".picker .row.selected", { hasText: name }).waitFor();
    await page.keyboard.press("Enter");
    await page.waitForFunction((name) => document.querySelector(".tab.active .tab-title")?.textContent === name, name);
  };
  const list = page.locator(".cm-tooltip-autocomplete li");
  const status = page.locator(".mapper-tables");
  /** Waits until this comes first, and takes it. */
  const accept = async (...labels) => {
    await page.waitForFunction((labels) => labels.includes(document.querySelector(".cm-tooltip-autocomplete li[aria-selected] .cm-completionLabel")?.textContent), labels);
    // A list that has just come up does not listen yet.
    await page.waitForTimeout(120);
    await page.keyboard.press("Enter");
    // Accepting a tag can open another list immediately. Observe the selected
    // suggestion changing instead of waiting for the new list to disappear.
    await page.waitForFunction((labels) => !labels.includes(document.querySelector(".cm-tooltip-autocomplete li[aria-selected] .cm-completionLabel")?.textContent), labels);
  };
  const has = async (text) => {
    for (let i = 0; i < 50 && !(await lines()).includes(text); i++) await page.waitForTimeout(50);
    assert.ok((await lines()).includes(text), `${text} is missing in\n${await lines()}`);
  };
  /** Puts the cursor behind some text, and says where that is on the screen. */
  const go = (text) => page.evaluate((text) => {
    const content = document.querySelector(".editor-box .cm-content");
    const { view } = content.cmTile ?? content.cmView;
    const at = view.state.doc.toString().indexOf(text) + text.length;
    view.dispatch({ selection: { anchor: at }, scrollIntoView: true });
    view.focus();
    const { left, top, bottom } = view.coordsAtPos(at - 1);
    return { x: left + 2, y: (top + bottom) / 2 };
  }, text);
  const colourOf = (text) => page.locator(".cm-line span", { hasText: new RegExp(`^${text}$`) }).first().evaluate((e) => getComputedStyle(e).color);

  await check("gives the SQL of a mapper its colours", async () => {
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("OrderMapper.xml");
    await status.filter({ hasText: "SQL 脚本" }).waitFor();
    assert.match(await status.getAttribute("title"), /2 张表\napp\/src\/main\/resources\/sql\/init\.sql$/);
    await page.locator(".cm-place", { hasText: "#{id}" }).waitFor();
    const [word, place] = [await colourOf("where"), await colourOf("#\\{id\\}")];
    assert.notEqual(word, place);
    assert.equal(await page.locator(".banner").count(), 0);
  });

  await check("writes a tag with all that belongs to it", async () => {
    await go("</select>");
    await page.keyboard.type("\n\n<sel");
    await accept("select", "<select");
    // Only this method has no statement yet. It also says what comes back.
    await accept("search");
    await page.keyboard.press("Tab");
    await accept("Order");
    await page.keyboard.press("Tab");
    await has('<select id="search" resultType="shop.core.Order">');
  });

  await check("completes tables, and joins them by what ties them", async () => {
    await page.keyboard.type("select o.* from t_o");
    await accept("t_order");
    await page.keyboard.type(" o left join t_");
    await accept("t_user");
    await page.keyboard.type(" u on u");
    await accept("u.id = o.user_id");
    await has("select o.* from t_order o left join t_user u on u.id = o.user_id");
  });

  await check("turns what the program gives into conditions", async () => {
    await page.keyboard.type("\n<whe");
    await accept("where", "<where");
    // An existing list starts before '<'. A list opened as we type starts
    // after it. The full XML below must contain only one opening bracket.
    await page.keyboard.type("<if");
    await accept("if", "<if");
    await accept("status != null");
    await page.keyboard.press("Tab");
    await accept("and o.status = #{status}");
    await go("</if>");
    await page.keyboard.type("\n<if");
    await accept("if", "<if");
    await page.keyboard.type("us");
    await accept("userIds != null and userIds.size() > 0");
    await page.keyboard.press("Tab");
    await accept("and o.user_id in foreach userIds");
    const list = '<foreach collection="userIds" item="userId" open="(" separator="," close=")">';
    await has(
      [
        "        <where>",
        '            <if test="status != null">',
        "                and o.status = #{status}",
        "            </if>",
        '            <if test="userIds != null and userIds.size() > 0">',
        "                and o.user_id in",
        `                ${list}`,
        "                    #{userId}",
        "                </foreach>",
        "            </if>",
        "        </where>",
      ].join("\n"),
    );
  });

  await check("completes columns, also in other clauses", async () => {
    await go("</where>");
    await page.keyboard.type("\norder by u.");
    await accept("id");
    await page.keyboard.type(", nick");
    await accept("nick_name");
    await has("order by u.id, u.nick_name");
    await page.keyboard.press(`${mod}+s`);
  });

  await check("explains tables and leads to where they are written", async () => {
    const { x, y } = await go("left join t_user");
    await page.mouse.move(x, y);
    const tip = page.locator(".cm-tooltip-hover");
    await tip.waitFor();
    assert.match(await tip.innerText(), /t_user\s+用户\s+id\s+bigint[^\n]*编号\s+nick_name\s+varchar\(20\)\s+昵称/);
    await page.mouse.move(4, 4);
    await page.keyboard.press(`${mod}+b`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "init.sql");
    assert.match(await page.locator(".cm-activeLine").first().innerText(), /create table t_user/);
  });

  await check("leads from a statement to its method", async () => {
    await openFile("OrderMapper.xml");
    await go('<select id="search');
    await page.keyboard.press(`${mod}+b`);
    await page.waitForFunction(() => document.querySelector(".tab.active .tab-title")?.textContent === "OrderMapper.java");
    assert.match(await page.locator(".cm-activeLine").first().innerText(), /List<Order> search/);
    assert.equal(await tab(), "OrderMapper.java");
  });

  await check("helps with the SQL in annotations as well", async () => {
    await page.locator(".cm-place", { hasText: "#{status}" }).waitFor();
    assert.equal(await colourOf("SELECT"), await colourOf("public"));
    await go("status = #{status}");
    await page.keyboard.type(" AND us");
    await accept("user_id");
    await page.keyboard.type(" = ");
    await page.keyboard.press("Control+Space");
    await list.filter({ hasText: "#{status}" }).waitFor();
    await page.keyboard.press("Escape");
    await has('@Select("SELECT * FROM t_order WHERE status = #{status} AND user_id = ")');
    // Everywhere else, it is still Java.
    await go("List<Order> search(@Param(\"status\") Inte");
    await page.keyboard.press("Control+Space");
    await list.filter({ hasText: "Integer" }).first().waitFor();
    await page.keyboard.press("Escape");
  });
}
