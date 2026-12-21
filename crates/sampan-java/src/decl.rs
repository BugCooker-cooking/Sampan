//! Declarations, the common ground between source code and class files.

use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct Flags: u16 {
        const PUBLIC = 1;
        const PRIVATE = 1 << 1;
        const PROTECTED = 1 << 2;
        const STATIC = 1 << 3;
        const FINAL = 1 << 4;
        const ABSTRACT = 1 << 5;
        const DEFAULT = 1 << 6;
        const VARARGS = 1 << 7;
        /// Made by Lombok; there is no such code in the file.
        const GENERATED = 1 << 8;
        /// The class file does not say what the parameters are called, so their
        /// names are made up.
        const UNNAMED = 1 << 9;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TypeKind {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MemberKind {
    Field,
    EnumConstant,
    Method,
    Constructor,
}

impl MemberKind {
    pub fn is_callable(self) -> bool {
        matches!(self, MemberKind::Method | MemberKind::Constructor)
    }
}

/// A range on one line. Columns count UTF-16 units, as editors do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Span {
    /// Counted from 0.
    pub line: u32,
    pub column: u32,
    pub end_column: u32,
    /// Byte offset of the start.
    #[serde(skip)]
    pub offset: u32,
}

/// A type as it is mentioned.
///
/// In declarations from source the name is what the author wrote. In class
/// files and in inferred types it is the canonical name. Type variables start
/// with `#`, `?` is an unknown type, and wildcards are replaced by their bound.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TypeRef {
    pub name: String,
    pub args: Vec<TypeRef>,
    pub dims: u8,
    /// Only means something for an argument of another type.
    pub wild: Wild,
}

/// Whether a type argument is `? extends T` or `? super T`. This only matters
/// where the type is written down, so all of them count as equal.
#[derive(Debug, Clone, Copy, Default)]
pub enum Wild {
    #[default]
    No,
    Extends,
    Super,
}

