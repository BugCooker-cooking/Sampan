//! What can be done about the code at the cursor: mistakes that can be put
//! right, and things people often want to do with such code.

use super::code::*;
use super::extract;
use super::generate::{Class, header_of, implement_all, nothing_of};
use super::imports;
use crate::index::source_path;
use crate::nav::Document;
use crate::project::{Project, Snapshot};
use crate::search::is_internal;
use sampan_java::decl::*;
use sampan_java::format::Style;
use sampan_java::infer::{Analysis, Symbol, Value};
use sampan_java::names;
use sampan_java::syntax::{child_of_kind, children, is_name, param_name, text_of, type_kind};
use sampan_java::types::Types;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tree_sitter::Node;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ActionKind {
    Import,
    ImportStatic,
    CreateClass,
    CreateInterface,
    CreateAnnotation,
    CreateMethod,
    CreateVariable,
    CreateParameter,
    CreateField,
    CreateConstant,
    Implement,
    AddThrows,
    AddCatch,
    SurroundCatch,
    IntroduceVariable,
    FieldsFromParameters,
    OrganizeImports,
    Javadoc,
}

/// Something that can be done, ready to be applied.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeAction {
    pub kind: ActionKind,
    /// A name that belongs into its title.
    pub what: String,
    /// Whether the code does not compile without it.
    pub is_fix: bool,
    pub change: CodeChange,
}

const MAX_IMPORTS: usize = 8;

/// Classes whose static methods are usually called by their simple name.
const STATIC_OWNERS: [&str; 10] = [
    "org.junit.jupiter.api.Assertions",
    "org.junit.jupiter.api.Assumptions",
    "org.junit.Assert",
    "org.assertj.core.api.Assertions",
    "org.mockito.Mockito",
    "org.mockito.ArgumentMatchers",
    "org.hamcrest.Matchers",
    "org.hamcrest.CoreMatchers",
    "org.hamcrest.MatcherAssert",
    "java.util.stream.Collectors",
];

struct Finder<'d> {
    snapshot: &'d Snapshot,
    path: PathBuf,
    document: &'d Document<'d>,
    analysis: &'d Analysis<'d>,
    style: Style,
    out: Vec<CodeAction>,
}

impl Project {
    pub fn actions(&self, at: &Selection) -> Vec<CodeAction> {
        let snapshot = self.snapshot();
        let document = at.document(&snapshot);
        let analysis = document.analysis();
        let offset = at.bytes().start;
        let path = PathBuf::from(&at.path);
        let mut finder = Finder {
            snapshot: &snapshot,
            style: self.style_of(&path, &at.text),
            path,
            document: &document,
            analysis: &analysis,
            out: Vec::new(),
        };
        if let Some(name) = analysis.identifier_at(offset) {
            finder.unresolved(name);
        }
        let root = document.tree.root_node();
        if let Some(node) = root.descendant_for_byte_range(offset, offset) {
            finder.missing_methods(node, offset);
            // Behind the semicolon still belongs to the statement.
            let before = offset
                .checked_sub(1)
                .and_then(|o| root.descendant_for_byte_range(o, o));
            let statement = statement_around(node).or_else(|| before.and_then(statement_around));
            if let Some(statement) = statement {
                finder.exceptions(statement);
                finder.unused_value(statement);
            }
            finder.fields_from_parameters(node);
            finder.unused_import(node);
            finder.javadoc(node);
        }
        let mut out = finder.out;
        out.sort_by_key(|a| !a.is_fix);
        out
    }
}

fn is_statement(node: &Node) -> bool {
    let in_block = node.parent().is_some_and(|p| {
        matches!(
            p.kind(),
            "block" | "constructor_body" | "switch_block_statement_group"
        )
    });
    in_block && !matches!(node.kind(), "line_comment" | "block_comment" | "switch_label")
}

/// The innermost statement in a block, as long as that is in the same method.
fn statement_around(node: Node) -> Option<Node> {
    let found = around(node, &|n| {
        is_statement(n) || is_callable(*n) || type_kind(*n).is_some()
    })?;
    is_statement(&found).then_some(found)
}

