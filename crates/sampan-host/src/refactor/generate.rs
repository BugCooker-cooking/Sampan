//! Writes members of classes: constructors, accessors, `equals`, and methods
//! that a class inherits and has to or wants to write itself.

use super::code::*;
use crate::error::{ErrorCode, HostError, Result};
use crate::nav::Document;
use crate::project::Project;
use sampan_java::decl::*;
use sampan_java::infer::Analysis;
use sampan_java::names;
use sampan_java::syntax::{child_of_kind, children, is_name, param_type, text_of, type_kind, with_dims};
use sampan_java::types::{Found, boxed};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use tree_sitter::Node;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Generated {
    Constructor,
    Getters,
    Setters,
    /// Getters and setters.
    Accessors,
    /// `equals` and `hashCode`
    Equals,
    ToString,
    Override,
    Implement,
}

/// What can be written into the class at the cursor.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassMembers {
    pub name: String,
    pub can: Vec<Generated>,
    pub fields: Vec<FieldChoice>,
    pub methods: Vec<MethodChoice>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FieldChoice {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub is_static: bool,
    pub is_final: bool,
    /// Where it is declared. Such a field is nothing for a constructor if it
    /// is final.
    pub has_value: bool,
    pub has_getter: bool,
    pub has_setter: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MethodChoice {
    pub id: String,
    pub signature: String,
    #[serde(rename = "type")]
    pub ty: String,
    /// The type it comes from.
    pub owner: String,
    /// Somebody has to write it.
    pub is_abstract: bool,
}

/// A field as it is written in the class.
struct Field {
    name: String,
    ty: TypeRef,
    is_static: bool,
    is_final: bool,
    has_value: bool,
}

/// A class whose members are being written.
pub struct Class<'d> {
    pub analysis: &'d Analysis<'d>,
    pub body: Node<'d>,
    /// With its own type parameters. For an anonymous class, what it extends.
    pub ty: TypeRef,
    anonymous: bool,
    kind: TypeKind,
}