impl PartialEq for Wild {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Wild {}

impl std::hash::Hash for Wild {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl Wild {
    pub fn or(self, other: Wild) -> Wild {
        if matches!(self, Wild::No) { other } else { self }
    }
}

impl TypeRef {
    pub fn new(name: impl Into<String>) -> Self {
        TypeRef {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn unknown() -> Self {
        TypeRef::new("?")
    }

    pub fn is_unknown(&self) -> bool {
        self.name == "?"
    }

    pub fn is_primitive(&self) -> bool {
        self.dims == 0 && is_primitive(&self.name)
    }

    pub fn variable(&self) -> Option<&str> {
        self.name.strip_prefix('#')
    }

    /// `Map<String, List<Order>>[]`, with simple names.
    pub fn display(&self) -> String {
        let mut out = match self.variable() {
            Some(v) => v.split('@').next().unwrap_or(v).to_owned(),
            None if self.is_unknown() => "?".to_owned(),
            None => self.name.rsplit('.').next().unwrap_or(&self.name).to_owned(),
        };
        if !self.args.is_empty() {
            let args: Vec<_> = self.args.iter().map(TypeRef::display).collect();
            out = format!("{out}<{}>", args.join(", "));
        }
        out + &"[]".repeat(self.dims as usize)
    }
}

pub fn is_primitive(name: &str) -> bool {
    matches!(
        name,
        "int" | "long" | "boolean" | "double" | "float" | "char" | "byte" | "short" | "void"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeParam {
    pub name: String,
    pub bound: Option<TypeRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: TypeRef,
    /// Those of source code only.
    pub annotations: Vec<Annotation>,
}

impl Param {
    pub fn new(name: impl Into<String>, ty: TypeRef) -> Self {
        Param {
            name: name.into(),
            ty,
            annotations: Vec::new(),
        }
    }

    pub fn annotation(&self, simple_name: &str) -> Option<&Annotation> {
        self.annotations.iter().find(|a| a.simple_name() == simple_name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    /// As written, without the `@`.
    pub name: String,
    /// The text between the parentheses.
    pub args: String,
}

impl Annotation {
    pub fn simple_name(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    /// The text given for `key`, or the single unnamed value for `value`.
    pub fn arg(&self, key: &str) -> Option<&str> {
        let mut depth = 0i32;
        let mut quoted = false;
        let mut start = 0;
        let mut parts = Vec::new();
        for (i, c) in self.args.char_indices() {
            match c {
                '"' if !self.args[..i].ends_with('\\') => quoted = !quoted,
                '(' | '{' if !quoted => depth += 1,
                ')' | '}' if !quoted => depth -= 1,
                ',' if !quoted && depth == 0 => {
                    parts.push(&self.args[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        parts.push(&self.args[start..]);
        parts
            .into_iter()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .find_map(|part| {
                match part
                    .split_once('=')
                    .filter(|(name, _)| name.trim().chars().all(char::is_alphanumeric))
                {
                    Some((name, value)) => (name.trim() == key).then(|| value.trim()),
                    None => (key == "value").then_some(part),
                }
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub kind: MemberKind,
    pub flags: Flags,
    /// The type of a field or the return type of a method.
    pub ty: TypeRef,
    pub params: Vec<Param>,
    pub type_params: Vec<TypeParam>,
    /// The exceptions after `throws`.
    pub throws: Vec<TypeRef>,
    pub annotations: Vec<Annotation>,
    pub span: Span,
}

impl Member {
    pub fn is_static(&self) -> bool {
        self.flags.contains(Flags::STATIC)
    }

    pub fn accepts(&self, args: usize) -> bool {
        args == self.params.len() || self.flags.contains(Flags::VARARGS) && args + 1 >= self.params.len()
    }

    pub fn annotation(&self, simple_name: &str) -> Option<&Annotation> {
        self.annotations.iter().find(|a| a.simple_name() == simple_name)
    }

    /// `create(Long id, OrderDTO dto)` for callables, the name otherwise.
    pub fn signature(&self) -> String {
        if !self.kind.is_callable() {
            return self.name.clone();
        }
        let last = self.params.len().wrapping_sub(1);
        let params: Vec<_> = self
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let ty = p.ty.display();
                let varargs = i == last && self.flags.contains(Flags::VARARGS);
                let ty = if varargs {
                    format!("{}...", ty.trim_end_matches("[]"))
                } else {
                    ty
                };
                format!("{ty} {}", p.name)
            })
            .collect();
        format!("{}({})", self.name, params.join(", "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDecl {
    /// `com.acme.Order.Item`
    pub name: String,
    pub kind: TypeKind,
    pub flags: Flags,
    pub type_params: Vec<TypeParam>,
    pub superclass: Option<TypeRef>,
    pub interfaces: Vec<TypeRef>,
    pub annotations: Vec<Annotation>,
    pub members: Vec<Member>,
    pub span: Span,
}

impl TypeDecl {
    pub fn simple_name(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }

    pub fn annotation(&self, simple_name: &str) -> Option<&Annotation> {
        self.annotations.iter().find(|a| a.simple_name() == simple_name)
    }

    pub fn is_interface(&self) -> bool {
        matches!(self.kind, TypeKind::Interface | TypeKind::Annotation)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// Without `.*`.
    pub path: String,
    pub is_static: bool,
    pub wildcard: bool,
}

/// What a source file declares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceUnit {
    pub package: String,
    pub imports: Vec<Import>,
    /// Nested types come after the type that contains them.
    pub types: Vec<TypeDecl>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_arguments() {
        let a = |args: &str| Annotation {
            name: "RequestMapping".into(),
            args: args.into(),
        };
        assert_eq!(a(r#""/orders""#).arg("value"), Some(r#""/orders""#));
        assert_eq!(
            a(r#"path = "/a,b", method = {GET, POST}"#).arg("method"),
            Some("{GET, POST}")
        );
        assert_eq!(a(r#"path = "/a,b", method = {GET, POST}"#).arg("value"), None);
        assert_eq!(a(r#""/q?x=1""#).arg("value"), Some(r#""/q?x=1""#));
    }
}
