//! The tables that the classes of a project say they are for, with
//! `@TableName("t_order")` or `@Table(name = "t_order")`. A project without a
//! script for its tables still has these.

use super::parameters::{Scope, Shape, shown};
use crate::files::decode;
use crate::nav::javadoc_at;
use crate::project::{Snapshot, View};
use rayon::prelude::*;
use sampan_database::structure::{Column, Table};
use sampan_database::words;
use sampan_java::decl::{Annotation, Member, MemberKind, TypeDecl, TypeKind, TypeRef};
use sampan_java::syntax;
use sampan_java::types::{Found, Graph, TypeEntry};
use std::collections::BTreeMap;
use std::path::Path;

/// A table, and the class that says so.
pub(super) struct Mapped {
    pub table: Table,
    pub class: TypeEntry,
    /// The fields of its columns, in their order.
    pub fields: Vec<Found>,
}

/// The text between the quotes, if it is written there.
fn text(argument: Option<&str>) -> Option<String> {
    let inner = argument?.trim().strip_prefix('"')?.strip_suffix('"')?;
    let name = inner.trim_matches(['`', '[', ']', '\\', '"']);
    (!name.is_empty()).then(|| name.to_owned())
}

/// The table that a class names. What it would be called without a name
/// depends on the configuration, so then there is none.
pub(super) fn table_name(decl: &TypeDecl) -> Option<String> {
    let of = |annotation: &str, key: &str| text(decl.annotation(annotation)?.arg(key));
    let name = of("TableName", "value").or_else(|| of("Table", "name"))?;
    let name = name.rsplit('.').next().unwrap_or(&name);
    Some(name.trim_matches(['`', '"', '\\']).to_owned())
}

/// What somebody has written about it for others to read.
fn comment(annotations: &[Annotation]) -> String {
    const WORDS: [(&str, &[&str]); 4] = [
        ("Schema", &["description", "title", "name"]),
        ("ApiModelProperty", &["value", "notes"]),
        ("ApiModel", &["description", "value"]),
        ("Comment", &["value"]),
    ];
    let of = |(name, keys): (&str, &[&str])| {
        let annotation = annotations.iter().find(|a| a.simple_name() == name)?;
        keys.iter().find_map(|key| text(annotation.arg(key)))
    };
    WORDS.into_iter().find_map(of).unwrap_or_default()
}

/// The name of the column for a field, if there is one.
fn column_name(field: &Member, scope: &Scope, ty: &TypeRef) -> Option<String> {
    let of = |annotation: &str, key: &str| text(field.annotation(annotation)?.arg(key));
    let in_table = field.annotation("TableField");
    let is_left_out = field.annotation("Transient").is_some()
        || in_table.is_some_and(|a| a.arg("exist").is_some_and(|e| e.trim() == "false"));
    if is_left_out {
        return None;
    }
    let named = of("TableId", "value")
        .or_else(|| of("TableField", "value"))
        .or_else(|| of("Column", "name"))
        .or_else(|| of("JoinColumn", "name"));
    if named.is_some() {
        return named;
    }
    // Other objects have tables of their own.
    let is_value = matches!(scope.shape(ty), Shape::Single | Shape::Unknown)
        || in_table.is_some_and(|a| a.arg("typeHandler").is_some())
        || field.annotation("Convert").is_some()
        || field.annotation("Embedded").is_none() && field.annotation("Column").is_some();
    is_value.then(|| words::parts(&field.name).join("_"))
}

/// The column a field is for, as far as the class says so.
pub(super) fn column_for(field: &Found, graph: Graph) -> Option<String> {
    let ty = graph.member_type(field, &field.member().ty);
    column_name(field.member(), &Scope::empty(graph), &ty)
}