impl<'d> Finder<'d> {
    fn draft(&self) -> Draft<'d> {
        Draft::new(self.document, self.analysis, self.style)
    }

    fn add(&mut self, kind: ActionKind, what: impl Into<String>, is_fix: bool, change: CodeChange) {
        self.out.push(CodeAction {
            kind,
            what: what.into(),
            is_fix,
            change,
        });
    }

    fn text(&self, node: Node) -> &'d str {
        text_of(node, &self.document.text)
    }

    // ---- names that mean nothing -------------------------------------------

    fn unresolved(&mut self, node: Node<'d>) {
        let Some(parent) = node.parent() else { return };
        let name = self.text(node);
        let is = |field: &str| parent.child_by_field_name(field) == Some(node);
        let is_declaration = is("name")
            && (type_kind(parent).is_some()
                || is_callable(parent)
                || matches!(
                    parent.kind(),
                    "variable_declarator" | "formal_parameter" | "catch_formal_parameter" | "enum_constant"
                ));
        let is_elsewhere = matches!(
            parent.kind(),
            "labeled_statement"
                | "break_statement"
                | "continue_statement"
                | "import_declaration"
                | "package_declaration"
                | "scoped_identifier"
                | "element_value_pair"
                | "type_parameter"
                | "switch_label"
                | "spread_parameter"
        );
        let is_known = match self.analysis.symbol(node) {
            // Anything in front of a dot could be a package.
            Some(Symbol::Package(package)) => self.is_package(&package),
            Some(_) => true,
            None => false,
        };
        if is_declaration || is_elsewhere || is_known {
            return;
        }
        // Where the parser could not make sense of the code, what a name
        // stands for would be a guess. A class can still be imported.
        let is_broken = std::iter::successors(Some(node), |n| n.parent()).any(|n| n.is_error());
        if is_broken {
            if name.starts_with(char::is_uppercase) {
                self.imports(node, name, false);
            }
            return;
        }
        if parent.kind() == "method_invocation" && is("name") {
            return self.unresolved_method(parent, name);
        }
        let is_annotation = matches!(parent.kind(), "marker_annotation" | "annotation");
        if node.kind() == "type_identifier" || is_annotation {
            // Only the first part of `a.b.C` can be imported.
            if parent.kind() != "scoped_type_identifier" || children(parent).next() == Some(node) {
                self.unresolved_type(node, name, is_annotation);
            }
            return;
        }
        if parent.kind() == "field_access" && is("field") {
            let on_this = parent
                .child_by_field_name("object")
                .is_some_and(|o| o.kind() == "this");
            if on_this && self.knows_all_parents(node) {
                let ty = self.wanted_type(parent);
                self.create_field(node, name, &ty);
            }
            return;
        }
        if self.is_package(name) || is("method") {
            return;
        }
        let is_receiver = is("object") || parent.kind() == "method_reference";
        if name.starts_with(char::is_uppercase) && is_receiver {
            return self.unresolved_type(node, name, false);
        }
        if self.knows_all_parents(node) && !is_receiver {
            self.unresolved_variable(node, name);
        }
    }

    /// Whether `org` or the like, so that it is no variable.
    fn is_package(&self, name: &str) -> bool {
        let prefix = format!("{name}.");
        let library = &self.snapshot.classes.library;
        self.snapshot
            .index
            .types()
            .any(|t| t.decl.name.starts_with(&prefix))
            || library
                .archives
                .iter()
                .any(|a| a.type_names().any(|t| t.starts_with(&prefix)))
    }

    /// If one of the parents is not known, a name may come from there.
    fn knows_all_parents(&self, node: Node<'d>) -> bool {
        let graph = &self.analysis.graph;
        let known = |ty: &TypeRef| {
            let mut all = true;
            graph.walk(ty, |t, _| {
                all &= graph
                    .supertypes(t)
                    .iter()
                    .all(|s| self.document.view.find(&s.name).is_some());
                (!all).then_some(())
            });
            all
        };
        let statics = self.document.unit.imports.iter().filter(|i| i.is_static);
        let owners = statics.map(|i| match i.wildcard {
            true => i.path.as_str(),
            false => i.path.rsplit_once('.').map_or("", |(owner, _)| owner),
        });
        self.analysis.this_types(node).iter().all(known)
            && owners.into_iter().all(|o| self.document.view.find(o).is_some())
    }

    /// Classes with a simple name, the most likely one first.
    fn classes_named(&self, name: &str, is_annotation: bool) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for t in self
            .snapshot
            .index
            .types()
            .filter(|t| t.decl.simple_name() == name)
        {
            let is_near = t.unit().is_some_and(|u| u.package == self.document.unit.package);
            if (is_near || t.decl.flags.contains(Flags::PUBLIC)) && !found.contains(&t.decl.name) {
                found.push(t.decl.name.clone());
            }
        }
        let classes = &self.snapshot.classes;
        let visible = self.document.view.module.and_then(|m| classes.visible.get(m));
        for (i, archive) in classes.library.archives.iter().enumerate() {
            if visible.is_some_and(|v| !v.contains(&(i as u32))) {
                continue;
            }
            let same = archive
                .type_names()
                .filter(|t| t.strip_suffix(name).is_some_and(|rest| rest.ends_with('.')));
            for t in same.filter(|t| !is_internal(t)) {
                if !found.iter().any(|f| f == t) {
                    found.push(t.to_owned());
                }
            }
        }
        found.retain(|t| {
            self.document.view.find(t).is_some_and(|e| {
                let is_public = e.unit().is_some() || e.decl.flags.contains(Flags::PUBLIC);
                is_public && (!is_annotation || e.decl.kind == TypeKind::Annotation)
            })
        });
        // What the rest of the project imports is what is meant.
        let mut uses: HashMap<&str, usize> = HashMap::new();
        for (_, unit) in self.snapshot.index.java_files() {
            for i in unit.imports.iter().filter(|i| !i.is_static && !i.wildcard) {
                *uses.entry(i.path.as_str()).or_default() += 1;
            }
        }
        let rank = |t: &String| {
            let used = uses.get(t.as_str()).copied().unwrap_or(0);
            let package = t.rsplit_once('.').map_or("", |(p, _)| p);
            let usual = match package {
                "java.util" => 0,
                _ if self.snapshot.index.has_package(package) => 1,
                p if p.starts_with("java.awt") || p.contains("internal") || p.contains("shaded") => 4,
                p if p.starts_with("java.") => 2,
                _ => 3,
            };
            (std::cmp::Reverse(used), usual, t.len(), t.clone())
        };
        found.sort_by_key(rank);
        found.truncate(MAX_IMPORTS);
        found
    }

    fn unresolved_type(&mut self, node: Node<'d>, name: &str, is_annotation: bool) {
        self.imports(node, name, is_annotation);
        self.create_class(node, name, is_annotation);
    }

    /// Classes with the name that can be imported.
    fn imports(&mut self, node: Node<'d>, name: &str, is_annotation: bool) {
        for class in self.classes_named(name, is_annotation) {
            let mut draft = self.draft();
            let shown = draft.class_name(&class, node);
            // Another class with this name is in use.
            if shown != name {
                draft.replace(node.byte_range(), shown);
            }
            self.add(ActionKind::Import, class, true, draft.finish());
        }
    }

    fn create_class(&mut self, node: Node<'d>, name: &str, is_annotation: bool) {
        let Some(folder) = self.path.parent() else { return };
        let path = folder.join(format!("{name}.java"));
        if path.exists() || !is_name(name) {
            return;
        }
        let holder = around(node, &|n| {
            matches!(
                n.kind(),
                "super_interfaces"
                    | "extends_interfaces"
                    | "object_creation_expression"
                    | "block"
                    | "class_body"
            )
        });
        let holder = holder.map(|h| (h, h.kind()));
        let (kind, word) = match holder {
            _ if is_annotation => (ActionKind::CreateAnnotation, "@interface"),
            Some((_, "super_interfaces" | "extends_interfaces")) => {
                (ActionKind::CreateInterface, "interface")
            }
            _ => (ActionKind::CreateClass, "class"),
        };
        let mut body = String::new();
        let mut imports = Vec::new();
        if let Some((new, "object_creation_expression")) = holder
            && new.child_by_field_name("type") == Some(node)
        {
            let params: Vec<_> = self
                .arguments(new)
                .into_iter()
                .map(|(ty, name)| {
                    collect_imports(&ty, &self.document.unit.package, &mut imports);
                    let shown = if ty.is_unknown() || ty.variable().is_some() {
                        "Object".into()
                    } else {
                        ty.display()
                    };
                    format!("{shown} {name}")
                })
                .collect();
            if !params.is_empty() {
                let blank = self.style.blank(self.style.indent);
                body = format!("{blank}public {name}({}) {{\n{blank}}}\n", params.join(", "));
            }
        }
        imports.sort();
        imports.dedup();
        let package = match self.document.unit.package.as_str() {
            "" => String::new(),
            package => format!("package {package};\n\n"),
        };
        let mut imports: String = imports.iter().map(|i| format!("import {i};\n")).collect();
        if !imports.is_empty() {
            imports.push('\n');
        }
        let head = format!("{package}{imports}public {word} {name} {{\n");
        let cursor = head.encode_utf16().count();
        let change = CodeChange {
            path: Some(path.to_string_lossy().into_owned()),
            creates: true,
            edits: vec![TextEdit {
                from: 0,
                to: 0,
                text: format!("{head}{body}}}\n"),
            }],
            select: vec![(cursor, cursor)],
        };
        self.add(kind, name, true, change);
    }

    /// Types and names for the arguments of a call.
    fn arguments(&self, call: Node<'d>) -> Vec<(TypeRef, String)> {
        let list = call
            .child_by_field_name("arguments")
            .into_iter()
            .flat_map(children);
        let mut taken: Vec<String> = Vec::new();
        list.filter(|a| !a.is_extra())
            .map(|a| {
                let ty = self.analysis.infer(a);
                let wanted = match a.kind() {
                    "identifier" => Some(self.text(a).to_owned()),
                    _ => names::for_expression(a, &self.document.text).into_iter().next(),
                };
                let wanted = wanted
                    .map(|n| names::small(&n))
                    .filter(|n| is_name(n))
                    .or_else(|| names::for_type(&ty).into_iter().next())
                    .unwrap_or_else(|| "value".to_owned());
                let name = names::free(&wanted, |n| taken.iter().any(|t| t == n));
                taken.push(name.clone());
                (ty, name)
            })
            .collect()
    }

    fn unresolved_method(&mut self, call: Node<'d>, name: &str) {
        let object = call.child_by_field_name("object");
        let (owner, is_static) = match object {
            None => {
                if !self.knows_all_parents(call) {
                    return;
                }
                self.static_imports(call, name);
                let own = self.analysis.enclosing_type(call);
                (own, is_static_context(call))
            }
            Some(o) if o.kind() == "this" => (self.analysis.enclosing_type(call), false),
            Some(o) => match self.analysis.value(o) {
                Some(Value::Object(ty)) if ty.dims == 0 => (ty.name, false),
                Some(Value::Type(ty)) => (ty.name, true),
                // `Lists.of()` with a class that is not imported is about the
                // class, not about the method.
                _ => return,
            },
        };
        // Only classes of the project can get a method.
        let Some(entry) = self.document.view.find(&owner) else {
            return;
        };
        let Some(path) = source_path(&entry).map(Path::to_path_buf) else {
            return;
        };
        if !self.document.view.unsaved.contains_key(&owner) && path == self.path {
            return;
        }
        let params = self.arguments(call);
        let ty = match call.parent().map(|p| p.kind()) {
            Some("expression_statement") => TypeRef::new("void"),
            _ => self.wanted_type(call),
        };
        let is_own = object.is_none_or(|o| o.kind() == "this");
        let change = if path == self.path {
            self.write_method(
                self.document,
                self.analysis,
                &owner,
                call,
                name,
                &params,
                &ty,
                is_static,
                is_own,
            )
        } else {
            let text = std::fs::read(&path).ok().and_then(|b| crate::files::decode(b));
            let Some((text, ..)) = text else { return };
            let document = Document::new(self.snapshot, &path, text.replace("\r\n", "\n"), true);
            let analysis = document.analysis();
            let root = document.tree.root_node();
            let change = self.write_method(
                &document, &analysis, &owner, root, name, &params, &ty, is_static, false,
            );
            change.map(|c| CodeChange {
                path: Some(path.to_string_lossy().into_owned()),
                ..c
            })
        };
        if let Some(change) = change {
            self.add(ActionKind::CreateMethod, name, true, change);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_method(
        &self,
        document: &Document,
        analysis: &Analysis,
        owner: &str,
        near: Node,
        name: &str,
        params: &[(TypeRef, String)],
        ty: &TypeRef,
        is_static: bool,
        is_own: bool,
    ) -> Option<CodeChange> {
        let declaration = declaration_of(document.tree.root_node(), analysis, owner)?;
        let body = declaration.child_by_field_name("body")?;
        let kind = type_kind(declaration)?;
        let style = if document.text == self.document.text {
            self.style
        } else {
            Style::of(&document.text)
        };
        let mut draft = Draft::new(document, analysis, style);
        let params: Vec<_> = params
            .iter()
            .map(|(ty, name)| format!("{} {name}", draft.type_name(ty, body)))
            .collect();
        let shown = draft.type_name(ty, body);
        let params = params.join(", ");
        let code = if kind == TypeKind::Interface && !is_static {
            format!("{shown} {name}({params});{}", marked(""))
        } else {
            let access = if is_own { "private " } else { "public " };
            let modifier = if is_static { "static " } else { "" };
            let inside = match nothing_of(ty) {
                "" => marked(""),
                value => format!("return {};", marked(value)),
            };
            format!("{access}{modifier}{shown} {name}({params}) {{\n    {inside}\n}}")
        };
        let members = members_in(body);
        let here = members
            .iter()
            .find(|m| m.byte_range().contains(&near.start_byte()) && near.parent().is_some());
        let after = here.or(members.last()).copied();
        let place = draft.place_after(body, after);
        draft.add_members(body, &place, &[code]);
        Some(draft.finish())
    }

    fn static_imports(&mut self, call: Node<'d>, name: &str) {
        let mut owners: HashMap<String, usize> = HashMap::new();
        for (_, unit) in self.snapshot.index.java_files() {
            for i in unit.imports.iter().filter(|i| i.is_static) {
                let owner = match i.wildcard {
                    true => i.path.as_str(),
                    false => match i.path.rsplit_once('.') {
                        Some((owner, n)) if n == name => owner,
                        _ => continue,
                    },
                };
                *owners.entry(owner.to_owned()).or_default() += 1;
            }
        }
        for owner in STATIC_OWNERS {
            owners.entry(owner.to_owned()).or_default();
        }
        let args = self.arguments(call).len();
        let mut found: Vec<_> = owners
            .into_iter()
            .filter(|(owner, _)| {
                let methods = self.analysis.graph.methods(&TypeRef::new(owner.as_str()), name);
                methods
                    .iter()
                    .any(|m| m.member().is_static() && m.member().accepts(args))
            })
            .collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (owner, _) in found.into_iter().take(MAX_IMPORTS) {
            let mut draft = self.draft();
            let path = format!("{owner}.{name}");
            let edit = imports::static_import(self.document, &path);
            draft.replace(edit.range, edit.text);
            self.add(ActionKind::ImportStatic, path, true, draft.finish());
        }
    }

    /// The type that the code around an expression asks for.
    fn wanted_type(&self, node: Node<'d>) -> TypeRef {
        let parent = node.parent();
        if let Some(assignment) = parent.filter(|p| p.kind() == "assignment_expression")
            && assignment.child_by_field_name("left") == Some(node)
        {
            return assignment
                .child_by_field_name("right")
                .map_or_else(TypeRef::unknown, |r| self.analysis.infer(r));
        }
        if let Some(p) = parent {
            let in_condition = matches!(p.kind(), "parenthesized_expression")
                && p.parent()
                    .is_some_and(|s| matches!(s.kind(), "if_statement" | "while_statement" | "do_statement"));
            let is_logical = match p.kind() {
                "unary_expression" => self.text(p).starts_with('!'),
                "binary_expression" => p
                    .child_by_field_name("operator")
                    .is_some_and(|o| matches!(o.kind(), "&&" | "||")),
                _ => false,
            };
            if in_condition || is_logical {
                return TypeRef::new("boolean");
            }
            // Both sides are usually of the same type.
            if p.kind() == "binary_expression" {
                let sides = ["left", "right"].map(|f| p.child_by_field_name(f));
                let other = sides.into_iter().flatten().find(|s| *s != node);
                return other.map_or_else(TypeRef::unknown, |o| self.analysis.infer(o));
            }
            if p.kind() == "enhanced_for_statement" && p.child_by_field_name("value") == Some(node) {
                let element = p
                    .child_by_field_name("type")
                    .map_or_else(TypeRef::unknown, |t| self.analysis.type_at(t));
                let element = match sampan_java::types::boxed(&element.name).filter(|_| element.dims == 0) {
                    Some(boxed) => TypeRef::new(boxed),
                    None => element,
                };
                return TypeRef {
                    name: "java.util.List".into(),
                    args: vec![element],
                    ..Default::default()
                };
            }
        }
        self.analysis.expected_type(node).unwrap_or_else(TypeRef::unknown)
    }

    fn unresolved_variable(&mut self, node: Node<'d>, name: &'d str) {
        if !is_name(name) {
            return;
        }
        let ty = self.wanted_type(node);
        if ty.name == "void" {
            return;
        }
        let is_constant = name.len() > 1 && !name.contains(char::is_lowercase);
        if is_constant {
            return self.create_constant(node, name, &ty);
        }
        if let Some(statement) = statement_around(node) {
            let mut draft = self.draft();
            let shown = draft.type_name(&ty, node);
            let assigned = node.parent().filter(|p| {
                p.kind() == "assignment_expression"
                    && p.child_by_field_name("left") == Some(node)
                    && p.parent() == Some(statement)
            });
            if assigned.is_some() {
                draft.insert(node.start_byte(), format!("{shown} "));
            } else {
                let blank = self.style.blank(draft.indent_at(statement.start_byte()));
                let value = marked(nothing_of(&ty));
                draft.insert(
                    statement.start_byte(),
                    format!("{shown} {name} = {value};\n{blank}"),
                );
            }
            self.add(ActionKind::CreateVariable, name, true, draft.finish());
        }
        self.create_field(node, name, &ty);
        let method = around(node, &|n| is_callable(*n) || n.kind() == "class_body");
        if let Some(list) = method.and_then(|m| m.child_by_field_name("parameters")) {
            let mut draft = self.draft();
            let shown = draft.type_name(&ty, node);
            let last = children(list).filter(|p| !p.is_extra()).last();
            match last {
                Some(p) => draft.insert(p.end_byte(), format!(", {shown} {name}")),
                None => draft.insert(list.start_byte() + 1, format!("{shown} {name}")),
            }
            // A variable number of arguments has to stay the last one.
            if last.is_none_or(|p| p.kind() != "spread_parameter") {
                self.add(ActionKind::CreateParameter, name, true, draft.finish());
            }
        }
    }

    fn create_field(&mut self, node: Node<'d>, name: &str, ty: &TypeRef) {
        let Some(body) = class_around(node).filter(|b| matches!(b.kind(), "class_body" | "enum_body")) else {
            return;
        };
        let mut draft = self.draft();
        let shown = draft.type_name(ty, node);
        let modifier = if is_static_context(node) { "static " } else { "" };
        draft.add_field(
            body,
            &format!("private {modifier}{shown} {name}{};", marked("")),
            false,
        );
        self.add(ActionKind::CreateField, name, true, draft.finish());
    }

    fn create_constant(&mut self, node: Node<'d>, name: &str, ty: &TypeRef) {
        let Some(body) = class_around(node) else { return };
        let mut draft = self.draft();
        let shown = draft.type_name(ty, node);
        let modifier = match body.kind() {
            "interface_body" => "",
            _ => "private static final ",
        };
        let value = marked(nothing_of(ty));
        draft.add_field(body, &format!("{modifier}{shown} {name} = {value};"), true);
        self.add(ActionKind::CreateConstant, name, true, draft.finish());
    }

    // ---- classes -----------------------------------------------------------

    fn missing_methods(&mut self, node: Node<'d>, offset: usize) {
        let Some(class) = header_of(node, offset).and_then(|n| Class::of(self.analysis, n)) else {
            return;
        };
        if class.missing().is_empty() {
            return;
        }
        let change = implement_all(self.document, self.analysis, &class, self.style);
        self.add(ActionKind::Implement, "", true, change);
    }

    /// `Order(Long id) {}`: a field for `id`, and the assignment.
    fn fields_from_parameters(&mut self, node: Node<'d>) {
        let constructor = around(node, &|n| is_callable(*n) || n.kind() == "class_body");
        let Some(constructor) = constructor.filter(|c| c.kind() == "constructor_declaration") else {
            return;
        };
        let parts = ["parameters", "body"].map(|f| constructor.child_by_field_name(f));
        let ([Some(list), Some(code)], Some(body)) = (parts, class_around(constructor)) else {
            return;
        };
        let used = words_in(code, &self.document.text);
        let free: Vec<_> = children(list)
            .filter(|p| p.kind() == "formal_parameter")
            .filter_map(|p| Some((p, param_name(p)?)))
            .filter(|(_, name)| !used.contains(self.text(*name)))
            .collect();
        if free.is_empty() || node.start_byte() >= code.end_byte() {
            return;
        }
        let own = self.analysis.this_types(constructor).into_iter().next();
        let mut draft = self.draft();
        let indent = draft.indent_at(constructor.start_byte()) + self.style.indent;
        let blank = self.style.blank(indent);
        let mut lines = String::new();
        let mut names = Vec::new();
        let mut fields = Vec::new();
        for (param, name) in &free {
            let name = self.text(*name);
            let has_field = own.as_ref().is_some_and(|t| {
                let field = self.analysis.graph.field(t, name);
                field.is_some_and(|f| f.owner.decl.name == t.name)
            });
            if !has_field {
                let ty = sampan_java::syntax::param_type(*param, &self.document.text);
                let written = param
                    .child_by_field_name("type")
                    .map_or_else(|| ty.display(), |t| self.text(t).to_owned());
                fields.push(format!("private final {written} {name};"));
            }
            lines += &format!("\n{blank}this.{name} = {name};");
            names.push(name);
        }
        if !fields.is_empty() {
            draft.add_field(body, &fields.join("\n"), false);
        }
        // Behind what is there.
        let last = children(code).last();
        let inner = &self.document.text[code.start_byte() + 1..code.end_byte() - 1];
        let at = last.map_or(code.start_byte() + 1, |l| l.end_byte());
        if !inner.contains('\n') {
            lines += &format!("\n{}", self.style.blank(indent - self.style.indent));
            draft.replace(at..code.end_byte() - 1, lines);
        } else {
            draft.insert(at, lines);
        }
        self.add(
            ActionKind::FieldsFromParameters,
            names.join(", "),
            false,
            draft.finish(),
        );
    }

    fn unused_import(&mut self, node: Node<'d>) {
        if around(node, &|n| n.kind() == "import_declaration").is_none() {
            return;
        }
        if let Some((range, text)) = imports::organized(self.document) {
            let mut draft = self.draft();
            draft.replace(range, text);
            self.add(ActionKind::OrganizeImports, "", false, draft.finish());
        }
    }

    fn javadoc(&mut self, node: Node<'d>) {
        let parent = node.parent();
        let Some(declaration) = parent.filter(|p| p.child_by_field_name("name") == Some(node)) else {
            return;
        };
        let is_documented = declaration
            .prev_named_sibling()
            .is_some_and(|c| c.kind() == "block_comment" && self.text(c).starts_with("/**"));
        if is_documented || type_kind(declaration).is_none() && !is_callable(declaration) {
            return;
        }
        let mut draft = self.draft();
        let mut tags = Vec::new();
        let list = declaration
            .child_by_field_name("parameters")
            .into_iter()
            .flat_map(children);
        tags.extend(
            list.filter_map(param_name)
                .map(|n| format!("@param {}", self.text(n))),
        );
        let ty = declaration.child_by_field_name("type").map(|t| self.text(t));
        if ty.is_some_and(|t| t != "void") {
            tags.push("@return".to_owned());
        }
        let thrown = child_of_kind(declaration, "throws")
            .into_iter()
            .flat_map(children);
        tags.extend(thrown.map(|t| format!("@throws {}", self.text(t))));
        let blank = self.style.blank(draft.indent_at(declaration.start_byte()));
        let mut lines = format!("/**\n{blank} * {}", marked(""));
        if !tags.is_empty() {
            lines += &format!("\n{blank} *");
        }
        for tag in tags {
            lines += &format!("\n{blank} * {tag}");
        }
        draft.insert(declaration.start_byte(), format!("{lines}\n{blank} */\n{blank}"));
        self.add(ActionKind::Javadoc, self.text(node), false, draft.finish());
    }

    // ---- statements ----------------------------------------------------------

    /// What a statement itself throws, without the statements in it.
    fn thrown_by(&self, statement: Node<'d>) -> Vec<TypeRef> {
        let is_part = |c: &Node| {
            !c.kind().ends_with("_statement")
                && !matches!(
                    c.kind(),
                    "block" | "switch_block" | "catch_clause" | "finally_clause"
                )
        };
        let compound = matches!(
            statement.kind(),
            "if_statement"
                | "for_statement"
                | "enhanced_for_statement"
                | "while_statement"
                | "do_statement"
                | "try_statement"
                | "try_with_resources_statement"
                | "switch_expression"
                | "synchronized_statement"
                | "labeled_statement"
                | "block"
        );
        if !compound {
            return self.analysis.thrown_in(statement);
        }
        let parts = children(statement).filter(is_part);
        parts.flat_map(|p| self.analysis.thrown_in(p)).collect()
    }

    fn exceptions(&mut self, statement: Node<'d>) {
        let is_try = statement.kind().starts_with("try_");
        let thrown = self.thrown_by(statement);
        // The resources of a `try` are covered by its own clauses.
        let inside = match is_try {
            true => child_of_kind(statement, "resource_specification").and_then(|r| children(r).next()),
            false => Some(statement),
        };
        let Some(inside) = inside else { return };
        let (open, method) = self.analysis.unhandled(thrown, inside);
        let open = self.analysis.widest(&open);
        let text = &self.document.text;
        if open.is_empty() {
            return;
        }
        let shown = open.iter().map(TypeRef::display).collect::<Vec<_>>().join(", ");
        if let Some(method) = method.filter(|m| self.may_throw(*m, &open)) {
            let mut draft = self.draft();
            let names: Vec<_> = open.iter().map(|t| draft.type_name(t, statement)).collect();
            let names = names.join(", ");
            match child_of_kind(method, "throws") {
                Some(list) => draft.insert(list.end_byte(), format!(", {names}")),
                None => {
                    let end = method
                        .child_by_field_name("dimensions")
                        .or_else(|| method.child_by_field_name("parameters"))
                        .map_or(method.start_byte(), |p| p.end_byte());
                    draft.insert(end, format!(" throws {names}"));
                }
            }
            self.add(ActionKind::AddThrows, shown.clone(), true, draft.finish());
        }

        let of_try = if is_try {
            Some(statement)
        } else {
            enclosing_try(statement)
        };
        if let Some(of_try) = of_try {
            let mut draft = self.draft();
            let blank = self.style.blank(draft.indent_at(of_try.start_byte()));
            let clauses = draft.catch_clauses(&open, statement, &blank);
            let before_finally = child_of_kind(of_try, "finally_clause").and_then(|f| f.prev_named_sibling());
            let at = before_finally.map_or(of_try.end_byte(), |c| c.end_byte());
            draft.insert(at, clauses);
            self.add(ActionKind::AddCatch, shown, true, draft.finish());
            return;
        }
        if statement.kind() == "explicit_constructor_invocation" || statement.kind() == "switch_label" {
            return;
        }
        let mut draft = self.draft();
        let range = statement.byte_range();
        let indent = draft.indent_at(range.start);
        let blank = self.style.blank(indent);
        let inner = self.style.blank(indent + self.style.indent);
        let mut before = String::new();
        let mut code = draft.moved(&text[range.clone()], indent, indent + self.style.indent);
        // What is declared in the `try` is not visible after it.
        if statement.kind() == "local_variable_declaration" {
            let declarators: Vec<_> = children(statement)
                .filter(|c| c.kind() == "variable_declarator")
                .collect();
            let rest = std::iter::successors(statement.next_named_sibling(), |n| n.next_named_sibling());
            let used: std::collections::HashSet<_> = rest.flat_map(|n| words_in(n, text)).collect();
            if let ([only], Some(ty)) = (declarators.as_slice(), statement.child_by_field_name("type"))
                && let (Some(name), Some(value)) = (
                    only.child_by_field_name("name"),
                    only.child_by_field_name("value"),
                )
                && used.contains(self.text(name))
            {
                let written = match self.text(ty) {
                    "var" => {
                        let ty = self.analysis.infer(value);
                        draft.type_name(&ty, statement)
                    }
                    written => written.to_owned(),
                };
                before = format!("{written} {};\n{blank}", self.text(name));
                let value = draft.moved(self.text(value), indent, indent + self.style.indent);
                code = format!("{} = {value};", self.text(name));
            }
        }
        let clauses = draft.catch_clauses(&open, statement, &blank);
        draft.replace(
            range,
            format!("{before}try {{\n{inner}{code}\n{blank}}}{clauses}"),
        );
        self.add(ActionKind::SurroundCatch, shown, true, draft.finish());
    }

    /// A method that overrides another one cannot throw more than that.
    fn may_throw(&self, method: Node<'d>, open: &[TypeRef]) -> bool {
        if method.kind() != "method_declaration" {
            return true;
        }
        let Some(name) = method.child_by_field_name("name") else {
            return false;
        };
        let Some(own) = self.analysis.this_types(method).into_iter().next() else {
            return false;
        };
        let arity = method
            .child_by_field_name("parameters")
            .map_or(0, |p| children(p).filter(|p| !p.is_extra()).count());
        let graph = &self.analysis.graph;
        // An anonymous class has the name of its parent.
        let holder = method.parent().and_then(|b| b.parent());
        let parents = match holder.is_some_and(|h| h.kind() == "object_creation_expression") {
            true => vec![own],
            false => graph.supertypes(&own),
        };
        let above = parents.iter().flat_map(|p| graph.methods(p, self.text(name)));
        let mut above = above.filter(|f| f.member().params.len() == arity && !f.member().is_static());
        above.all(|f| {
            let allowed: Vec<_> = f
                .member()
                .throws
                .iter()
                .map(|t| graph.member_type(&f, t))
                .collect();
            open.iter()
                .all(|t| allowed.iter().any(|a| graph.is_subtype(t, &a.name)))
        })
    }

    /// `order.getTotal();` does nothing with what it gets.
    fn unused_value(&mut self, statement: Node<'d>) {
        if statement.kind() != "expression_statement" {
            return;
        }
        let Some(value) = children(statement).next() else {
            return;
        };
        if !matches!(value.kind(), "method_invocation" | "object_creation_expression") {
            return;
        }
        if let Some(change) = extract::variable(self.document, self.analysis, self.style, &[value]) {
            self.add(ActionKind::IntroduceVariable, "", false, change);
        }
    }
}

/// The `try` whose block a statement is in, in the same method or lambda.
fn enclosing_try(node: Node) -> Option<Node> {
    let mut inner = node;
    while let Some(n) = inner.parent() {
        match n.kind() {
            "try_statement" | "try_with_resources_statement" if inner.kind() == "block" => return Some(n),
            "lambda_expression" | "class_body" | "enum_body" | "interface_body" => return None,
            _ => inner = n,
        }
    }
    None
}

/// The declaration of a type, by its full name.
pub fn declaration_of<'t>(root: Node<'t>, analysis: &Analysis, canonical: &str) -> Option<Node<'t>> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if type_kind(node).is_some() && analysis.enclosing_type(node) == canonical {
            return Some(node);
        }
        stack.extend(children(node));
    }
    None
}

