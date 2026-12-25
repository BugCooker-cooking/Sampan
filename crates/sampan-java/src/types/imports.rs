//! Static imports have separate namespaces for fields and methods. An
//! explicitly imported name hides *all* on-demand overloads of that name.
//! Keep different owners at the same priority for overload resolution.

use super::{Found, Graph, TypeEntry};
use crate::decl::*;
use std::collections::{BTreeMap, HashSet};

impl TypeEntry {
    /// An import appears outside the body of any accessing subclass or nest.
    pub fn importable(&self, package: &str) -> bool {
        !self.unit().is_some_and(|u| u.package.is_empty()) && self.visible_from(package, |_, _| false)
    }

    /// Check every enclosing type. Code inside a nest or subclass can
    /// additionally use private or protected types inaccessible in imports.
    pub fn visible_from(&self, package: &str, inside: impl Fn(&str, Flags) -> bool) -> bool {
        let Some(unit) = self.unit() else {
            return self.decl.flags.contains(Flags::PUBLIC);
        };
        if unit.package.is_empty() && !package.is_empty() {
            return false;
        }
        let mut decl = self.decl.as_ref();
        loop {
            let Some((name, _)) = decl.name.rsplit_once('.').filter(|(p, _)| *p != unit.package) else {
                return unit.package == package || decl.flags.contains(Flags::PUBLIC);
            };
            let Some(outer) = unit.types.iter().find(|t| t.name == name) else {
                return false;
            };
            if !outer.is_interface()
                && !decl.flags.contains(Flags::PUBLIC)
                && (decl.flags.contains(Flags::PRIVATE) || unit.package != package)
                && !inside(name, decl.flags)
            {
                return false;
            }
            decl = outer;
        }
    }
}

impl Found {
    /// Inaccessible superclass declarations and static interface methods
    /// are not inherited, so they cannot shadow a lexical import.
    pub fn inherited_by(&self, through: &str, package: &str) -> bool {
        if self.owner.decl.name == through {
            return true;
        }
        let m = self.member();
        !(m.is_static() && m.kind == MemberKind::Method && self.owner.decl.is_interface())
            && (m.flags.intersects(Flags::PUBLIC | Flags::PROTECTED)
                || !m.flags.contains(Flags::PRIVATE)
                    && self.owner.unit().is_some_and(|u| u.package == package))
    }

    /// A public member of a package-private superclass remains importable
    /// through a visible subclass.
    pub fn statically_importable(&self, through: &str, package: &str) -> bool {
        let m = self.member();
        m.is_static()
            && self.inherited_by(through, package)
            && (m.flags.contains(Flags::PUBLIC)
                || !m.flags.contains(Flags::PRIVATE)
                    && self.owner.unit().is_some_and(|u| u.package == package))
    }
}

#[derive(Default)]
struct Requested<'a> {
    all: bool,
    names: HashSet<&'a str>,
}

impl Graph<'_> {
    /// Return (declaration, explicit import) pairs. Restrict lookups to the
    /// requested name during inference, or enumerate all names for completion.
    pub fn static_imports(
        &self,
        package: &str,
        imports: &[Import],
        name: Option<&str>,
    ) -> Vec<(Found, bool)> {
        let mut owners = BTreeMap::<&str, Requested>::new();
        for import in imports.iter().filter(|i| i.is_static) {
            if import.wildcard {
                owners.entry(&import.path).or_default().all = true;
            } else if let Some((owner, member)) = import.path.rsplit_once('.')
                && name.is_none_or(|n| n == member)
            {
                owners.entry(owner).or_default().names.insert(member);
            }
        }
        let mut by_name = BTreeMap::<(String, bool), Vec<(Found, bool)>>::new();
        for (owner, requested) in owners {
            if !self.types.find(owner).is_some_and(|e| e.importable(package)) {
                continue;
            }
            let matches = |m: &Member| {
                m.kind != MemberKind::Constructor
                    && name.is_none_or(|n| n == m.name)
                    && (requested.all || requested.names.contains(m.name.as_str()))
            };
            for found in self.collect(&TypeRef::new(owner), &matches) {
                if !found.statically_importable(owner, package) {
                    continue;
                }
                let m = found.member();
                let explicit = requested.names.contains(m.name.as_str());
                let group = by_name.entry((m.name.clone(), m.kind.is_callable())).or_default();
                if let Some((_, old)) = group.first() {
                    if *old && !explicit {
                        continue;
                    }
                    if !*old && explicit {
                        group.clear();
                    }
                }
                if !group
                    .iter()
                    .any(|(f, _)| f.owner.decl.name == found.owner.decl.name && f.index == found.index)
                {
                    group.push((found, explicit));
                }
            }
        }
        by_name.into_values().flatten().collect()
    }
}