impl<'d> Class<'d> {
    /// The innermost class at an offset. Its header belongs to it.
    pub fn at(analysis: &'d Analysis<'d>, offset: usize) -> Option<Self> {
        let root = analysis.tree.root_node();
        let node = root.descendant_for_byte_range(offset, offset)?;
        let is_one = |n: &Node<'d>| {
            type_kind(*n).is_some()
                || n.kind() == "class_body"
                    && n.parent()
                        .is_some_and(|p| p.kind() == "object_creation_expression")
        };
        let found = around(node, &is_one).or_else(|| children(root).find(|c| type_kind(*c).is_some()))?;
        Self::of(analysis, found)
    }

    /// `node` is a declaration or the body of an anonymous class.
    pub fn of(analysis: &'d Analysis<'d>, node: Node<'d>) -> Option<Self> {
        if let Some(kind) = type_kind(node) {
            let name = node.child_by_field_name("name")?;
            return Some(Class {
                analysis,
                body: node.child_by_field_name("body")?,
                ty: analysis.this_types(name).into_iter().next()?,
                anonymous: false,
                kind,
            });
        }
        Some(Class {
            analysis,
            body: node,
            ty: analysis.type_at(node.parent()?.child_by_field_name("type")?),
            anonymous: true,
            kind: TypeKind::Class,
        })
    }

    fn simple_name(&self) -> &str {
        self.ty.name.rsplit('.').next().unwrap_or(&self.ty.name)
    }

    fn is_abstract(&self) -> bool {
        !self.anonymous && self.body.parent().is_some_and(|d| has_modifier(d, "abstract"))
    }

    fn fields(&self) -> Vec<Field> {
        let text = self.analysis.text;
        let mut out = Vec::new();
        if self.kind == TypeKind::Record {
            let parts = self
                .body
                .parent()
                .and_then(|d| d.child_by_field_name("parameters"));
            for p in parts.into_iter().flat_map(children) {
                if let (Some(name), Some(ty)) = (p.child_by_field_name("name"), p.child_by_field_name("type"))
                {
                    out.push(Field {
                        name: text_of(name, text).to_owned(),
                        ty: with_dims(self.analysis.type_at(ty), p, text),
                        is_static: false,
                        is_final: true,
                        has_value: false,
                    });
                }
            }
        }
        for field in members_in(self.body)
            .into_iter()
            .filter(|m| m.kind() == "field_declaration")
        {
            let Some(ty) = field
                .child_by_field_name("type")
                .map(|t| self.analysis.type_at(t))
            else {
                continue;
            };
            for d in children(field).filter(|c| c.kind() == "variable_declarator") {
                let Some(name) = d.child_by_field_name("name") else {
                    continue;
                };
                out.push(Field {
                    name: text_of(name, text).to_owned(),
                    ty: with_dims(ty.clone(), d, text),
                    is_static: has_modifier(field, "static"),
                    is_final: has_modifier(field, "final"),
                    has_value: d.child_by_field_name("value").is_some(),
                });
            }
        }
        out
    }

    /// The methods that are in the class, also those that Lombok adds.
    fn own_methods(&self) -> Vec<(String, Vec<String>)> {
        if !self.anonymous {
            let all = self.analysis.graph.members(&self.ty);
            return all
                .iter()
                .filter(|f| f.owner.decl.name == self.ty.name && f.member().kind == MemberKind::Method)
                .map(|f| self.key(f))
                .collect();
        }
        let text = self.analysis.text;
        members_in(self.body)
            .into_iter()
            .filter(|m| m.kind() == "method_declaration")
            .filter_map(|m| {
                let params = children(m.child_by_field_name("parameters")?)
                    .filter(|p| matches!(p.kind(), "formal_parameter" | "spread_parameter"))
                    .map(|p| erased(&param_type(p, text), &[]));
                let name = text_of(m.child_by_field_name("name")?, text);
                Some((name.to_owned(), params.collect()))
            })
            .collect()
    }

    /// Tells methods apart, with what the class puts in for type parameters.
    fn key(&self, found: &Found) -> (String, Vec<String>) {
        let m = found.member();
        let own: Vec<_> = m.type_params.iter().map(|p| p.name.as_str()).collect();
        let params = m
            .params
            .iter()
            .map(|p| erased(&self.analysis.graph.member_type(found, &p.ty), &own));
        (m.name.clone(), params.collect())
    }

    /// The methods that can be written here, those of the nearest types first.
    pub fn inherited(&self) -> Vec<Found> {
        let own = self.own_methods();
        let package = &self.analysis.unit.package;
        let mut order: Vec<(String, Vec<String>)> = Vec::new();
        let mut best: HashMap<(String, Vec<String>), Found> = HashMap::new();
        // All of them, because a class can have what an interface asks for.
        let graph = &self.analysis.graph;
        let mut all: Vec<Found> = Vec::new();
        graph.walk(&self.ty, |current, entry| {
            let generics = graph.generics(entry, current);
            all.extend((0..entry.decl.members.len()).map(|index| Found {
                owner: entry.clone(),
                index,
                generics: generics.clone(),
            }));
            None::<()>
        });
        for found in all {
            let m = found.member();
            if m.kind != MemberKind::Method || !self.anonymous && found.owner.decl.name == self.ty.name {
                continue;
            }
            let key = self.key(&found);
            if own.contains(&key) {
                continue;
            }
            match best.get(&key) {
                // What a class has counts more than what an interface wants.
                Some(other) if !other.owner.decl.is_interface() || found.owner.decl.is_interface() => {}
                Some(_) => drop(best.insert(key, found)),
                None => {
                    order.push(key.clone());
                    best.insert(key, found);
                }
            }
        }
        let in_interface = matches!(self.kind, TypeKind::Interface | TypeKind::Annotation);
        let can_write = |f: &Found| {
            let m = f.member();
            // An interface has no say in what every object can do.
            if in_interface && f.owner.decl.name == "java.lang.Object" {
                return false;
            }
            let theirs = f.owner.decl.name.strip_prefix(package.as_str());
            let is_near =
                theirs.is_some_and(|r| r.starts_with('.') && r[1..].starts_with(char::is_uppercase));
            !m.flags.intersects(Flags::PRIVATE | Flags::STATIC | Flags::FINAL)
                && (m.flags.intersects(Flags::PUBLIC | Flags::PROTECTED) || is_near)
        };
        order
            .iter()
            .filter_map(|k| best.remove(k))
            .filter(can_write)
            .collect()
    }

    /// Those without which the class does not compile.
    pub fn missing(&self) -> Vec<Found> {
        if matches!(self.kind, TypeKind::Interface | TypeKind::Annotation) || self.is_abstract() {
            return Vec::new();
        }
        let mut all = self.inherited();
        all.retain(|f| f.member().flags.contains(Flags::ABSTRACT));
        all
    }

    /// Where a new member goes: behind the one at the cursor.
    fn place(&self, draft: &Draft, offset: usize, what: Generated) -> Place {
        let members = members_in(self.body);
        let is_field = |m: &Node| m.kind() == "field_declaration";
        let inside = offset > self.body.start_byte() && offset < self.body.end_byte();
        let mut last = if inside {
            members.iter().rposition(|m| m.start_byte() < offset)
        } else if what == Generated::Constructor {
            members.iter().rposition(is_field)
        } else {
            members.len().checked_sub(1)
        };
        // Not between fields.
        while let Some(i) = last
            && is_field(&members[i])
            && members.get(i + 1).is_some_and(is_field)
        {
            last = Some(i + 1);
        }
        draft.place_after(self.body, last.map(|i| members[i]))
    }
}

