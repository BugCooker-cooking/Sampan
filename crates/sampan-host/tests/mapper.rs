//! The SQL of MyBatis: what is offered in mapper files and annotations, what
//! names stand for, and where they lead to. Nothing here needs a JDK or a
//! connection, apart from one test.

mod common;

use common::{World, provide_sqlite};
use sampan_host::Event;
use serde_json::{Value, json};

const ORDER: &str = r#"package shop.core;
import com.baomidou.mybatisplus.annotation.*;
/** 一张订单。 */
@TableName("t_order")
public class Order {
    @TableId
    private Long id;
    /** 买家。 */
    private Long userId;
    private String orderNo;
    private Integer status;
    /** 支付方式。
     *  脚本里还没有。 */
    private String payWay;
    @TableField(exist = false)
    private String hidden;
}
"#;
const QUERY: &str = r#"package shop.core;
import java.util.List;
public class OrderQuery {
    private String orderNo;
    private Integer status;
    private List<Long> userIds;
    private boolean paidOnly;
}
"#;
const MAPPER: &str = r#"package shop.core;
import java.util.*;
import org.apache.ibatis.annotations.*;
public interface OrderMapper extends BaseMapper<Order> {
    Order findOne(Long id);
    List<Order> search(@Param("query") OrderQuery query, @Param("limit") int limit);
    int addAll(List<Order> orders);
    int insertOne(Order order);
    int updateOne(Order order);
    List<Map<String, Object>> count(Map<String, Object> params);
    default void twice() {}
    @Select("SELECT id, order_no FROM t_order WHERE user_id = #{userId} AND ")
    List<Order> ofUser(@Param("userId") Long userId);
    @Select({"<script>", "SELECT * FROM t_order", "<where><if test='ids != null'> </if></where>", "</script>"})
    List<Order> some(@Param("ids") List<Long> ids);
}
"#;
const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE mapper PUBLIC "-//mybatis.org//DTD Mapper 3.0//EN" "http://mybatis.org/dtd/mybatis-3-mapper.dtd">
<mapper namespace="shop.core.OrderMapper">
  <resultMap id="BaseResultMap" type="shop.core.Order">
    <id column="id" property="id"/>
    <result column="user_id" property="userId"/>
  </resultMap>
  <sql id="Columns">id, 订单</sql>
  <select id="findOne" resultMap="BaseResultMap">
    SELECT <include refid="Columns"/> FROM t_order WHERE id = #{id}
  </select>
  <select id="search" resultType="shop.core.Order">
    SELECT o.id FROM t_order o LEFT JOIN t_user u ON u.id = o.user_id
    <where>
      <if test="query.status != null">AND o.status = #{query.status}</if>
    </where>
    LIMIT #{limit}
  </select>
  <insert id="addAll">
    INSERT INTO t_order (user_id, order_no) VALUES
    <foreach collection="orders" item="one" separator=",">(#{one.userId}, #{one.orderNo})</foreach>
  </insert>
</mapper>
"#;
const SCRIPT: &str = "-- 表结构
CREATE TABLE IF NOT EXISTS `t_order` (
  `id` bigint NOT NULL AUTO_INCREMENT COMMENT '编号',
  `user_id` bigint NOT NULL COMMENT '买家',
  `order_no` varchar(32) NOT NULL COMMENT '订单号',
  `status` int DEFAULT '0' COMMENT '状态',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB COMMENT='订单表';
CREATE TABLE `t_user` (`id` bigint PRIMARY KEY, `nick_name` varchar(20));
";
const XML_PATH: &str = "app/src/main/resources/mapper/OrderMapper.xml";
const JAVA_PATH: &str = "core/src/main/java/shop/core/OrderMapper.java";
const SCRIPT_PATH: &str = "app/src/main/resources/sql/init.sql";

fn world() -> World {
    World::with(&[
        ("core/src/main/java/shop/core/Order.java", ORDER),
        ("core/src/main/java/shop/core/OrderQuery.java", QUERY),
        (JAVA_PATH, MAPPER),
        (XML_PATH, XML),
        (SCRIPT_PATH, SCRIPT),
        (
            "app/src/main/resources/application.yml",
            "spring:\n  datasource:\n    url: jdbc:mysql://localhost:3306/shop\n    username: root\n",
        ),
    ])
}

/// Asks at the bar in `to`, which replaces `from` in the file.
fn ask(w: &World, method: &str, path: &str, from: &str, to: &str) -> (Value, String) {
    let text = std::fs::read_to_string(w.root.join(path)).unwrap();
    assert!(text.contains(from), "{from} is in {path}");
    let text = text.replacen(from, to, 1);
    let at = text.find('|').expect("a bar for the cursor");
    let offset = text[..at].encode_utf16().count();
    let text = text.replacen('|', "", 1);
    let params = json!({ "path": w.path(path), "text": text, "offset": offset });
    (w.call(method, params).unwrap(), text)
}

/// What the file would be with the first suggestion that has this label.
fn accepted(found: &Value, text: &str, label: &str) -> String {
    let items = found["items"].as_array().unwrap();
    let item = items.iter().find(|i| i["label"] == label);
    let item = item.unwrap_or_else(|| panic!("{label} is missing in {}", labels(found).join(" | ")));
    let units: Vec<u16> = text.encode_utf16().collect();
    let (from, to) = (
        found["from"].as_u64().unwrap() as usize,
        found["to"].as_u64().unwrap() as usize,
    );
    let decode = |units: &[u16]| String::from_utf16(units).unwrap();
    let insert = item["insert"].as_str().unwrap();
    let cursor = item["cursor"].as_u64().unwrap() as usize;
    let insert: Vec<u16> = insert.encode_utf16().collect();
    format!(
        "{}{}|{}{}",
        decode(&units[..from]),
        decode(&insert[..cursor]),
        decode(&insert[cursor..]),
        decode(&units[to..])
    )
}

fn labels(found: &Value) -> Vec<String> {
    let items = found["items"].as_array().unwrap();
    items
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_owned())
        .collect()
}

/// The labels of what is offered, in the order of the host.
fn offered(w: &World, path: &str, from: &str, to: &str) -> Vec<String> {
    labels(&ask(w, "mapper.complete", path, from, to).0)
}

#[track_caller]
fn begins(offered: &[String], expected: &[&str]) {
    let first: Vec<&str> = offered.iter().take(expected.len()).map(String::as_str).collect();
    assert_eq!(first, expected, "of {offered:?}");
}

#[test]
fn tables_and_columns_come_from_the_scripts() {
    let w = world();
    let tables = w
        .call("mapper.tables", json!({ "path": w.path(XML_PATH), "text": XML }))
        .unwrap();
    assert_eq!(tables["from"], "project");
    assert_eq!(tables["kind"], "mysql");
    assert_eq!(tables["name"], "shop");
    assert_eq!(tables["count"], 2);
    assert_eq!(tables["isChosen"], false);
    assert!(tables["scripts"][0].as_str().unwrap().ends_with("init.sql"));

    // The one the mapper is for comes first.
    begins(
        &offered(&w, XML_PATH, "FROM t_order WHERE", "FROM | WHERE"),
        &["t_order", "t_user"],
    );
    begins(
        &offered(
            &w,
            XML_PATH,
            "LEFT JOIN t_user u ON u.id = o.user_id",
            "LEFT JOIN t_user u ON |",
        ),
        &["u.id = o.user_id"],
    );
    let (found, text) = ask(
        &w,
        "mapper.complete",
        XML_PATH,
        "SELECT o.id",
        "SELECT o.id, u.ni|",
    );
    assert!(accepted(&found, &text, "nick_name").contains("SELECT o.id, u.nick_name| FROM"));
    let nick = &found["items"][0];
    assert_eq!(
        (&nick["kind"], &nick["detail"]),
        (&json!("column"), &json!("varchar(20)"))
    );
    // The class is newer than the script.
    let (found, text) = ask(&w, "mapper.complete", XML_PATH, "SELECT o.id", "SELECT o.pay|");
    assert!(accepted(&found, &text, "pay_way").contains("SELECT o.pay_way| FROM"));
    assert_eq!(found["items"][0]["comment"], "支付方式。");
    let place = ask(
        &w,
        "java.definition",
        XML_PATH,
        "SELECT o.id",
        "SELECT o.pay|_way",
    )
    .0;
    assert!(place[0]["path"].as_str().unwrap().ends_with("Order.java"));
    let column = ask(
        &w,
        "mapper.meaning",
        XML_PATH,
        "(user_id, order_no)",
        "(user_id, order|_no)",
    )
    .0;
    assert_eq!(column["column"]["comment"], "订单号");
    // In a fragment, it is the statement with the `<include>` that counts.
    let columns = offered(&w, XML_PATH, "id, 订单", "id, |");
    assert!(columns.contains(&"order_no".to_owned()) && !columns.contains(&"nick_name".to_owned()));
    // Between the tags, and in comments, there is nothing.
    assert!(offered(&w, XML_PATH, "<resultMap id", "|<resultMap id").is_empty());
    assert!(
        offered(
            &w,
            XML_PATH,
            "<sql id=\"Columns\">",
            "<sql id=\"Columns\"><!-- us| -->"
        )
        .is_empty()
    );
}

#[test]
fn parameters_come_from_the_method() {
    let w = world();
    // The only one without a `@Param`
    begins(&offered(&w, XML_PATH, "id = #{id}", "id = |"), &["#{id}"]);
    let given = offered(&w, XML_PATH, "o.status = #{query.status}", "o.status = |");
    begins(&given, &["#{query.status}", "#{query.orderNo}"]);
    assert!(given.contains(&"#{limit}".to_owned()) && !given.iter().any(|g| g.contains("userIds")));
    // With the brace that is missing, or without it
    let (found, text) = ask(
        &w,
        "mapper.complete",
        XML_PATH,
        "#{query.status}<",
        "#{query.st|<",
    );
    assert!(accepted(&found, &text, "status").contains("#{query.status}|</if>"));
    let (found, text) = ask(&w, "mapper.complete", XML_PATH, "#{query.status}<", "#{|}<");
    begins(&labels(&found), &["query.status"]);
    assert!(accepted(&found, &text, "query.status").contains("#{query.status|}</if>"));
    let (found, text) = ask(
        &w,
        "mapper.complete",
        XML_PATH,
        "#{limit}",
        "#{limit, jdbcType=INT|}",
    );
    assert!(accepted(&found, &text, "INTEGER").contains("#{limit, jdbcType=INTEGER|}"));
    // Lists are written one by one.
    let (found, text) = ask(
        &w,
        "mapper.complete",
        XML_PATH,
        "o.status = #{query.status}",
        "o.user_id IN |",
    );
    let done = accepted(&found, &text, "foreach query.userIds");
    assert!(
        done.contains("o.user_id IN <foreach collection=\"query.userIds\" item=\"userId\" open=\"(\" separator=\",\" close=\")\">#{userId}</foreach>|</if>"),
        "{done}"
    );
    // In a loop, there is the one it is about.
    begins(
        &offered(&w, XML_PATH, "(#{one.userId}, #{one.orderNo})", "(|)"),
        &["#{one.userId}, #{one.orderNo}", "#{one.userId}", "#{one.id}"],
    );
    let of_one = offered(&w, XML_PATH, "#{one.userId}", "#{one.|}");
    assert!(of_one.contains(&"orderNo".to_owned()), "{of_one:?}");
    // Nobody knows what is in a map, but it is used somewhere else.
    let map = "<select id=\"count\" resultType=\"map\">SELECT 1 FROM t_order WHERE id = #{from} AND user_id = |</select>\n  <insert";
    assert!(offered(&w, XML_PATH, "<insert", map).contains(&"#{from}".to_owned()));
}

#[test]
fn a_test_says_what_comes_below_it() {
    let w = world();
    let test = |body: &str| format!("<if test=\"query.orderNo != null\">{body}</if>\n    </where>");
    let (found, text) = ask(&w, "mapper.complete", XML_PATH, "</where>", &test("|"));
    begins(&labels(&found), &["AND o.order_no = #{query.orderNo}"]);
    let done = accepted(&found, &text, "AND o.order_no = #{query.orderNo}");
    assert!(
        done.contains("\">AND o.order_no = #{query.orderNo}|</if>"),
        "{done}"
    );
    begins(
        &offered(&w, XML_PATH, "</where>", &test("AN|")),
        &["AND o.order_no = #{query.orderNo}"],
    );
    begins(
        &offered(&w, XML_PATH, "</where>", &test("a|")),
        &["and o.order_no = #{query.orderNo}"],
    );
    let written = offered(&w, XML_PATH, "</where>", &test("AND o.id = 1 |"));
    assert!(!written.iter().any(|o| o.contains("order_no =")), "{written:?}");
    let many = "<if test=\"query.userIds != null\">|</if></where>";
    begins(
        &offered(&w, XML_PATH, "</where>", many),
        &["AND o.user_id IN foreach query.userIds"],
    );
    // In a line of its own, there is room for more. The editor moves them in.
    let wide = "<if test=\"query.userIds != null\">\n  |\n</if></where>";
    let (found, text) = ask(&w, "mapper.complete", XML_PATH, "</where>", wide);
    let done = accepted(&found, &text, "AND o.user_id IN foreach query.userIds");
    let list =
        "<foreach collection=\"query.userIds\" item=\"userId\" open=\"(\" separator=\",\" close=\")\">";
    assert!(
        done.contains(&format!(
            "\n  AND o.user_id IN\n{list}\n\t#{{userId}}\n</foreach>|\n</if>"
        )),
        "{done}"
    );
    let in_list = "\n  AND o.user_id IN |\n</where>";
    let (found, text) = ask(&w, "mapper.complete", XML_PATH, "</where>", in_list);
    let done = accepted(&found, &text, "foreach query.userIds");
    assert!(
        done.contains(&format!("IN \n{list}\n\t#{{userId}}\n</foreach>|\n")),
        "{done}"
    );
    // Other statements have other forms.
    let update = "<update id=\"updateOne\">UPDATE t_order <set><if test=\"orderNo != null\">|</if></set> WHERE id = #{id}</update>\n  <insert";
    begins(
        &offered(&w, XML_PATH, "<insert", update),
        &["order_no = #{orderNo},"],
    );
    let insert = |columns: &str, values: &str| {
        format!(
            "<insert id=\"insertOne\">INSERT INTO t_order <trim prefix=\"(\" suffix=\")\" suffixOverrides=\",\"><if test=\"status != null\">{columns}</if></trim> <trim prefix=\"VALUES (\" suffix=\")\" suffixOverrides=\",\"><if test=\"status != null\">{values}</if></trim></insert>\n  <insert"
        )
    };
    begins(&offered(&w, XML_PATH, "<insert", &insert("|", "")), &["status,"]);
    begins(
        &offered(&w, XML_PATH, "<insert", &insert("status,", "|")),
        &["#{status},"],
    );
}

#[test]
fn words_are_written_as_before() {
    let w = world();
    let at = |text: &str| {
        let text = format!("<select id=\"one\">{text}</select>\n  <sql id=\"Columns\">");
        offered(&w, XML_PATH, "<sql id=\"Columns\">", &text)
    };
    // The tag stands for a `WHERE`, and that says nothing.
    let test = "<if test=\"query.status != null\">|</if>";
    begins(
        &at(&format!("select * from t_order <where>{test}</where>")),
        &["and status = #{query.status}"],
    );
    begins(
        &at(&format!("SELECT * FROM t_order <where>{test}</where>")),
        &["AND status = #{query.status}"],
    );
    assert!(at("select * from t_order <where>|</where>").contains(&"count".to_owned()));
    // With nothing at all, it is as in the rest of the file.
    begins(&at("|"), &["SELECT", "WITH"]);
}

#[test]
fn tags_are_not_sql() {
    let w = world();
    let at = |to: &str| offered(&w, XML_PATH, "WHERE id = #{id}", to);
    for tag in [
        "<i|",
        "<if te|",
        "<if test=\"id\"| ",
        "<if test=\"id\" |>",
        "</i|",
        "</if|>",
        "<|",
        "</|",
        "<!-- us|",
    ] {
        let offered = at(&format!("WHERE id = #{{id}} {tag}"));
        assert!(offered.is_empty(), "{offered:?} at {tag}");
    }
    // Around a tag that is not finished, the rest is still understood.
    for text in [
        "WHERE us| <if test=\"id",
        "WHERE us|\n    <if\n",
        "WHERE us|\n    </",
        "WHERE id < 5 AND us|",
        "WHERE id &lt; 5 AND us|",
    ] {
        assert!(at(text).contains(&"user_id".to_owned()), "{text}");
    }
}

#[test]
fn attributes_have_their_names() {
    let w = world();
    let at = |from: &str, to: &str| offered(&w, XML_PATH, from, to);
    begins(&at("refid=\"Columns\"", "refid=\"|\""), &["Columns"]);
    begins(
        &at("resultMap=\"BaseResultMap\"", "resultMap=\"Ba|\""),
        &["BaseResultMap"],
    );
    // What is used below comes first, and the whole condition with it.
    begins(
        &at("test=\"query.status != null\"", "test=\"|\""),
        &["query.status != null", "query.status"],
    );
    let test = at(
        "test=\"query.status != null\"",
        "test=\"query.status != null and |\"",
    );
    assert!(
        test.contains(&"query.orderNo != null and query.orderNo != ''".to_owned()),
        "{test:?}"
    );
    assert!(test.contains(&"query.userIds != null and query.userIds.size() > 0".to_owned()));
    assert!(test.contains(&"query.paidOnly".to_owned()));
    begins(&at("test=\"query.status", "test=\"query.us|"), &["userIds"]);
    assert!(at("test=\"query.status != null\"", "test=\"query.status == 'a|'\"").is_empty());
    begins(
        &at("collection=\"orders\"", "collection=\"|\""),
        &["list", "collection", "orders"],
    );
    begins(&at("item=\"one\"", "item=\"|\""), &["order", "item"]);
    // Methods that have no statement yet
    let methods = at("<insert id=\"addAll\"", "<insert id=\"|\"");
    begins(&methods, &["addAll", "insertOne"]);
    for other in ["findOne", "search", "twice", "ofUser", "some"] {
        assert!(!methods.contains(&other.to_owned()), "{other} is in {methods:?}");
    }
    // The columns of the table, and the fields of the class
    let result = "<result column=\"order_no\" property=\"|\"/></resultMap>";
    begins(&at("</resultMap>", result), &["orderNo", "status"]);
    let result = "<result property=\"status\" column=\"|\"/></resultMap>";
    begins(&at("</resultMap>", result), &["status", "order_no"]);
    // Classes by the letters that are typed, with their full names
    let (found, text) = ask(
        &w,
        "mapper.complete",
        XML_PATH,
        "resultType=\"shop.core.Order\"",
        "resultType=\"OrQ|\"",
    );
    assert!(accepted(&found, &text, "OrderQuery").contains("resultType=\"shop.core.OrderQuery|\""));
    assert!(at("resultType=\"shop.core.Order\"", "resultType=\"|\"").contains(&"long".to_owned()));
    // The Java code says which one is meant.
    for (statement, first) in [
        ("<select id=\"search\" resultType=\"|\">", "Order"),
        ("<select id=\"count\" resultType=\"|\">", "map"),
        ("<select id=\"later\" resultType=\"|\">", "Order"),
        ("<update id=\"addAll\" resultType=\"|\">", "int"),
        ("<update id=\"updateOne\" parameterType=\"|\">", "Order"),
        ("<update id=\"count\" parameterType=\"|\">", "map"),
        ("<collection property=\"userIds\" ofType=\"|\">", "long"),
        ("<association property=\"status\" javaType=\"|\">", "int"),
    ] {
        let is_tag = statement.starts_with("<collection") || statement.starts_with("<association");
        let text = match is_tag {
            true => format!("<resultMap id=\"q\" type=\"shop.core.OrderQuery\">{statement}"),
            false => statement.to_owned(),
        };
        begins(
            &at("<sql id=\"Columns\">", &format!("{text}<sql id=\"Columns\">")),
            &[first],
        );
    }
    begins(
        &at("namespace=\"shop.core.OrderMapper\"", "namespace=\"|\""),
        &["OrderMapper"],
    );
}

#[test]
fn annotations_have_sql_too() {
    let w = world();
    let (found, text) = ask(&w, "mapper.complete", JAVA_PATH, "AND \")", "AND sta|\")");
    assert!(accepted(&found, &text, "status").contains("AND status|\")"));
    begins(&offered(&w, JAVA_PATH, "= #{userId}", "= |"), &["#{userId}"]);
    begins(&offered(&w, JAVA_PATH, "#{userId}", "#{|}"), &["userId"]);
    let (found, text) = ask(&w, "mapper.complete", JAVA_PATH, "'> </if>", "'>|</if>");
    let done = accepted(&found, &text, "AND id IN foreach ids");
    assert!(
        done.contains("AND id IN <foreach collection='ids' item='id' open='(' separator=',' close=')'>#{id}</foreach>|</if>"),
        "{done}"
    );
    assert!(offered(&w, JAVA_PATH, "Order findOne", "Order fi|ndOne").is_empty());
}

#[test]
fn names_lead_to_where_they_are_written() {
    let w = world();
    let go = |path: &str, snippet: &str| {
        let found = w.at("java.definition", path, snippet);
        let place = |l: &Value| {
            let path = l["path"].as_str().unwrap().replace('\\', "/");
            let name = path.rsplit('/').next().unwrap().to_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let line = text
                .lines()
                .nth(l["span"]["line"].as_u64().unwrap() as usize)
                .unwrap();
            format!("{name}: {}", line.trim())
        };
        found.as_array().unwrap().iter().map(place).collect::<Vec<_>>()
    };
    assert_eq!(
        go(XML_PATH, "FROM t_or|der WHERE"),
        ["init.sql: CREATE TABLE IF NOT EXISTS `t_order` ("]
    );
    assert_eq!(
        go(XML_PATH, "AND o.sta|tus ="),
        ["init.sql: `status` int DEFAULT '0' COMMENT '状态',"]
    );
    assert_eq!(
        go(XML_PATH, "#{query.sta|tus}"),
        ["OrderQuery.java: private Integer status;"]
    );
    assert_eq!(
        go(XML_PATH, "#{que|ry.status}"),
        [
            "OrderMapper.java: List<Order> search(@Param(\"query\") OrderQuery query, @Param(\"limit\") int limit);"
        ]
    );
    assert_eq!(
        go(XML_PATH, "test=\"query.sta|tus"),
        ["OrderQuery.java: private Integer status;"]
    );
    assert_eq!(
        go(XML_PATH, "#{one.user|Id}"),
        ["Order.java: private Long userId;"]
    );
    assert_eq!(
        go(XML_PATH, "#{on|e.userId}"),
        [
            "OrderMapper.xml: <foreach collection=\"orders\" item=\"one\" separator=\",\">(#{one.userId}, #{one.orderNo})</foreach>"
        ]
    );
    assert_eq!(
        go(XML_PATH, "refid=\"Col|umns\""),
        ["OrderMapper.xml: <sql id=\"Columns\">id, 订单</sql>"]
    );
    assert_eq!(
        go(XML_PATH, "<sql id=\"Col|umns\""),
        ["OrderMapper.xml: SELECT <include refid=\"Columns\"/> FROM t_order WHERE id = #{id}"]
    );
    assert_eq!(
        go(XML_PATH, "resultMap=\"Base|ResultMap\""),
        ["OrderMapper.xml: <resultMap id=\"BaseResultMap\" type=\"shop.core.Order\">"]
    );
    assert_eq!(
        go(XML_PATH, "property=\"user|Id\""),
        ["Order.java: private Long userId;"]
    );
    assert_eq!(
        go(XML_PATH, "column=\"user|_id\""),
        ["init.sql: `user_id` bigint NOT NULL COMMENT '买家',"]
    );
    assert_eq!(
        go(XML_PATH, "id=\"find|One\""),
        ["OrderMapper.java: Order findOne(Long id);"]
    );
    assert_eq!(
        go(JAVA_PATH, "FROM t_or|der WHERE"),
        ["init.sql: CREATE TABLE IF NOT EXISTS `t_order` ("]
    );

    let column = w.at("mapper.meaning", XML_PATH, "AND o.sta|tus =");
    assert_eq!(
        (&column["table"]["name"], &column["column"]["comment"]),
        (&json!("t_order"), &json!("状态"))
    );
    let name = w.at("java.hover", XML_PATH, "#{one.user|Id}");
    assert_eq!(
        (&name["signature"], &name["doc"]),
        (&json!("Long userId"), &json!("买家。"))
    );
    let fragment = w.at("java.hover", XML_PATH, "refid=\"Col|umns\"");
    assert_eq!(
        (&fragment["signature"], &fragment["doc"]),
        (&json!("<sql id=\"Columns\">"), &json!("id, 订单"))
    );
}

#[test]
fn classes_stand_in_for_a_script() {
    let files = [
        ("core/src/main/java/shop/core/Order.java", ORDER),
        (JAVA_PATH, MAPPER),
        (XML_PATH, XML),
    ];
    let w = World::with(&files);
    let tables = w
        .call("mapper.tables", json!({ "path": w.path(XML_PATH), "text": XML }))
        .unwrap();
    assert_eq!(
        (&tables["from"], &tables["hasClasses"]),
        (&json!("project"), &json!(true))
    );
    assert_eq!((&tables["source"], &tables["count"]), (&json!(""), &json!(1)));
    let columns = offered(
        &w,
        XML_PATH,
        "FROM t_order WHERE id = #{id}",
        "FROM t_order WHERE |",
    );
    for column in ["id", "user_id", "order_no", "status"] {
        assert!(
            columns.contains(&column.to_owned()),
            "{column} is missing in {columns:?}"
        );
    }
    assert!(!columns.contains(&"hidden".to_owned()));
    let column = w.at("mapper.meaning", XML_PATH, "o.user|_id");
    assert_eq!(column["column"]["comment"], "买家。");
    let found = w.at("java.definition", XML_PATH, "FROM t_or|der WHERE");
    assert!(found[0]["path"].as_str().unwrap().ends_with("Order.java"));
}

#[test]
fn other_files_are_left_alone() {
    let w = world();
    assert!(offered(&w, "pom.xml", "<version>1.2</version>", "<version>1.2|</version>").is_empty());
    assert_eq!(
        w.at("mapper.meaning", "pom.xml", "<version>1.|2</version>"),
        Value::Null
    );
    let tables = w
        .call(
            "mapper.tables",
            json!({ "path": w.path("pom.xml"), "text": "<project/>" }),
        )
        .unwrap();
    assert_eq!(tables["kind"], "mysql");
}

/// A connection knows more than a script, and what it knew stays when it is gone.
#[test]
fn a_connection_comes_first() {
    let mut w = World::with(&[
        ("core/src/main/java/shop/core/Order.java", ORDER),
        (JAVA_PATH, MAPPER),
        (
            "core/src/main/java/shop/core/ReportMapper.java",
            "package shop.core;\nimport com.baomidou.dynamic.datasource.annotation.DS;\n@DS(\"report\")\npublic interface ReportMapper {}\n",
        ),
        (XML_PATH, XML),
        (SCRIPT_PATH, SCRIPT),
        (
            "app/src/main/resources/application.yml",
            "spring.datasource.dynamic.datasource:\n  master:\n    url: jdbc:sqlite:shop.db\n  report:\n    url: jdbc:sqlite:report.db\n",
        ),
        ("shop.db", ""),
        ("report.db", ""),
    ]);
    if !provide_sqlite(&w) {
        return;
    }
    let list = w.call("database.list", json!({})).unwrap();
    let source = |i: usize| list["sources"][i]["id"].clone();
    let about = |w: &World, text: &str| {
        let params = json!({ "path": w.path(XML_PATH), "text": text });
        let found = w.call("mapper.tables", params).unwrap();
        let is = |name: &str| {
            found["source"] == source(0) && name == "shop" || found["source"] == source(1) && name == "report"
        };
        let name = ["shop", "report"].into_iter().find(|n| is(n)).unwrap_or("none");
        let chosen = if found["isChosen"] == true { ", chosen" } else { "" };
        format!(
            "{name}: {} {}{chosen}",
            found["count"],
            found["from"].as_str().unwrap()
        )
    };
    let tables = |w: &World| offered(w, XML_PATH, "FROM t_order WHERE", "FROM t_|");
    let columns = |w: &World| offered(w, XML_PATH, "WHERE id = #{id}", "WHERE |");
    // Nobody connects because of a mapper.
    assert_eq!(about(&w, XML), "shop: 2 project");
    assert!(!tables(&w).contains(&"t_pay".to_owned()));

    w.call("database.connect", json!({ "source": source(0) }))
        .unwrap();
    for sql in [
        "create table t_order (id integer primary key, paid_with text)",
        "create table t_pay (id integer primary key, order_id int)",
        "create table t_bill (id integer primary key)",
    ] {
        let request = json!({ "source": source(0), "console": w.path(SCRIPT_PATH), "sql": sql, "rows": 10 });
        w.call("database.execute", request).unwrap();
    }
    let read = json!({ "source": source(0), "schema": "", "refresh": true });
    w.call("database.tables", read).unwrap();
    w.wait(|e| matches!(e, Event::TablesRead { .. }));
    assert_eq!(about(&w, XML), "shop: 3 connection");
    assert!(tables(&w).contains(&"t_pay".to_owned()));
    assert!(columns(&w).contains(&"paid_with".to_owned()));
    // The editor shows the rows then, and not what the script says.
    let at_table = "SELECT o.id FROM t_or|der o";
    assert_eq!(w.at("java.definition", XML_PATH, at_table), json!([]));

    w.call("database.disconnect", json!({ "source": source(0) }))
        .unwrap();
    assert_eq!(about(&w, XML), "shop: 3 memory");
    assert!(tables(&w).contains(&"t_pay".to_owned()));
    assert!(columns(&w).contains(&"paid_with".to_owned()));
    assert_ne!(w.at("java.definition", XML_PATH, at_table), json!([]));

    // Another one can be chosen, and the program can name one.
    let choose = |w: &World, target: Value| {
        let params = json!({ "path": w.path(XML_PATH), "target": target });
        w.call("database.sendTo", params).unwrap();
    };
    choose(&w, json!({ "source": source(1), "schema": "" }));
    assert_eq!(about(&w, XML), "report: 2 project, chosen");
    choose(&w, Value::Null);
    assert_eq!(about(&w, XML), "shop: 3 memory");
    let of_report = "<mapper namespace=\"shop.core.ReportMapper\"></mapper>";
    assert_eq!(about(&w, of_report), "report: 2 project");
}

#[test]
fn previews_dynamic_mapper_without_connecting_or_executing() {
    let w = world();
    let xml = r#"<mapper namespace="shop.core.OrderMapper">
        <sql id="columns">id, order_no</sql>
        <select id="search">
            SELECT <include refid="columns"/> FROM t_order
            <where>
                <if test="query.status != null"> AND status = #{query.status} </if>
                <if test="query.orderNo != null"> AND order_no = #{query.orderNo} </if>
            </where>
            LIMIT #{limit}
        </select>
    </mapper>"#;
    let mut at = json!({"path": w.path(XML_PATH), "text": xml, "offset": xml.find("select").unwrap() });
    let found = w.call("mapper.preview", at.clone()).unwrap();
    assert_eq!(found["statement"]["name"], "search");
    assert_eq!(found["statement"]["issues"], json!([]));
    assert_eq!(found["parameters"][0]["name"], "query.status");
    assert_eq!(found["parameters"][2]["ty"], "int");
    assert_eq!(found["ready"], false);
    let first = found["choices"][0]["key"].as_str().unwrap();
    at["choices"] = json!({(first):0});
    at["values"] = json!({"query.orderNo":"O'Neil", "limit":"15"});
    let preview = w.call("mapper.preview", at).unwrap();
    let sql = preview["sql"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        sql,
        "SELECT id, order_no FROM t_order WHERE order_no = 'O''Neil' LIMIT 15"
    );
    assert_eq!(preview["ready"], true);
    assert_eq!(preview["kind"], "mysql");
    let source = preview["source"].as_str().unwrap();
    assert!(!source.is_empty());
    assert_eq!(
        w.call("database.schemas", json!({"source": source}))
            .unwrap_err()
            .code,
        sampan_host::ErrorCode::NotConnected
    );
}

#[test]
fn mapper_warnings_point_to_the_original_utf16_text_and_skip_open_scopes() {
    let w = world();
    let xml = r#"<mapper namespace="shop.core.OrderMapper">
        <!-- 🛶 商品查询 -->
        <select id="search">SELECT o.order_nu FROM t_order o WHERE o.id = #{query.orderNu} LIMIT #{lmiit}</select>
        <select id="findOne">SELECT * FROM lost_table WHERE id = #{anyScalarName}</select>
        <select id="count">SELECT status FROM t_order WHERE id = #{mapKey}</select>
    </mapper>"#;
    let entries = w
        .call(
            "mapper.inspect",
            json!({"path": w.path(XML_PATH), "text": xml, "offset":0}),
        )
        .unwrap();
    let items = entries.as_array().unwrap();
    assert_eq!(items.len(), 3);
    let all: Vec<_> = items
        .iter()
        .flat_map(|item| item["issues"].as_array().unwrap())
        .collect();
    let names = all
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["order_nu", "query.orderNu", "lmiit", "lost_table"],
        "{entries}"
    );
    let text: Vec<_> = xml.encode_utf16().collect();
    for item in all {
        let start = item["from"].as_u64().unwrap() as usize;
        let end = item["to"].as_u64().unwrap() as usize;
        assert_eq!(item["name"], String::from_utf16(&text[start..end]).unwrap());
    }
}

