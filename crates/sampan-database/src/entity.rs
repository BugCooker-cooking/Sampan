//! A Java class for the rows of a table.

pub mod mapper;

use crate::kind::Kind;
use crate::rows::types;
use crate::structure::{Column, Table};
use crate::words::parts;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write;
use ts_rs::TS;

/// What ties the class to the table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EntityMapping {
    /// Nothing: a class like any other.
    #[default]
    None,
    MybatisPlus,
    /// With the annotations of `javax.persistence`, as before Spring Boot 3.
    Javax,
    Jakarta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntityStyle {
    pub package: String,
    pub name: String,
    pub mapping: EntityMapping,
    /// Lombok writes the getters and setters.
    pub lombok: bool,
}

/// The name of a class for a table: `t_order_item` is `OrderItem`.
pub fn class_name(table: &str) -> String {
    let parts = parts(table);
    let is_prefix = parts.len() > 1 && ["t", "tb", "tbl"].contains(&parts[0].as_str());
    let name: String = parts[usize::from(is_prefix)..].iter().map(|p| large(p)).collect();
    valid(name)
}

/// The name of a field for a column: `user_name` is `userName`.
pub fn field_name(column: &str) -> String {
    let parts = parts(column);
    let mut name = String::new();
    for (i, part) in parts.iter().enumerate() {
        name.push_str(&if i == 0 { part.clone() } else { large(part) });
    }
    let name = valid(name);
    if KEYWORDS.contains(&name.as_str()) {
        format!("{name}Value")
    } else {
        name
    }
}

pub fn is_java_name(name: &str) -> bool {
    let mut chars = name.chars();
    !KEYWORDS.contains(&name)
        && name != "_"
        && chars
            .next()
            .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '$'))
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
}

const KEYWORDS: [&str; 53] = [
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
];

fn large(part: &str) -> String {
    let mut chars = part.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn valid(name: String) -> String {
    if name.starts_with(|c: char| c.is_alphabetic()) {
        name
    } else {
        format!("_{name}")
    }
}

/// The type of a field, and what has to be imported for it.
fn java_type(column: &Column) -> (&'static str, Option<&'static str>) {
    let type_name = column.type_name.to_lowercase();
    let is_bit = type_name == "bit(1)" || type_name == "bit";
    match column.jdbc_type {
        types::BOOLEAN => ("Boolean", None),
        types::BIT if is_bit || type_name.starts_with("bool") => ("Boolean", None),
        // A flag by its name: `is_deleted`.
        types::TINYINT | types::BIT
            if type_name == "tinyint(1)" && column.name.to_lowercase().starts_with("is_") =>
        {
            ("Boolean", None)
        }
        types::TINYINT | types::SMALLINT => ("Integer", None),
        types::INTEGER if type_name.contains("unsigned") => ("Long", None),
        types::INTEGER => ("Integer", None),
        types::BIGINT => ("Long", None),
        types::REAL => ("Float", None),
        types::FLOAT | types::DOUBLE => ("Double", None),
        types::DECIMAL | types::NUMERIC => ("BigDecimal", Some("java.math.BigDecimal")),
        types::DATE => ("LocalDate", Some("java.time.LocalDate")),
        types::TIME => ("LocalTime", Some("java.time.LocalTime")),
        types::TIMESTAMP => ("LocalDateTime", Some("java.time.LocalDateTime")),
        types::TIMESTAMP_WITH_ZONE => ("OffsetDateTime", Some("java.time.OffsetDateTime")),
        types::BIT | types::BINARY | types::VARBINARY | types::LONGVARBINARY | types::BLOB => {
            ("byte[]", None)
        }
        _ => ("String", None),
    }
}

fn comment(out: &mut String, indent: &str, text: &str) {
    // This would end the comment early.
    // Java processes Unicode escapes before it recognises comments.
    let text = text.replace("*/", "* /").replace("\\u", "&#92;u");
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return;
    }
    let _ = writeln!(out, "{indent}/**");
    for line in lines {
        let _ = writeln!(out, "{indent} * {line}");
    }
    let _ = writeln!(out, "{indent} */");
}