/// The simple name of a type with everything left out that the JVM does not
/// know. Type parameters of the method itself are counted instead.
fn erased(ty: &TypeRef, own: &[&str]) -> String {
    let name = match ty.variable().and_then(|v| own.iter().position(|o| *o == v)) {
        Some(position) => format!("#{position}"),
        None if ty.is_unknown() => "Object".to_owned(),
        None => ty.name.rsplit('.').next().unwrap_or(&ty.name).to_owned(),
    };
    name + &"[]".repeat(ty.dims.into())
}

/// `name` to `Name`, but `xAxis` stays, as JavaBeans want it.
fn property(name: &str) -> String {
    if name.chars().nth(1).is_some_and(char::is_uppercase) {
        name.to_owned()
    } else {
        names::capital(name)
    }
}

/// `isActive` is the property `active` if it is a `boolean`.
fn accessors(name: &str, ty: &TypeRef) -> (String, String) {
    let is_boolean = ty.is_primitive() && ty.name == "boolean";
    let bare = name
        .strip_prefix("is")
        .filter(|rest| is_boolean && rest.starts_with(char::is_uppercase));
    match bare {
        Some(bare) => (name.to_owned(), format!("set{bare}")),
        None => {
            let prefix = if is_boolean { "is" } else { "get" };
            let name = property(name);
            (format!("{prefix}{name}"), format!("set{name}"))
        }
    }
}

/// What a method returns that has nothing to say yet.
pub fn nothing_of(ty: &TypeRef) -> &'static str {
    match ty.name.as_str() {
        _ if ty.dims > 0 => "null",
        "boolean" => "false",
        "void" => "",
        _ if is_primitive(&ty.name) => "0",
        _ => "null",
    }
}

fn method_id(found: &Found) -> String {
    format!("{}#{}", found.owner.decl.name, found.member().signature())
}