#[test]
fn mapper_annotations_preview_unsaved_script_arrays_and_reject_dynamic_java() {
    let w = world();
    let text = r#"package shop.core;
    import org.apache.ibatis.annotations.*;
    interface OrderMapper {
        String COLS = "id, order_no";
        @Select("SELECT " + COLS + " FROM t_order WHERE user_id = #{uid}")
        Order find(@Param("userId") long user);
        @Select({"<script>", "SELECT * FROM t_order", "<where><if test='id != null'> AND id = #{id}</if></where>", "</script>"})
        Order findOne(@Param("id") long id);
        @Update("UPDATE t_order SET status = 1 " + Missing.WHERE) void updateAll();
        @Delete("DELETE FROM t_order WHERE ${predicate}") void delete();
    }"#;
    let mut at = json!({"path": w.path(JAVA_PATH), "text":text,"offset":0});
    let entries = w.call("mapper.inspect", at.clone()).unwrap();
    assert_eq!(entries.as_array().unwrap().len(), 4);
    assert_eq!(entries[0]["issues"][0]["name"], "uid", "{entries}");
    let mut preview = |i: usize| {
        at["offset"] = entries[i]["from"].clone();
        at["values"] = json!({"id":"9"});
        w.call("mapper.preview", at.clone()).unwrap()
    };
    assert!(
        preview(0)["sql"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .contains("SELECT id, order_no FROM t_order")
    );
    let script = preview(1);
    assert_eq!(script["ready"], true, "{script}");
    assert_eq!(script["choices"][0]["kind"], "condition");
    assert_eq!(
        script["sql"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        "SELECT * FROM t_order WHERE id = 9"
    );
    assert_eq!(preview(2)["limit"], "incomplete");
    assert_eq!(preview(3)["limit"], "raw");
}

#[test]
fn xml_is_linked_from_a_java_declaration_only_when_explicit_and_unambiguous() {
    let java = "package shop.core; public interface OrderMapper { long findOne(long id); }";
    let xml = r#"<mapper namespace = 'shop.core.OrderMapper'>
      <!-- <delete id="findOne">DELETE FROM orders</delete> -->
      <select id = 'findOne'>SELECT id FROM orders WHERE id = #{id}</select>
    </mapper>"#;
    let w = World::with(&[(JAVA_PATH, java), (XML_PATH, xml)]);
    let mut at =
        json!({"path": w.path(JAVA_PATH), "text": java, "offset": java.find("findOne").unwrap() + 2 });
    let implementation = w.call("java.implementations", at.clone()).unwrap();
    assert_eq!(implementation[0]["path"], w.path(XML_PATH));
    assert_eq!(implementation[0]["span"]["line"], 2);
    assert_eq!(w.call("mapper.inspect", at.clone()).unwrap(), json!([]));
    at["includeXml"] = json!(true);
    let choices = w.call("mapper.inspect", at.clone()).unwrap();
    assert_eq!(choices[0]["linked"]["path"], w.path(XML_PATH), "{choices}");
    at["values"] = json!({"id":"42"});
    let preview = w.call("mapper.preview", at.clone()).unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    assert!(preview["sql"].as_str().unwrap().ends_with("id = 42"));
    let other = World::with(&[
        (JAVA_PATH, java),
        (XML_PATH, xml),
        ("src/main/resources/Also.xml", xml),
    ]);
    at["path"] = json!(other.path(JAVA_PATH));
    assert_eq!(other.call("mapper.inspect", at.clone()).unwrap(), json!([]));
    assert_eq!(other.call("mapper.preview", at).unwrap(), Value::Null);
}
