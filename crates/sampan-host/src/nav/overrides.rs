//! Navigation needs the declaration that actually overrides the target.
//! A method name and arity are only a cheap first filter. Resolve both
//! signatures in the subclass, including substitutions along every edge.

use crate::index::source_path;
use crate::project::{Snapshot, View};
use crate::refactor::thing::{Thing, own_type};
use sampan_java::decl::*;
use sampan_java::types::{Found, Graph, TypeEntry, substitute};

pub(crate) fn inherited(owner: &TypeEntry, m: &Member, by: &TypeEntry) -> bool {
    if m.kind != MemberKind::Method || m.flags.intersects(Flags::STATIC | Flags::PRIVATE) {
        return false;
    }
    owner.decl.name == by.decl.name
        || m.flags.intersects(Flags::PUBLIC | Flags::PROTECTED)
        || matches!((owner.unit(), by.unit()), (Some(a), Some(b)) if a.package == b.package)
}

/// Class parameters are specialized by the receiver. A method's own type
/// parameters shadow class parameters and have an independent erasure.
pub(crate) fn parameters(graph: Graph, found: &Found) -> Option<Vec<TypeRef>> {
    let m = found.member();
    let mut generics = found.generics.clone();
    for parameter in &m.type_params {
        let bound = parameter.bound.as_ref().map_or_else(
            || TypeRef::new("java.lang.Object"),
            |ty| graph.canonicalize(ty, &found.owner, &m.type_params),
        );
        generics.insert(
            parameter.name.clone(),
            TypeRef {
                args: vec![],
                ..bound
            },
        );
    }
    m.params
        .iter()
        .map(|p| {
            let ty = graph.canonicalize(&p.ty, &found.owner, &m.type_params);
            let ty = substitute(&ty, &generics);
            (!ty.is_unknown() && !ty.name.is_empty()).then_some(ty)
        })
        .collect()
}

pub(crate) fn same(a: &[TypeRef], b: &[TypeRef]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.name == b.name
                && a.dims == b.dims
                && (a.args == b.args || a.args.is_empty() || b.args.is_empty())
        })
}

/// Match in the declaring type before Graph::methods coalesces overloads
/// whose parameter types happen to share a simple name.
fn declared(
    graph: Graph,
    entry: &TypeEntry,
    ty: &TypeRef,
    in_class: &TypeEntry,
    name: &str,
    params: &[TypeRef],
) -> Option<Found> {
    let mut matches = entry.decl.members.iter().enumerate().filter_map(|(index, m)| {
        if m.name != name || m.params.len() != params.len() || !inherited(entry, m, in_class) {
            return None;
        }
        let found = Found {
            owner: entry.clone(),
            index,
            generics: graph.generics(entry, ty),
        };
        same(params, &parameters(graph, &found)?).then_some(found)
    });
    let only = matches.next()?;
    matches.next().is_none().then_some(only)
}

/// Nearest overridden method on each direct supertype's branch.
pub(crate) fn above(graph: Graph, own: &Found) -> Vec<Found> {
    let m = own.member();
    if !inherited(&own.owner, m, &own.owner) {
        return vec![];
    }
    let Some(params) = parameters(graph, own) else {
        return vec![];
    };
    let mut out = Vec::new();
    for parent in graph.supertypes(&own_type(&own.owner)) {
        let found = graph.walk(&parent, |ty, entry| {
            declared(graph, entry, ty, &own.owner, &m.name, &params)
        });
        if let Some(found) = found
            && !out
                .iter()
                .any(|f: &Found| f.owner.decl.name == found.owner.decl.name && f.index == found.index)
        {
            out.push(found);
        }
    }
    out
}

fn concrete(t: &TypeRef) -> bool {
    matches!(t.wild, Wild::No) && t.variable().is_none() && !t.is_unknown() && t.args.iter().all(concrete)
}

pub(super) fn implementation(snapshot: &Snapshot, class: &TypeEntry, target: &Found) -> Option<Found> {
    let m = target.member();
    if !inherited(&target.owner, m, class) || m.flags.contains(Flags::FINAL) {
        return None;
    }
    let view = View::new(snapshot, source_path(class)?);
    let graph = Graph { types: &view };
    let own = own_type(class);
    let parent = graph.as_super(&own, &target.owner.decl.name)?;
    // The same qualified name can occur in several modules.
    if Thing::of_type(&graph.types.find(&parent.name)?) != Thing::of_type(&target.owner) {
        return None;
    }
    let generics = graph.generics(&target.owner, &parent);
    // At an invocation through Port<String>, a Port<Integer> implementation
    // is incompatible. At the declaration Port<T> keep all specializations.
    for (name, actual) in &generics {
        if let Some(expected) = target.generics.get(name)
            && concrete(expected)
            && concrete(actual)
            && expected != actual
        {
            return None;
        }
    }
    let base = Found {
        generics,
        ..target.clone()
    };
    let params = parameters(graph, &base)?;
    if let Some(method) = declared(graph, class, &own, class, &m.name, &params) {
        let allowed = if m.flags.contains(Flags::PUBLIC) {
            method.member().flags.contains(Flags::PUBLIC)
        } else {
            !m.flags.contains(Flags::PROTECTED)
                || method.member().flags.intersects(Flags::PROTECTED | Flags::PUBLIC)
        };
        return allowed.then_some(method);
    }
    // A class can implement an interface with a public method it inherits
    // from a superclass that never mentioned the interface itself.
    if !target.owner.decl.is_interface()
        || class.decl.superclass.is_none()
        || class.decl.interfaces.is_empty()
    {
        return None;
    }
    graph
        .walk(&own, |ty, entry| {
            if entry.decl.name == class.decl.name || entry.decl.is_interface() || entry.unit().is_none() {
                return None;
            }
            declared(graph, entry, ty, class, &m.name, &params)
        })
        .filter(|f| f.member().flags.contains(Flags::PUBLIC) && !f.member().flags.contains(Flags::ABSTRACT))
}