impl Draft<'_> {
    /// A method that implements or overrides another one.
    fn overriding(&mut self, class: &Class, found: &Found, select: bool) -> String {
        let m = found.member();
        let graph = &class.analysis.graph;
        let at = class.body;
        let is_abstract = m.flags.contains(Flags::ABSTRACT);
        self.variables = m.type_params.iter().map(|p| p.name.clone()).collect();
        let type_params: Vec<_> = m
            .type_params
            .iter()
            .map(|p| match &p.bound {
                Some(b) => {
                    let bound = graph.member_type(found, b);
                    format!("{} extends {}", p.name, self.type_name(&bound, at))
                }
                None => p.name.clone(),
            })
            .collect();
        let ty = graph.member_type(found, &m.ty);
        let shown = self.type_name(&ty, at);
        let mut taken: Vec<String> = Vec::new();
        let last = m.params.len().wrapping_sub(1);
        let mut params = Vec::new();
        let names = self.param_names(found);
        for (i, (p, name)) in m.params.iter().zip(&names).enumerate() {
            let of = graph.member_type(found, &p.ty);
            let wanted = match is_name(name) {
                true => name.clone(),
                false => names::for_type(&of)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "value".into()),
            };
            let name = names::free(&wanted, |n| taken.iter().any(|t| t == n));
            let mut written = self.type_name(&of, at);
            if i == last && m.flags.contains(Flags::VARARGS) && written.ends_with("[]") {
                written.truncate(written.len() - 2);
                written += "...";
            }
            params.push(format!("{written} {name}"));
            taken.push(name);
        }
        let throws: Vec<_> = m
            .throws
            .iter()
            .map(|t| self.type_name(&graph.member_type(found, t), at))
            .collect();
        self.variables.clear();

        let in_interface = matches!(class.kind, TypeKind::Interface | TypeKind::Annotation);
        let modifier = match () {
            _ if in_interface => "default ",
            _ if m.flags.contains(Flags::PUBLIC) => "public ",
            _ if m.flags.contains(Flags::PROTECTED) => "protected ",
            _ => "",
        };
        let mark = |code: &str| if select { marked(code) } else { code.to_owned() };
        let body = if is_abstract {
            match nothing_of(&ty) {
                "" => mark(""),
                value => format!("return {};", mark(value)),
            }
        } else {
            // A default method has to be called by the name of its interface,
            // which is only possible if that is a direct parent.
            let direct = graph
                .supertypes(&class.ty)
                .iter()
                .any(|s| s.name == found.owner.decl.name);
            let of = match found.owner.decl.is_interface() {
                true if direct && !class.anonymous => {
                    format!("{}.super", self.class_name(&found.owner.decl.name, at))
                }
                _ => "super".to_owned(),
            };
            let call = mark(&format!("{of}.{}({})", m.name, taken.join(", ")));
            if ty.name == "void" {
                format!("{call};")
            } else {
                format!("return {call};")
            }
        };
        let type_params = match type_params.is_empty() {
            true => String::new(),
            false => format!("<{}> ", type_params.join(", ")),
        };
        let throws = match throws.is_empty() {
            true => String::new(),
            false => format!(" throws {}", throws.join(", ")),
        };
        // `void` methods get an empty line to write into.
        format!(
            "@Override\n{modifier}{type_params}{shown} {}({}){throws} {{\n    {body}\n}}",
            m.name,
            params.join(", ")
        )
    }

    fn constructor(&mut self, class: &Class, fields: &[&Field]) -> String {
        let at = class.body;
        let graph = &class.analysis.graph;
        let mut params = Vec::new();
        let mut taken: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
        let mut lines = Vec::new();
        let mut throws = Vec::new();
        // The superclass may want something as well.
        let parent = match class.kind {
            TypeKind::Class => graph.supertypes(&class.ty).into_iter().next(),
            _ => None,
        };
        let constructors = parent.map(|p| graph.constructors(&p)).unwrap_or_default();
        let visible = constructors
            .iter()
            .filter(|c| !c.member().flags.contains(Flags::PRIVATE));
        if let Some(of) = visible.min_by_key(|c| c.member().params.len()) {
            let m = of.member();
            let mut passed = Vec::new();
            let names = self.param_names(of);
            for (p, name) in m.params.iter().zip(&names) {
                let name = names::free(name, |n| taken.iter().any(|t| t == n));
                let ty = graph.member_type(of, &p.ty);
                params.push(format!("{} {name}", self.type_name(&ty, at)));
                passed.push(name.clone());
                taken.push(name);
            }
            if !passed.is_empty() {
                lines.push(format!("super({});", passed.join(", ")));
            }
            for t in &m.throws {
                throws.push(self.type_name(&graph.member_type(of, t), at));
            }
        }
        for f in fields {
            params.push(format!("{} {}", self.type_name(&f.ty, at), f.name));
            lines.push(format!("this.{0} = {0};", f.name));
        }
        let modifier = match class.kind {
            TypeKind::Enum => "",
            _ if class.is_abstract() => "protected ",
            _ => "public ",
        };
        let throws = match throws.is_empty() {
            true => String::new(),
            false => format!(" throws {}", throws.join(", ")),
        };
        let head = format!(
            "{modifier}{}({}){throws} {{",
            class.simple_name(),
            params.join(", ")
        );
        match lines.is_empty() {
            true => format!("{head}\n}}"),
            false => format!("{head}\n    {}\n}}", lines.join("\n    ")),
        }
    }

    fn getter(&mut self, class: &Class, f: &Field) -> String {
        let (name, _) = accessors(&f.name, &f.ty);
        let ty = self.type_name(&f.ty, class.body);
        let modifier = if f.is_static { "static " } else { "" };
        format!("public {modifier}{ty} {name}() {{\n    return {};\n}}", f.name)
    }

    fn setter(&mut self, class: &Class, f: &Field) -> String {
        let (_, name) = accessors(&f.name, &f.ty);
        let ty = self.type_name(&f.ty, class.body);
        let (modifier, of) = if f.is_static {
            ("static ", class.simple_name())
        } else {
            ("", "this")
        };
        format!(
            "public {modifier}void {name}({ty} {0}) {{\n    {of}.{0} = {0};\n}}",
            f.name
        )
    }

    fn equality(&mut self, class: &Class, fields: &[&Field]) -> Vec<String> {
        let at = class.body;
        let is_used = |n: &str| fields.iter().any(|f| f.name == n);
        let (o, that) = (names::free("o", is_used), names::free("that", is_used));
        let simple = class.simple_name();
        let shown = match class.ty.args.len() {
            0 => simple.to_owned(),
            n => format!("{simple}<{}>", vec!["?"; n].join(", ")),
        };
        // What the superclass compares counts as well.
        let inherits = |name: &str| {
            class.kind == TypeKind::Class
                && class
                    .inherited_from_class(name)
                    .is_some_and(|f| f.owner.decl.name != "java.lang.Object")
        };
        let mut parts = Vec::new();
        for f in fields {
            let n = &f.name;
            parts.push(match f.ty.name.as_str() {
                _ if f.ty.dims > 0 => {
                    let arrays = self.class_name("java.util.Arrays", at);
                    let method = if f.ty.dims > 1 { "deepEquals" } else { "equals" };
                    format!("{arrays}.{method}({n}, {that}.{n})")
                }
                "double" | "float" => {
                    let boxed = boxed(&f.ty.name).unwrap_or_default();
                    let boxed = self.class_name(boxed, at);
                    format!("{boxed}.compare({n}, {that}.{n}) == 0")
                }
                name if is_primitive(name) => format!("{n} == {that}.{n}"),
                _ => format!(
                    "{}.equals({n}, {that}.{n})",
                    self.class_name("java.util.Objects", at)
                ),
            });
        }
        let mut result = parts.join(" && ");
        if result.len() > 90 {
            result = parts.join("\n            && ");
        }
        let mut equals = format!(
            "@Override\npublic boolean equals(Object {o}) {{\n    if (this == {o}) return true;\n    if ({o} == null || getClass() != {o}.getClass()) return false;\n"
        );
        if inherits("equals") {
            equals += &format!("    if (!super.equals({o})) return false;\n");
        }
        if fields.is_empty() {
            equals += "    return true;\n}";
        } else {
            equals += &format!("    {shown} {that} = ({shown}) {o};\n    return {result};\n}}");
        }

        let (arrays, plain): (Vec<&Field>, Vec<&Field>) = fields.iter().partition(|f| f.ty.dims > 0);
        let mut values: Vec<String> = Vec::new();
        if inherits("hashCode") {
            values.push("super.hashCode()".into());
        }
        values.extend(plain.iter().map(|f| f.name.clone()));
        let mut hash = match values.is_empty() {
            true => String::new(),
            false => format!(
                "{}.hash({})",
                self.class_name("java.util.Objects", at),
                values.join(", ")
            ),
        };
        let mut arrays: Vec<String> = arrays
            .iter()
            .map(|f| {
                let method = if f.ty.dims > 1 { "deepHashCode" } else { "hashCode" };
                format!("{}.{method}({})", self.class_name("java.util.Arrays", at), f.name)
            })
            .collect();
        if hash.is_empty() {
            hash = if arrays.is_empty() {
                "0".into()
            } else {
                arrays.remove(0)
            };
        }
        let body = if arrays.is_empty() {
            format!("    return {hash};\n")
        } else {
            let result = names::free("result", is_used);
            let more: String = arrays
                .iter()
                .map(|a| format!("    {result} = 31 * {result} + {a};\n"))
                .collect();
            format!("    int {result} = {hash};\n{more}    return {result};\n")
        };
        vec![equals, format!("@Override\npublic int hashCode() {{\n{body}}}")]
    }

    fn description(&mut self, class: &Class, fields: &[&Field]) -> String {
        let mut lines = vec![format!("\"{}{{\"", class.simple_name())];
        for (i, f) in fields.iter().enumerate() {
            let comma = if i > 0 { ", " } else { "" };
            let n = &f.name;
            lines.push(match f.ty.name.as_str() {
                _ if f.ty.dims > 0 => {
                    let arrays = self.class_name("java.util.Arrays", class.body);
                    let method = if f.ty.dims > 1 { "deepToString" } else { "toString" };
                    format!("\"{comma}{n}=\" + {arrays}.{method}({n})")
                }
                "java.lang.String" => format!("\"{comma}{n}='\" + {n} + '\\''"),
                _ => format!("\"{comma}{n}=\" + {n}"),
            });
        }
        lines.push("'}'".into());
        let code = match fields.is_empty() {
            true => format!("\"{}{{}}\"", class.simple_name()),
            false => lines.join(" +\n            "),
        };
        format!("@Override\npublic String toString() {{\n    return {code};\n}}")
    }
}

