//! An interface and a matching MyBatis XML resource. Generate predicates only
//! from declared keys. A view gets no writes, a keyless table no guessed update.
use super::{EntityStyle, field_name, is_java_name, java_type};
use crate::kind::Kind;
use crate::mapper::escaped;
use crate::structure::{Column, Table, TableKind};
use std::collections::BTreeSet;
use std::fmt::Write;

/// Unsafe or ambiguous names need a manual decision.
pub fn accepts(table: &Table) -> bool {
    let mut fields = BTreeSet::new();
    !table.columns.is_empty()
        && safe(&table.name)
        && table.columns.iter().all(|column| {
            let field = field_name(&column.name);
            safe(&column.name) && is_java_name(&field) && fields.insert(field)
        })
}

fn safe(name: &str) -> bool {
    !name.contains("${") && !name.contains("#{") && !name.chars().any(char::is_control)
}

fn xml_text(text: &str) -> String {
    escaped(text).replace('>', "&gt;")
}

pub struct Sources {
    pub java: String,
    pub xml: String,
}

/// Share field names and JDBC type mappings with the entity generator.
pub fn write(kind: Kind, schema: &str, table: &Table, style: &EntityStyle, package: &str) -> Option<Sources> {
    let valid = |p: &str| p.split('.').all(is_java_name);
    if !accepts(table)
        || !safe(schema)
        || !valid(&style.package)
        || !valid(package)
        || !is_java_name(&style.name)
    {
        return None;
    }
    let entity = &style.name;
    let class = format!("{}.{entity}", style.package);
    let mapper = format!("{entity}Mapper");
    let mut imports = BTreeSet::new();
    if package != style.package {
        imports.insert(class.clone());
    }
    let mut short = |class: &str| {
        let name = class.rsplit('.').next().unwrap_or(class);
        if name == entity || name == mapper {
            return class.to_owned();
        }
        imports.insert(class.to_owned());
        name.to_owned()
    };
    let list = short("java.util.List");
    let marker = short("org.apache.ibatis.annotations.Mapper");
    let mut methods = format!("    {list}<{entity}> findAll();\n");
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE mapper PUBLIC "-//mybatis.org//DTD Mapper 3.0//EN"
    "https://mybatis.org/dtd/mybatis-3-mapper.dtd">
<mapper namespace="{package}.{mapper}">
    <resultMap id="row" type="{class}">
"#
    );
    let mut columns: Vec<_> = table.columns.iter().collect();
    // The DTD requires all <id> elements before the <result> elements.
    columns.sort_by_key(|c| !c.key);
    for column in columns {
        let tag = if column.key { "id" } else { "result" };
        let col = xml_text(&column.name).replace('"', "&quot;");
        let field = field_name(&column.name);
        let _ = writeln!(xml, "        <{tag} column=\"{col}\" property=\"{field}\" />");
    }
    let name = |c: &Column| xml_text(&kind.name_of(&c.name));
    let place = |c: &Column| format!("#{{{}}}", field_name(&c.name));
    let eq = |c: &Column| format!("{} = {}", name(c), place(c));
    let join = |cs: &[&Column], f: &dyn Fn(&Column) -> String, sep: &str| {
        cs.iter().map(|c| f(c)).collect::<Vec<_>>().join(sep)
    };
    let all: Vec<_> = table.columns.iter().collect();
    let columns = join(&all, &name, ", ");
    let path = xml_text(&kind.path(schema, &table.name));
    let _ = write!(
        xml,
        r#"    </resultMap>

    <sql id="columns">{columns}</sql>

    <select id="findAll" resultMap="row">
        SELECT <include refid="columns" /> FROM {path}
    </select>
"#
    );
    let key: Vec<_> = table.columns.iter().filter(|c| c.key).collect();
    let predicate = join(&key, &eq, " AND ");
    let mut arguments = String::new();
    if !key.is_empty() {
        let param = short("org.apache.ibatis.annotations.Param");
        for c in &key {
            let (ty, import) = java_type(c);
            let java = match import {
                Some(import) => short(import),
                None if ty == entity => format!("java.lang.{ty}"),
                None => ty.to_owned(),
            };
            let field = field_name(&c.name);
            if !arguments.is_empty() {
                arguments.push_str(", ");
            }
            let _ = write!(arguments, "@{param}(\"{field}\") {java} {field}");
        }
        let _ = writeln!(methods, "\n    {entity} findById({arguments});");
        let _ = writeln!(
            xml,
            r#"
    <select id="findById" resultMap="row">
        SELECT <include refid="columns" /> FROM {path}
        WHERE {predicate}
    </select>"#
        );
    }
    if table.kind == TableKind::Table {
        let insert: Vec<_> = table
            .columns
            .iter()
            .filter(|c| !c.counts && !c.computed)
            .collect();
        if !insert.is_empty() {
            let values = join(&insert, &place, ", ");
            let names = join(&insert, &name, ", ");
            let _ = writeln!(methods, "\n    int insert({entity} row);");
            let _ = writeln!(
                xml,
                r#"
    <insert id="insert" parameterType="{class}">
        INSERT INTO {path} ({names})
        VALUES ({values})
    </insert>"#
            );
        }
        if !key.is_empty() {
            let update: Vec<_> = insert.into_iter().filter(|c| !c.key).collect();
            if !update.is_empty() {
                let pairs = join(&update, &eq, ",\n            ");
                let _ = writeln!(methods, "\n    int updateById({entity} row);");
                let _ = writeln!(
                    xml,
                    r#"
    <update id="updateById" parameterType="{class}">
        UPDATE {path}
        SET {pairs}
        WHERE {predicate}
    </update>"#
                );
            }
            let _ = writeln!(methods, "\n    int deleteById({arguments});");
            let _ = writeln!(
                xml,
                r#"
    <delete id="deleteById">
        DELETE FROM {path}
        WHERE {predicate}
    </delete>"#
            );
        }
    }
    xml.push_str("</mapper>\n");
    let mut java = format!("package {package};\n\n");
    for import in imports {
        let _ = writeln!(java, "import {import};");
    }
    let _ = write!(java, "\n@{marker}\npublic interface {mapper} {{\n{methods}}}\n");
    Some(Sources { java, xml })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::types;

    fn example() -> (EntityStyle, Table) {
        let style = EntityStyle {
            name: "Order".into(),
            package: "shop.entity".into(),
            ..Default::default()
        };
        let column = |name: &str| Column {
            name: name.into(),
            ..Default::default()
        };
        let table = Table {
            name: "order".into(),
            columns: vec![
                column("order_no"),
                Column {
                    key: true,
                    counts: true,
                    jdbc_type: types::BIGINT,
                    ..column("id")
                },
                Column {
                    key: true,
                    jdbc_type: types::DATE,
                    ..column("start_day")
                },
                Column {
                    computed: true,
                    ..column("class")
                },
                column("a&b"),
            ],
            ..Default::default()
        };
        (style, table)
    }

    #[test]
    fn quotes_and_orders_keys_and_preserves_mapped_fields() {
        let (style, table) = example();
        let Sources { java, xml } = write(Kind::Mysql, "orders", &table, &style, "shop.mapper").unwrap();
        assert!(java.contains("import java.time.LocalDate;"));
        assert!(
            java.contains("Order findById(@Param(\"id\") Long id, @Param(\"startDay\") LocalDate startDay);")
        );
        assert!(xml.contains("<mapper namespace=\"shop.mapper.OrderMapper\">"));
        assert!(xml.contains("column=\"class\" property=\"classValue\""));
        assert!(xml.find("<id ").unwrap() < xml.find("<result ").unwrap());
        assert_eq!(
            xml.matches("WHERE id = #{id} AND start_day = #{startDay}")
                .count(),
            3
        );
        assert!(
            xml.contains("INSERT INTO orders.\x60order\x60 (order_no, start_day, \x60a&amp;b\x60)"),
            "{xml}"
        );
        assert!(!xml.contains("#{classValue}"));
    }

    #[test]
    fn no_guessed_key_or_dynamic_identifiers() {
        let (style, mut table) = example();
        for column in &mut table.columns {
            column.key = false;
        }
        let generated = |t: &Table| write(Kind::Sqlite, "", t, &style, "shop.mapper");
        let basic = generated(&table).unwrap();
        assert!(!basic.xml.contains("<update"));
        assert!(!basic.xml.contains("<delete"));
        table.kind = TableKind::View;
        assert!(!generated(&table).unwrap().xml.contains("<insert"));
        table.columns[1].name = "orderNo".into();
        assert!(generated(&table).is_none());
        table.columns[1].name = "${id}".into();
        assert!(generated(&table).is_none());
    }
}
