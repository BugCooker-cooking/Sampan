//! The graph of all known types: names, inheritance and generics.

mod imports;

use crate::decl::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

/// Where declarations come from. Implemented by the project index.
pub trait Types: Sync {
    fn find(&self, canonical: &str) -> Option<TypeEntry>;
}

#[derive(Debug, Clone)]
pub struct TypeEntry {
    pub decl: Arc<TypeDecl>,
    pub origin: Origin,
}

#[derive(Debug, Clone)]
pub enum Origin {
    /// Names in the declaration are relative to this file.
    Source { path: Arc<Path>, unit: Arc<SourceUnit> },
    /// Names in the declaration are canonical.
    Library { archive: Arc<Path> },
}

impl TypeEntry {
    pub fn unit(&self) -> Option<&Arc<SourceUnit>> {
        match &self.origin {
            Origin::Source { unit, .. } => Some(unit),
            Origin::Library { .. } => None,
        }
    }
}

/// A member together with the type it was found in.
#[derive(Debug, Clone)]
pub struct Found {
    pub owner: TypeEntry,
    pub index: usize,
    /// What the type parameters of `owner` stand for.
    pub generics: Subst,
}

impl Found {
    pub fn member(&self) -> &Member {
        &self.owner.decl.members[self.index]
    }
}

pub type Subst = HashMap<String, TypeRef>;

/// Replaces type variables. Unknown ones stay.
pub fn substitute(ty: &TypeRef, with: &Subst) -> TypeRef {
    fn go(ty: &TypeRef, with: &Subst, depth: usize) -> TypeRef {
        if let Some(value) = ty
            .variable()
            .and_then(|v| with.get(v))
            .filter(|v| *v != ty && depth < 20)
        {
            let mut out = go(value, with, depth + 1);
            out.dims += ty.dims;
            out.wild = ty.wild.or(out.wild);
            return out;
        }
        TypeRef {
            name: ty.name.clone(),
            args: ty.args.iter().map(|a| go(a, with, depth + 1)).collect(),
            dims: ty.dims,
            wild: ty.wild,
        }
    }
    go(ty, with, 0)
}

