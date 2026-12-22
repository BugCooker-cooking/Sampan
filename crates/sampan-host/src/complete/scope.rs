//! Java accessibility at the cursor. Enclosing classes still expose their
//! static members when a static declaration cuts off the enclosing instance.

use crate::project::Snapshot;
use crate::refactor::code::has_modifier;
use sampan_java::decl::*;
use sampan_java::infer::Analysis;
use sampan_java::syntax::type_kind;
use sampan_java::types::{Found, Graph, TypeEntry};
use tree_sitter::Node;

pub(super) struct Scope<'a> {
    pub snapshot: &'a Snapshot,
    pub graph: Graph<'a>,
    pub enclosing: Vec<TypeRef>,
    /// Number of innermost enclosing types with an available instance.
    pub instances: usize,
    package: &'a str,
    here: String,
}

impl<'a> Scope<'a> {
    pub fn new(snapshot: &'a Snapshot, analysis: &Analysis<'a>, at: Node) -> Self {
        let mut instances = 0;
        let mut node = at;
        while let Some(parent) = node.parent() {
            node = parent;
            match node.kind() {
                "static_initializer"
                | "constant_declaration"
                | "explicit_constructor_invocation"
                | "enum_constant" => break,
                "field_declaration" | "method_declaration" if has_modifier(node, "static") => break,
                "class_body"
                    if node
                        .parent()
                        .is_some_and(|p| p.kind() == "object_creation_expression") =>
                {
                    instances += 1;
                }
                _ if type_kind(node).is_some() => {
                    instances += 1;
                    if node.kind() != "class_declaration"
                        || has_modifier(node, "static")
                        || node
                            .parent()
                            .is_some_and(|p| matches!(p.kind(), "interface_body" | "annotation_type_body"))
                    {
                        break;
                    }
                }
                _ => {}
            }
        }
        Scope {
            snapshot,
            graph: analysis.graph,
            enclosing: analysis.this_types(at),
            instances,
            package: &analysis.unit.package,
            here: analysis.enclosing_type(at),
        }
    }

    pub fn has_instance(&self, name: &str) -> bool {
        self.enclosing.iter().take(self.instances).any(|t| t.name == name)
    }

    fn same_nest(&self, owner: &str) -> bool {
        fn top<'s>(name: &'s str, package: &str) -> Option<&'s str> {
            name.strip_prefix(package)?
                .trim_start_matches('.')
                .split('.')
                .next()
        }
        top(&self.here, self.package).is_some_and(|name| Some(name) == top(owner, self.package))
    }

    pub fn member(&self, receiver: &TypeRef, found: &Found, importing: bool, on_super: bool) -> bool {
        if importing {
            return found.statically_importable(&receiver.name, self.package);
        }
        let m = found.member();
        let owner = &found.owner.decl;
        // Static interface methods are not inherited by implementing types.
        if owner.is_interface()
            && m.kind == MemberKind::Method
            && m.is_static()
            && owner.name != receiver.name
        {
            return false;
        }
        if m.flags.contains(Flags::PUBLIC) {
            return true;
        }
        let same_package = found.owner.unit().map_or_else(
            || {
                owner
                    .name
                    .rsplit_once('.')
                    .is_some_and(|(p, _)| p == self.package)
            },
            |u| u.package == self.package,
        );
        if m.flags.contains(Flags::PRIVATE) {
            return same_package && owner.name == receiver.name && self.same_nest(&owner.name);
        }
        // Outside the declaring package a protected instance member needs
        // a receiver of the accessing subclass (or a subtype of it).
        same_package
            || m.flags.contains(Flags::PROTECTED)
                && self.enclosing.iter().any(|here| {
                    self.graph.is_subtype(here, &owner.name)
                        && (m.is_static() || on_super || self.graph.is_subtype(receiver, &here.name))
                })
    }

    pub fn visible_type(&self, entry: &TypeEntry, importing: bool) -> bool {
        if importing {
            return entry.importable(self.package);
        }
        entry.visible_from(self.package, |name, flags| {
            if flags.contains(Flags::PRIVATE) {
                entry.unit().is_some_and(|u| u.package == self.package) && self.same_nest(name)
            } else {
                flags.contains(Flags::PROTECTED)
                    && self.enclosing.iter().any(|t| self.graph.is_subtype(t, name))
            }
        })
    }

    pub fn constructor_reference(&self, ty: &TypeRef) -> bool {
        if ty.dims > 0 {
            return true;
        }
        let Some(owner) = self.graph.types.find(&ty.name) else {
            return false;
        };
        if !matches!(owner.decl.kind, TypeKind::Class | TypeKind::Record)
            || owner.decl.flags.contains(Flags::ABSTRACT)
            || !self.visible_type(&owner, false)
        {
            return false;
        }
        let constructors = self.graph.constructors(ty);
        constructors.is_empty() || constructors.iter().any(|f| self.member(ty, f, false, false))
    }
}