fn in_quotes(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn write(kind: Kind, schema: &str, table: &Table, style: &EntityStyle) -> String {
    let is_jpa = matches!(style.mapping, EntityMapping::Javax | EntityMapping::Jakarta);
    let persistence = if style.mapping == EntityMapping::Javax {
        "javax.persistence"
    } else {
        "jakarta.persistence"
    };
    const PLUS: &str = "com.baomidou.mybatisplus.annotation";
    let mut imports: BTreeSet<String> = BTreeSet::new();
    let mut head = String::new();
    let mut body = String::new();

    comment(&mut head, "", &table.comment);
    if style.lombok {
        // Entities of JPA must not be compared by all of their fields.
        let names: &[&str] = if is_jpa { &["Getter", "Setter"] } else { &["Data"] };
        for name in names {
            imports.insert(format!("lombok.{name}"));
            let _ = writeln!(head, "@{name}");
        }
    }
    if style.mapping == EntityMapping::MybatisPlus {
        imports.insert(format!("{PLUS}.TableName"));
        let _ = writeln!(head, "@TableName({})", in_quotes(&kind.name_of(&table.name)));
    }
    if is_jpa {
        imports.insert(format!("{persistence}.Entity"));
        imports.insert(format!("{persistence}.Table"));
        let place = if schema.is_empty() || kind.is_mysql() {
            String::new()
        } else {
            format!(", schema = {}", in_quotes(schema))
        };
        let _ = writeln!(head, "@Entity\n@Table(name = {}{place})", in_quotes(&table.name));
    }

    let keys = table.columns.iter().filter(|c| c.key).count();
    let mut fields = Vec::new();
    for column in &table.columns {
        let (java, import) = java_type(column);
        imports.extend(import.map(str::to_owned));
        let name = field_name(&column.name);
        body.push('\n');
        comment(&mut body, "    ", &column.comment);
        if style.mapping == EntityMapping::MybatisPlus {
            // It finds `user_name` for `userName` by itself, but no more than that.
            let is_usual =
                snake(&name) == column.name.to_lowercase() && kind.name_of(&column.name) == column.name;
            let written = in_quotes(&kind.name_of(&column.name));
            if column.key && keys == 1 {
                imports.insert(format!("{PLUS}.TableId"));
                let value = (!is_usual).then(|| format!("value = {written}"));
                let counts = column.counts.then(|| {
                    imports.insert(format!("{PLUS}.IdType"));
                    "type = IdType.AUTO".to_owned()
                });
                let inner: Vec<String> = value.into_iter().chain(counts).collect();
                let inner = if inner.is_empty() {
                    String::new()
                } else {
                    format!("({})", inner.join(", "))
                };
                let _ = writeln!(body, "    @TableId{inner}");
            } else if !is_usual {
                imports.insert(format!("{PLUS}.TableField"));
                let _ = writeln!(body, "    @TableField({written})");
            }
        }
        if is_jpa {
            if column.key {
                imports.insert(format!("{persistence}.Id"));
                body.push_str("    @Id\n");
            }
            if column.counts {
                imports.insert(format!("{persistence}.GeneratedValue"));
                imports.insert(format!("{persistence}.GenerationType"));
                body.push_str("    @GeneratedValue(strategy = GenerationType.IDENTITY)\n");
            }
            if name != column.name {
                imports.insert(format!("{persistence}.Column"));
                let _ = writeln!(body, "    @Column(name = {})", in_quotes(&column.name));
            }
        }
        let _ = writeln!(body, "    private {java} {name};");
        fields.push((java, name));
    }
    if !style.lombok {
        for (java, name) in &fields {
            let large = accessor(name);
            let _ = write!(
                body,
                "\n    public {java} get{large}() {{\n        return {name};\n    }}\n\
                 \n    public void set{large}({java} {name}) {{\n        this.{name} = {name};\n    }}\n"
            );
        }
    }

    let mut out = String::new();
    if !style.package.is_empty() {
        let _ = write!(out, "package {};\n\n", style.package);
    }
    // As IDEA sorts them: those of others first, then those of Java.
    let is_java = |i: &&String| i.starts_with("java.") || i.starts_with("javax.");
    let (java, others): (Vec<&String>, Vec<&String>) = imports.iter().partition(is_java);
    let (javax, java): (Vec<&String>, Vec<&String>) = java.into_iter().partition(|i| i.starts_with("javax."));
    for group in [others, javax.into_iter().chain(java).collect()] {
        if !group.is_empty() {
            for import in group {
                let _ = writeln!(out, "import {import};");
            }
            out.push('\n');
        }
    }
    let _ = write!(out, "{head}public class {} {{\n{body}}}\n", style.name);
    out
}

/// `userName` is `user_name`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_uppercase() {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// What follows `get`: `aBc` stays as it is, as beans have it.
fn accessor(name: &str) -> String {
    let second_is_large = name.chars().nth(1).is_some_and(char::is_uppercase);
    if second_is_large {
        name.to_owned()
    } else {
        large(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> Table {
        let column = |name: &str, jdbc_type, type_name: &str, comment: &str| Column {
            name: name.to_owned(),
            jdbc_type,
            type_name: type_name.to_owned(),
            comment: comment.to_owned(),
            ..Column::default()
        };
        Table {
            name: "t_user".to_owned(),
            comment: "用户".to_owned(),
            columns: vec![
                Column {
                    key: true,
                    counts: true,
                    ..column("id", types::BIGINT, "bigint", "编号")
                },
                column("user_name", types::VARCHAR, "varchar(20)", ""),
                column("desc", types::VARCHAR, "varchar(20)", "two\nlines */"),
                column("created_at", types::TIMESTAMP, "datetime", ""),
                column("is_vip", types::TINYINT, "tinyint(1)", ""),
            ],
            ..Table::default()
        }
    }

    #[test]
    fn names_are_those_of_java() {
        assert_eq!(class_name("t_order_item"), "OrderItem");
        assert_eq!(class_name("SYS_USER"), "SysUser");
        assert_eq!(class_name("orderItem"), "OrderItem");
        assert_eq!(class_name("t"), "T");
        assert_eq!(field_name("USER_NAME"), "userName");
        assert_eq!(field_name("createdAt"), "createdAt");
        assert_eq!(field_name("class"), "classValue");
        assert_eq!(field_name("2nd"), "_2nd");
        assert_eq!(field_name("姓名"), "姓名");
    }

    #[test]
    fn a_class_for_mybatis_plus() {
        let style = EntityStyle {
            package: "shop.entity".to_owned(),
            name: "User".to_owned(),
            mapping: EntityMapping::MybatisPlus,
            lombok: true,
        };
        assert_eq!(
            write(Kind::Mysql, "shop", &user(), &style),
            "package shop.entity;

import com.baomidou.mybatisplus.annotation.IdType;
import com.baomidou.mybatisplus.annotation.TableField;
import com.baomidou.mybatisplus.annotation.TableId;
import com.baomidou.mybatisplus.annotation.TableName;
import lombok.Data;

import java.time.LocalDateTime;

/**
 * 用户
 */
@Data
@TableName(\"t_user\")
public class User {

    /**
     * 编号
     */
    @TableId(type = IdType.AUTO)
    private Long id;

    private String userName;

    /**
     * two
     * lines * /
     */
    @TableField(\"`desc`\")
    private String desc;

    private LocalDateTime createdAt;

    private Boolean isVip;
}
"
        );
    }

    #[test]
    fn a_class_for_jpa_without_lombok() {
        let style = EntityStyle {
            name: "User".to_owned(),
            mapping: EntityMapping::Jakarta,
            ..EntityStyle::default()
        };
        let text = write(Kind::Postgres, "public", &user(), &style);
        assert!(text.starts_with("import jakarta.persistence.Column;\nimport jakarta.persistence.Entity;\n"));
        assert!(
            text.contains("@Entity\n@Table(name = \"t_user\", schema = \"public\")\npublic class User {")
        );
        assert!(text.contains(
            "    @Id\n    @GeneratedValue(strategy = GenerationType.IDENTITY)\n    private Long id;"
        ));
        assert!(text.contains("    @Column(name = \"user_name\")\n    private String userName;"));
        assert!(text.contains(
            "    public void setUserName(String userName) {\n        this.userName = userName;\n    }\n"
        ));
        let plain = write(Kind::Mysql, "", &user(), &EntityStyle::default());
        assert!(!plain.contains('@'));
    }
}