fn collect_imports(ty: &TypeRef, package: &str, out: &mut Vec<String>) {
    let of = ty.name.rsplit_once('.').map_or("", |(p, _)| p);
    if !of.is_empty() && of != "java.lang" && of != package {
        out.push(ty.name.clone());
    }
    for a in &ty.args {
        collect_imports(a, package, out);
    }
}

impl Draft<'_> {
    /// ` catch (IOException e) { throw new RuntimeException(e); }`, one for
    /// each type or one for all that are not related.
    pub fn catch_clauses(&mut self, types: &[TypeRef], at: Node, blank: &str) -> String {
        let taken = |n: &str| {
            around(at, &|p| is_callable(*p)).is_some_and(|m| words_in(m, &self.document.text).contains(n))
        };
        let name = ["e", "ex"]
            .into_iter()
            .find(|n| !taken(n))
            .unwrap_or("exception")
            .to_owned();
        // A subclass may not stand next to its superclass.
        let wide = self.analysis.widest(types);
        let names: Vec<_> = wide.iter().map(|t| self.type_name(t, at)).collect();
        let inner = format!("{blank}{}", self.style.blank(self.style.indent));
        format!(
            " catch ({} {name}) {{\n{inner}{}\n{blank}}}",
            names.join(" | "),
            marked(&format!("throw new RuntimeException({name});"))
        )
    }
}