/// All tables that classes of the project are for.
pub(super) fn tables(snapshot: &Snapshot) -> Vec<Mapped> {
    let mut found: Vec<Mapped> = Vec::new();
    for class in snapshot.index.types() {
        if class.decl.kind != TypeKind::Class {
            continue;
        }
        let Some(name) = table_name(&class.decl) else {
            continue;
        };
        let path = crate::index::source_path(class).unwrap_or(Path::new(""));
        let view = View::new(snapshot, path);
        let graph = Graph { types: &view };
        let scope = Scope::empty(graph);
        let mut columns: Vec<Column> = Vec::new();
        let mut fields = Vec::new();
        for one in graph.members(&TypeRef::new(class.decl.name.clone())) {
            let field = one.member();
            if field.kind != MemberKind::Field || field.is_static() {
                continue;
            }
            let ty = graph.member_type(&one, &field.ty);
            let Some(name) = column_name(field, &scope, &ty) else {
                continue;
            };
            if columns.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let key = field.annotation("TableId").is_some() || field.annotation("Id").is_some();
            columns.push(Column {
                name,
                // The type in the database is not known.
                type_name: shown(&ty),
                nullable: !key,
                comment: comment(&field.annotations),
                key,
                ..Column::default()
            });
            fields.push(one);
        }
        found.push(Mapped {
            table: Table {
                name,
                comment: comment(&class.decl.annotations),
                columns,
                ..Table::default()
            },
            class: class.clone(),
            fields,
        });
    }
    // Two classes can be for the same table. The one that says more counts.
    found.sort_by_key(|m| {
        let name = m.table.name.to_lowercase();
        (
            name,
            std::cmp::Reverse(m.table.columns.len()),
            m.class.decl.name.clone(),
        )
    });
    found.dedup_by(|b, a| a.table.name.eq_ignore_ascii_case(&b.table.name));
    add_comments(&mut found);
    found
}

/// Where a comment can be: above a class, or above one of its fields.
#[derive(Clone, Copy)]
struct Place {
    table: usize,
    column: Option<usize>,
    offset: u32,
}

/// Most classes say what a field is for in the comment above it.
fn add_comments(all: &mut [Mapped]) {
    // Several classes can have the fields of one they extend.
    let mut places: BTreeMap<&Path, Vec<Place>> = BTreeMap::new();
    for (table, mapped) in all.iter().enumerate() {
        let of_class = (&mapped.class, None, mapped.class.decl.span.offset);
        let fields = mapped.fields.iter().enumerate();
        let of_fields = fields.map(|(i, field)| (&field.owner, Some(i), field.member().span.offset));
        for (class, column, offset) in std::iter::once(of_class).chain(of_fields) {
            if let Some(path) = crate::index::source_path(class) {
                let place = Place {
                    table,
                    column,
                    offset,
                };
                places.entry(path).or_default().push(place);
            }
        }
    }
    let read = |(path, places): (&&Path, &Vec<Place>)| {
        let text = std::fs::read(path).ok().and_then(decode).map(|(text, _)| text);
        let text = text.unwrap_or_default();
        let tree = syntax::parse(&text);
        let comments = places.iter().filter_map(|place| {
            let comment = javadoc_at(&text, &tree, place.offset as usize)?;
            let first = comment.lines().find(|l| !l.trim().is_empty())?.trim();
            (!first.starts_with('@')).then(|| (*place, first.to_owned()))
        });
        comments.collect::<Vec<_>>()
    };
    let comments: Vec<_> = places.par_iter().flat_map_iter(read).collect();
    for (place, comment) in comments {
        let table = &mut all[place.table].table;
        let known = match place.column {
            Some(column) => &mut table.columns[column].comment,
            None => &mut table.comment,
        };
        if known.is_empty() {
            *known = comment;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_name_their_tables() {
        let name = |code: &str| table_name(&sampan_java::syntax::read(code).types[0]);
        assert_eq!(
            name("@TableName(\"t_order\") class A {}").as_deref(),
            Some("t_order")
        );
        assert_eq!(
            name("@TableName(value = \"`shop`.`t_order`\", autoResultMap = true) class A {}").as_deref(),
            Some("t_order")
        );
        assert_eq!(
            name("@Entity @Table(name = \"orders\", schema = \"shop\") class A {}").as_deref(),
            Some("orders")
        );
        assert_eq!(name("@TableName class Order {}"), None);
        assert_eq!(name("@Entity class Order {}"), None);
        assert_eq!(name("@TableName(Names.ORDER) class Order {}"), None);
    }
}