pub fn boxed(primitive: &str) -> Option<&'static str> {
    Some(match primitive {
        "int" => "java.lang.Integer",
        "long" => "java.lang.Long",
        "boolean" => "java.lang.Boolean",
        "double" => "java.lang.Double",
        "float" => "java.lang.Float",
        "char" => "java.lang.Character",
        "byte" => "java.lang.Byte",
        "short" => "java.lang.Short",
        "void" => "java.lang.Void",
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub struct Graph<'a> {
    pub types: &'a dyn Types,
}

impl<'a> Graph<'a> {
    /// Finds out which type a name in a source file means, by the rules of the
    /// language: enclosing and inherited types, imports, the own package,
    /// on-demand imports and `java.lang`.
    pub fn resolve_name(&self, name: &str, unit: &SourceUnit, enclosing: &str) -> Option<TypeEntry> {
        let (first, rest) = name.split_once('.').map_or((name, None), |(f, r)| (f, Some(r)));
        let found = self.resolve_simple(first, unit, enclosing);
        match (found, rest) {
            (Some(outer), Some(rest)) => self.types.find(&format!("{}.{rest}", outer.decl.name)),
            (found @ Some(_), None) => found,
            // Not a visible type, so it can only be a qualified name.
            (None, _) => self
                .types
                .find(name)
                .filter(|_| rest.is_some() || unit.package.is_empty()),
        }
    }

    fn resolve_simple(&self, name: &str, unit: &SourceUnit, enclosing: &str) -> Option<TypeEntry> {
        let mut outer = enclosing;
        while !outer.is_empty() && outer != unit.package {
            if outer.rsplit('.').next() == Some(name) {
                return self.types.find(outer);
            }
            if let Some(found) = self.nested(outer, name) {
                return Some(found);
            }
            outer = outer.rsplit_once('.').map_or("", |(o, _)| o);
        }
        for import in unit.imports.iter().filter(|i| !i.wildcard) {
            if import.path.rsplit('.').next() == Some(name)
                && let Some(found) = self.types.find(&import.path)
            {
                return Some(found);
            }
        }
        let own = if unit.package.is_empty() {
            name.to_owned()
        } else {
            format!("{}.{name}", unit.package)
        };
        self.types.find(&own).or_else(|| {
            let packages = unit
                .imports
                .iter()
                .filter(|i| i.wildcard)
                .map(|i| i.path.as_str());
            packages
                .chain(["java.lang"])
                .find_map(|p| self.types.find(&format!("{p}.{name}")))
        })
    }

    /// A type nested in `outer` or in one of its supertypes.
    fn nested(&self, outer: &str, name: &str) -> Option<TypeEntry> {
        if let Some(found) = self.types.find(&format!("{outer}.{name}")) {
            return Some(found);
        }
        let mut seen = HashSet::from([outer.to_owned()]);
        let mut queue = VecDeque::from([self.types.find(outer)?]);
        while let Some(entry) = queue.pop_front().filter(|_| seen.len() < 40) {
            for parent in entry.decl.superclass.iter().chain(&entry.decl.interfaces) {
                // While resolving the name of a supertype, the supertypes must
                // not be searched again, so only plain lookups are used here.
                let found = match &entry.origin {
                    Origin::Library { .. } => self.types.find(&parent.name),
                    Origin::Source { unit, .. } => self.resolve_outside(&parent.name, unit, &entry.decl.name),
                };
                let Some(found) = found.filter(|f| seen.insert(f.decl.name.clone())) else {
                    continue;
                };
                if let Some(nested) = self.types.find(&format!("{}.{name}", found.decl.name)) {
                    return Some(nested);
                }
                queue.push_back(found);
            }
        }
        None
    }

    fn resolve_outside(&self, name: &str, unit: &SourceUnit, declared: &str) -> Option<TypeEntry> {
        let outer = declared.rsplit_once('.').map_or("", |(o, _)| o);
        let sibling =
            (!outer.is_empty() && outer != unit.package).then(|| self.types.find(&format!("{outer}.{name}")));
        sibling.flatten().or_else(|| self.resolve_name(name, unit, ""))
    }

    /// Turns a type from a declaration into canonical names. Names that are
    /// type parameters of the declaration become variables.
    pub fn canonicalize(&self, ty: &TypeRef, owner: &TypeEntry, own_params: &[TypeParam]) -> TypeRef {
        let Origin::Source { unit, .. } = &owner.origin else {
            return ty.clone();
        };
        self.canonicalize_in(ty, unit, &owner.decl.name, &|name| {
            own_params
                .iter()
                .chain(&owner.decl.type_params)
                .any(|p| p.name == name)
                || self.outer_declares(&owner.decl, name)
        })
    }

    fn outer_declares(&self, decl: &TypeDecl, param: &str) -> bool {
        // Static nested types cannot use the parameters of the outer type.
        if decl.flags.contains(Flags::STATIC) {
            return false;
        }
        let outer = decl.name.rsplit_once('.').and_then(|(o, _)| self.types.find(o));
        outer.is_some_and(|o| {
            o.decl.type_params.iter().any(|p| p.name == param) || self.outer_declares(&o.decl, param)
        })
    }

    pub fn canonicalize_in(
        &self,
        ty: &TypeRef,
        unit: &SourceUnit,
        enclosing: &str,
        is_param: &dyn Fn(&str) -> bool,
    ) -> TypeRef {
        let name = if ty.is_unknown() || is_primitive(&ty.name) || ty.variable().is_some() {
            ty.name.clone()
        } else if is_param(&ty.name) {
            format!("#{}", ty.name)
        } else {
            match self.resolve_name(&ty.name, unit, enclosing) {
                Some(found) => found.decl.name.clone(),
                // A class that is not on the class path. The import still says
                // what it is called.
                None => unit
                    .imports
                    .iter()
                    .find(|i| !i.wildcard && i.path.rsplit('.').next() == Some(&ty.name))
                    .map_or_else(|| ty.name.clone(), |i| i.path.clone()),
            }
        };
        let args = ty
            .args
            .iter()
            .map(|a| self.canonicalize_in(a, unit, enclosing, is_param))
            .collect();
        TypeRef {
            name,
            args,
            dims: ty.dims,
            wild: ty.wild,
        }
    }

    /// The type of a member with everything known about generics filled in.
    pub fn member_type(&self, found: &Found, ty: &TypeRef) -> TypeRef {
        substitute(
            &self.canonicalize(ty, &found.owner, &found.member().type_params),
            &found.generics,
        )
    }

    pub fn generics(&self, entry: &TypeEntry, ty: &TypeRef) -> Subst {
        let args = ty
            .args
            .iter()
            .cloned()
            .chain(std::iter::repeat(TypeRef::unknown()));
        let mut names: Vec<String> = entry.decl.type_params.iter().map(|p| p.name.clone()).collect();
        let mut inner = entry.clone();
        while !inner.decl.flags.contains(Flags::STATIC)
            && let Some(outer) = inner
                .decl
                .name
                .rsplit_once('.')
                .and_then(|(o, _)| self.types.find(o))
        {
            names.extend(outer.decl.type_params.iter().map(|p| p.name.clone()));
            inner = outer;
        }
        names.into_iter().zip(args).collect()
    }

    /// The direct supertypes of a type.
    pub fn supertypes(&self, ty: &TypeRef) -> Vec<TypeRef> {
        let Some(entry) = self.types.find(&ty.name) else {
            return Vec::new();
        };
        let generics = self.generics(&entry, ty);
        let implied = match entry.decl.kind {
            _ if entry.decl.name == "java.lang.Object" => None,
            TypeKind::Enum if entry.unit().is_some() => {
                let this = TypeRef::new(entry.decl.name.clone());
                Some(TypeRef {
                    name: "java.lang.Enum".into(),
                    args: vec![this],
                    dims: 0,
                    ..Default::default()
                })
            }
            TypeKind::Record if entry.unit().is_some() => Some(TypeRef::new("java.lang.Record")),
            TypeKind::Annotation => Some(TypeRef::new("java.lang.annotation.Annotation")),
            _ if entry.decl.superclass.is_none() => Some(TypeRef::new("java.lang.Object")),
            _ => None,
        };
        let declared = entry.decl.superclass.iter().chain(&entry.decl.interfaces);
        declared
            .map(|s| substitute(&self.canonicalize(s, &entry, &[]), &generics))
            .chain(implied)
            .collect()
    }

    /// Visits a type and all its supertypes, nearest first, until `visit`
    /// returns something.
    pub fn walk<R>(
        &self,
        ty: &TypeRef,
        mut visit: impl FnMut(&TypeRef, &TypeEntry) -> Option<R>,
    ) -> Option<R> {
        let start = if ty.dims > 0 {
            TypeRef::new("java.lang.Object")
        } else {
            ty.clone()
        };
        let mut seen = HashSet::from([start.name.clone()]);
        let mut queue = VecDeque::from([start]);
        let mut object = None;
        while let Some(current) = queue.pop_front() {
            // Every path ends in Object. It goes last, so that an interface
            // can redeclare its methods.
            if current.name == "java.lang.Object" && !queue.is_empty() {
                object = Some(current);
                continue;
            }
            if let Some(entry) = self.types.find(&current.name) {
                if let Some(result) = visit(&current, &entry) {
                    return Some(result);
                }
                for parent in self.supertypes(&current) {
                    if seen.insert(parent.name.clone()) {
                        queue.push_back(parent);
                    }
                }
            }
            if queue.is_empty() {
                queue.extend(object.take());
            }
        }
        None
    }

    pub fn field(&self, ty: &TypeRef, name: &str) -> Option<Found> {
        self.walk(ty, |current, entry| {
            let index = entry
                .decl
                .members
                .iter()
                .position(|m| !m.kind.is_callable() && m.name == name)?;
            Some(Found {
                owner: entry.clone(),
                index,
                generics: self.generics(entry, current),
            })
        })
    }

    /// All methods with a name, the most derived ones first. Methods that are
    /// overridden further down are left out.
    pub fn methods(&self, ty: &TypeRef, name: &str) -> Vec<Found> {
        self.collect(ty, &|m| m.kind == MemberKind::Method && m.name == name)
    }

    pub fn members(&self, ty: &TypeRef) -> Vec<Found> {
        self.collect(ty, &|m| m.kind != MemberKind::Constructor)
    }

    pub fn constructors(&self, ty: &TypeRef) -> Vec<Found> {
        let Some(entry) = self.types.find(&ty.name) else {
            return Vec::new();
        };
        let is_constructor = |i: &usize| entry.decl.members[*i].kind == MemberKind::Constructor;
        (0..entry.decl.members.len())
            .filter(is_constructor)
            .map(|index| Found {
                owner: entry.clone(),
                index,
                generics: self.generics(&entry, ty),
            })
            .collect()
    }

    fn collect(&self, ty: &TypeRef, wanted: &dyn Fn(&Member) -> bool) -> Vec<Found> {
        let mut out: Vec<Found> = Vec::new();
        let mut seen: HashSet<(String, Option<Vec<String>>)> = HashSet::new();
        self.walk(ty, |current, entry| {
            let generics = self.generics(entry, current);
            for (index, m) in entry.decl.members.iter().enumerate().filter(|(_, m)| wanted(m)) {
                let params = m
                    .kind
                    .is_callable()
                    .then(|| m.params.iter().map(|p| simple_erasure(&p.ty)).collect());
                if seen.insert((m.name.clone(), params)) {
                    out.push(Found {
                        owner: entry.clone(),
                        index,
                        generics: generics.clone(),
                    });
                }
            }
            None::<()>
        });
        out
    }

    pub fn is_subtype(&self, ty: &TypeRef, of: &str) -> bool {
        of == "java.lang.Object" || self.walk(ty, |t, _| (t.name == of).then_some(())).is_some()
    }

    /// `ty` seen as one of its supertypes, with the type arguments that apply.
    pub fn as_super(&self, ty: &TypeRef, name: &str) -> Option<TypeRef> {
        self.walk(ty, |t, _| (t.name == name).then(|| t.clone()))
    }

    /// The one abstract method of a functional interface.
    pub fn functional_method(&self, ty: &TypeRef) -> Option<Found> {
        if ty.dims > 0 || !self.types.find(&ty.name)?.decl.is_interface() {
            return None;
        }
        let object = self.types.find("java.lang.Object");
        let from_object = |name: &str| {
            object
                .as_ref()
                .is_some_and(|o| o.decl.members.iter().any(|m| m.name == name))
        };
        let mut only: Option<Found> = None;
        let mut implemented: HashSet<(String, usize)> = HashSet::new();
        let several = self.walk(ty, |current, entry| {
            for (index, m) in entry.decl.members.iter().enumerate() {
                let key = (m.name.clone(), m.params.len());
                if m.kind != MemberKind::Method || m.is_static() || from_object(&m.name) {
                    continue;
                }
                if !m.flags.contains(Flags::ABSTRACT) {
                    implemented.insert(key);
                } else if !implemented.contains(&key) {
                    match &only {
                        Some(f)
                            if (f.member().name.as_str(), f.member().params.len())
                                != (&m.name, m.params.len()) =>
                        {
                            return Some(());
                        }
                        Some(_) => {}
                        None => {
                            only = Some(Found {
                                owner: entry.clone(),
                                index,
                                generics: self.generics(entry, current),
                            })
                        }
                    }
                }
            }
            None
        });
        only.filter(|_| several.is_none())
    }
}

/// Whether two canonical types are the same for the JVM. Type variables can
/// stand for anything.
pub fn same_erasure(a: &TypeRef, b: &TypeRef) -> bool {
    let is_open = |t: &TypeRef| t.variable().is_some() || t.is_unknown();
    is_open(a) || is_open(b) || (&a.name, a.dims) == (&b.name, b.dims)
}

/// Enough of a parameter type to recognise an override. Type variables match
/// each other, because the overriding method names the actual type.
fn simple_erasure(ty: &TypeRef) -> String {
    let name = ty.name.rsplit('.').next().unwrap_or("");
    format!("{name}{}", "[]".repeat(ty.dims as usize))
}