impl Class<'_> {
    fn inherited_from_class(&self, name: &str) -> Option<Found> {
        let arity = usize::from(name == "equals");
        let parent = self.analysis.graph.supertypes(&self.ty).into_iter().next()?;
        let methods = self.analysis.graph.methods(&parent, name);
        methods
            .into_iter()
            .find(|f| !f.owner.decl.is_interface() && f.member().params.len() == arity)
    }
}

/// Writes all methods into a class that it lacks.
pub fn implement_all(
    document: &Document,
    analysis: &Analysis,
    class: &Class,
    style: sampan_java::format::Style,
) -> CodeChange {
    let mut draft = Draft::new(document, analysis, style);
    let code: Vec<_> = class
        .missing()
        .iter()
        .enumerate()
        .map(|(i, f)| draft.overriding(class, f, i == 0))
        .collect();
    let place = class.place(&draft, 0, Generated::Implement);
    draft.add_members(class.body, &place, &code);
    draft.finish()
}

impl Project {
    pub fn class_members(&self, at: &Selection) -> Result<Option<ClassMembers>> {
        let snapshot = self.snapshot();
        let document = at.document(&snapshot);
        let analysis = document.analysis();
        let Some(class) = Class::at(&analysis, at.bytes().start) else {
            return Ok(None);
        };
        let own = class.own_methods();
        let has = |name: &str, arity: usize| own.iter().any(|(n, p)| n == name && p.len() == arity);
        let fields: Vec<_> = class
            .fields()
            .iter()
            .map(|f| {
                let (getter, setter) = accessors(&f.name, &f.ty);
                FieldChoice {
                    name: f.name.clone(),
                    ty: f.ty.display(),
                    is_static: f.is_static,
                    is_final: f.is_final,
                    has_value: f.has_value,
                    has_getter: has(&getter, 0),
                    has_setter: has(&setter, 1),
                }
            })
            .collect();
        let methods: Vec<_> = class
            .inherited()
            .iter()
            .map(|f| MethodChoice {
                id: method_id(f),
                signature: f.member().signature(),
                ty: analysis.graph.member_type(f, &f.member().ty).display(),
                owner: f.owner.decl.simple_name().to_owned(),
                is_abstract: f.member().flags.contains(Flags::ABSTRACT),
            })
            .collect();

        let is_class = matches!(class.kind, TypeKind::Class | TypeKind::Enum) && !class.anonymous;
        let mut can = Vec::new();
        if is_class {
            can.push(Generated::Constructor);
        }
        if is_class && fields.iter().any(|f| !f.has_getter) {
            can.push(Generated::Getters);
        }
        if is_class && fields.iter().any(|f| !f.has_setter && !f.is_final) {
            can.push(Generated::Setters);
            if fields.iter().any(|f| !f.has_getter) {
                can.push(Generated::Accessors);
            }
        }
        let is_plain = matches!(class.kind, TypeKind::Class | TypeKind::Record) && !class.anonymous;
        if is_plain && !has("equals", 1) && !has("hashCode", 0) {
            can.push(Generated::Equals);
        }
        if (is_plain || is_class) && !has("toString", 0) {
            can.push(Generated::ToString);
        }
        if methods.iter().any(|m| m.is_abstract) {
            can.push(Generated::Implement);
        }
        if !methods.is_empty() {
            can.push(Generated::Override);
        }
        Ok(Some(ClassMembers {
            name: class.simple_name().to_owned(),
            can,
            fields,
            methods,
        }))
    }

    /// `chosen` has the names of fields or the ids of methods.
    pub fn generate(&self, at: &Selection, what: Generated, chosen: &[String]) -> Result<CodeChange> {
        let snapshot = self.snapshot();
        let document = at.document(&snapshot);
        let analysis = document.analysis();
        let offset = at.bytes().start;
        let class = Class::at(&analysis, offset)
            .ok_or_else(|| HostError::new(ErrorCode::Syntax, "there is no class here"))?;
        let mut draft = Draft::new(&document, &analysis, self.style_of(Path::new(&at.path), &at.text));
        let fields = class.fields();
        let fields: Vec<&Field> = fields.iter().filter(|f| chosen.contains(&f.name)).collect();
        let own = class.own_methods();
        let has = |name: &str, arity: usize| own.iter().any(|(n, p)| n == name && p.len() == arity);
        let mut code = Vec::new();
        match what {
            Generated::Constructor => code.push(draft.constructor(&class, &fields)),
            Generated::Getters | Generated::Setters | Generated::Accessors => {
                for f in fields {
                    let (getter, setter) = accessors(&f.name, &f.ty);
                    if what != Generated::Setters && !has(&getter, 0) {
                        code.push(draft.getter(&class, f));
                    }
                    if what != Generated::Getters && !f.is_final && !has(&setter, 1) {
                        code.push(draft.setter(&class, f));
                    }
                }
            }
            Generated::Equals => code = draft.equality(&class, &fields),
            Generated::ToString => code.push(draft.description(&class, &fields)),
            Generated::Override | Generated::Implement => {
                let methods = class.inherited();
                let wanted = methods.iter().filter(|f| chosen.contains(&method_id(f)));
                for (i, f) in wanted.enumerate() {
                    code.push(draft.overriding(&class, f, i == 0));
                }
            }
        }
        // The cursor goes to what is new.
        if let Some(first) = code.first_mut()
            && !matches!(what, Generated::Override | Generated::Implement)
        {
            first.insert_str(0, &marked(""));
        }
        let place = class.place(&draft, offset, what);
        draft.add_members(class.body, &place, &code);
        Ok(draft.finish())
    }
}

/// Whether a type declaration or anonymous class lacks methods, seen from its
/// header.
pub fn header_of<'t>(node: Node<'t>, offset: usize) -> Option<Node<'t>> {
    let found = around(node, &|n| {
        type_kind(*n).is_some() || n.kind() == "object_creation_expression" || n.kind() == "block"
    })?;
    if type_kind(found).is_some() {
        let body = found.child_by_field_name("body")?;
        return (offset <= body.start_byte()).then_some(found);
    }
    let body = child_of_kind(found, "class_body")?;
    (offset <= body.start_byte() + 1).then_some(body)
}
