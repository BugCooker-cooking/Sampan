//! A static view of candidates declared in project sources. Runtime-conditional
//! beans and unresolved injection points are not reported as wiring errors.
use super::profiles;
use crate::index::source_path;
use crate::project::{Snapshot, View};
use sampan_java::decl::{Annotation, Flags, Member, MemberKind, Span, TypeKind, TypeRef};
use sampan_java::types::{Graph, TypeEntry, Types};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use ts_rs::TS;

const MAX_BEANS: usize = 5000;
const MAX_INJECTIONS: usize = 20000;
const MAX_TARGETS: usize = 96;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub(super) struct SpringBean {
    name: String,
    ty: String,
    owner: String,
    factory: Option<String>,
    stereotype: String,
    path: String,
    span: Span,
    primary: bool,
    conditional: bool,
    dependencies: Vec<SpringInjection>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct SpringInjection {
    name: String,
    ty: String,
    span: Span,
    kind: SpringInjectionKind,
    qualifier: Option<String>,
    optional: bool,
    multiple: bool,
    // Indexes into the same immutable response. Several targets for a
    // single-valued injection are candidates, not a resolution.
    targets: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
enum SpringInjectionKind {
    Field,
    Constructor,
    Method,
    Factory,
}

struct Candidate<'a> {
    entry: &'a TypeEntry,
    factory: Option<&'a Member>,
    ty: TypeRef,
    names: Vec<String>,
    bean: SpringBean,
}

fn component(entry: &TypeEntry) -> Option<&Annotation> {
    let ty = &entry.decl;
    if ty.kind == TypeKind::Annotation {
        return None;
    }
    ty.annotations.iter().find(|a| {
        let label = a.simple_name();
        if ty.is_interface() {
            return label == "FeignClient"
                || label == "Mapper"
                    && (a.name == "org.apache.ibatis.annotations.Mapper"
                        || entry.unit().is_some_and(|u| {
                            u.imports
                                .iter()
                                .any(|i| i.path == "org.apache.ibatis.annotations.Mapper")
                        }));
        }
        !ty.flags.contains(Flags::ABSTRACT)
            && matches!(
                label,
                "Component"
                    | "Controller"
                    | "RestController"
                    | "Configuration"
                    | "Service"
                    | "Repository"
                    | "ControllerAdvice"
                    | "RestControllerAdvice"
                    | "SpringBootApplication"
                    | "SpringBootConfiguration"
                    | "Named"
            )
    })
}

fn decapitalize(simple: &str) -> String {
    // JavaBeans: URLService stays URLService.
    let mut chars = simple.chars();
    if let Some(first) = chars.next()
        && !chars.clone().next().is_some_and(char::is_uppercase)
    {
        return first.to_lowercase().chain(chars).collect();
    }
    simple.into()
}

fn names(raw: Option<&str>, fallback: String) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(raw) = raw {
        let raw = raw
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .unwrap_or(raw);
        names.extend(
            raw.split(',')
                .filter_map(|s| super::literal(s.trim()))
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        );
    }
    if names.is_empty() {
        names.push(fallback);
    }
    names
}

fn candidate<'a>(
    graph: Graph,
    entry: &'a TypeEntry,
    factory: Option<&'a Member>,
    a: &Annotation,
) -> Candidate<'a> {
    let class = &entry.decl;
    let annotations = factory.map_or(&class.annotations, |m| &m.annotations);
    let mut names = names(
        a.arg("name").or_else(|| a.arg("value")),
        factory.map_or_else(|| decapitalize(class.simple_name()), |m| m.name.clone()),
    );
    if let Some(name) = annotations
        .iter()
        .find(|a| a.simple_name() == "Qualifier")
        .and_then(|q| q.arg("value"))
        .and_then(super::literal)
    {
        names.push(name.to_owned());
    }
    let ty = factory.map_or_else(
        || TypeRef::new(class.name.clone()),
        |m| graph.canonicalize(&m.ty, entry, &m.type_params),
    );
    let bean = SpringBean {
        name: names[0].clone(),
        ty: ty.name.clone(),
        owner: class.name.clone(),
        factory: factory.map(|m| m.name.clone()),
        stereotype: a.simple_name().to_owned(),
        path: source_path(entry).unwrap().to_string_lossy().into_owned(),
        span: factory.map_or(class.span, |m| m.span),
        primary: annotations.iter().any(|a| a.simple_name() == "Primary"),
        conditional: annotations
            .iter()
            .chain(&class.annotations)
            .any(|a| a.simple_name().starts_with("Conditional")),
        dependencies: Vec::new(),
    };
    Candidate {
        entry,
        factory,
        ty,
        names,
        bean,
    }
}

// Scope source lookup to the selected application's runtime modules. Do not
// resolve a duplicate class in another module based only on iteration order.
struct Visible<'a> {
    unique: HashMap<&'a str, Option<&'a TypeEntry>>,
    view: View<'a>,
}

impl Types for Visible<'_> {
    fn find(&self, canonical: &str) -> Option<TypeEntry> {
        if let Some(entry) = self.unique.get(canonical) {
            return entry.cloned();
        }
        if !self.view.snapshot.index.named(canonical).is_empty() {
            return None;
        }
        self.view.find(canonical)
    }
}

type Providers = HashMap<String, Vec<(usize, TypeRef)>>;

fn providers(graph: Graph, beans: &[Candidate], partial: &mut bool) -> Providers {
    let mut result = Providers::new();
    for (index, bean) in beans.iter().enumerate() {
        let mut seen = HashSet::new();
        let mut stack = vec![bean.ty.clone()];
        while let Some(ty) = stack.pop() {
            if ty.name == "java.lang.Object" || !seen.insert(ty.name.clone()) {
                continue;
            }
            if seen.len() > 96 {
                *partial = true;
                break;
            }
            // If a type is missing, an unqualified simple name alone cannot
            // establish identity across packages.
            if !ty.name.contains('.') && graph.types.find(&ty.name).is_none() {
                continue;
            }
            stack.extend(graph.supertypes(&ty));
            result.entry(ty.name.clone()).or_default().push((index, ty));
        }
    }
    result
}

struct Dependencies<'a> {
    beans: &'a [Candidate<'a>],
    graph: Graph<'a>,
    providers: &'a Providers,
    owner: usize,
}

impl Dependencies<'_> {
    fn injection(
        &self,
        member: &Member,
        name: &str,
        ty: &TypeRef,
        annotations: &[Annotation],
        kind: SpringInjectionKind,
    ) -> Option<SpringInjection> {
        if annotations.iter().any(|a| a.simple_name() == "Value") {
            return None;
        }
        let optional = annotations.iter().any(|a| a.simple_name() == "Nullable")
            || member.annotation("Autowired").and_then(|a| a.arg("required")) == Some("false");
        let qualifier = annotations
            .iter()
            .find(|a| matches!(a.simple_name(), "Qualifier" | "Named" | "Resource"));
        let by_name = qualifier.is_some_and(|a| a.simple_name() == "Resource");
        let explicit = qualifier.and_then(|a| a.arg(if by_name { "name" } else { "value" }));
        let qualifier = explicit.and_then(super::literal);
        let want = self
            .graph
            .canonicalize(ty, self.beans[self.owner].entry, &member.type_params);
        let (want, multiple, optional) = match (want.name.as_str(), want.args.as_slice(), want.dims) {
            (
                "java.util.Optional"
                | "org.springframework.beans.factory.ObjectProvider"
                | "javax.inject.Provider"
                | "jakarta.inject.Provider",
                [one],
                0,
            ) => (one.clone(), false, true),
            ("java.util.List" | "java.util.Set" | "java.util.Collection", [one], 0) => {
                (one.clone(), true, optional)
            }
            ("java.util.Map", [k, one], 0) if k.name == "java.lang.String" => (one.clone(), true, optional),
            (_, _, 1) => (TypeRef { dims: 0, ..want }, true, optional),
            _ => (want, false, optional),
        };
        let named = |id: usize, name: &str| self.beans[id].names.iter().any(|n| n == name);
        let mut targets: Vec<_> = self
            .providers
            .get(&want.name)
            .into_iter()
            .flatten()
            .filter(|(id, offered)| {
                *id != self.owner
                    && want.dims == offered.dims
                    && (want.args.is_empty() || want.args == offered.args)
                    && (explicit.is_none() || qualifier.is_some_and(|q| named(*id, q)))
            })
            .map(|(id, _)| *id)
            .collect();
        if !multiple && targets.len() > 1 {
            let by_id = || {
                targets
                    .iter()
                    .copied()
                    .filter(|id| named(*id, name))
                    .collect::<Vec<_>>()
            };
            let primary = targets
                .iter()
                .copied()
                .filter(|id| self.beans[*id].bean.primary)
                .collect::<Vec<_>>();
            if by_name && by_id().len() == 1 {
                targets = by_id();
            } else if primary.len() == 1 {
                targets = primary;
            } else if primary.is_empty() && by_id().len() == 1 {
                targets = by_id();
            }
        }
        Some(SpringInjection {
            name: name.to_owned(),
            ty: ty.display(),
            span: member.span,
            kind,
            qualifier: qualifier.or(explicit).map(str::to_owned),
            optional,
            multiple,
            targets,
        })
    }

    fn collect(&self) -> Vec<SpringInjection> {
        let candidate = &self.beans[self.owner];
        let mut result = Vec::new();
        let members = &candidate.entry.decl.members;
        let single = members
            .iter()
            .filter(|m| m.kind == MemberKind::Constructor)
            .count()
            == 1;
        for member in members {
            let injected = member
                .annotations
                .iter()
                .any(|a| matches!(a.simple_name(), "Autowired" | "Resource" | "Inject"));
            let kind = if let Some(factory) = candidate.factory {
                if !std::ptr::eq(factory, member) {
                    continue;
                }
                SpringInjectionKind::Factory
            } else if member.is_static() || member.annotation("Bean").is_some() {
                continue;
            } else {
                match member.kind {
                    MemberKind::Field if injected => {
                        result.extend(self.injection(
                            member,
                            &member.name,
                            &member.ty,
                            &member.annotations,
                            SpringInjectionKind::Field,
                        ));
                        continue;
                    }
                    MemberKind::Constructor if single || injected => SpringInjectionKind::Constructor,
                    MemberKind::Method if injected => SpringInjectionKind::Method,
                    _ => continue,
                }
            };
            for param in &member.params {
                result.extend(self.injection(member, &param.name, &param.ty, &param.annotations, kind));
            }
        }
        result
    }
}

pub(super) fn list(
    snapshot: &Snapshot,
    entries: &[&TypeEntry],
    active: &[String],
    partial: &mut bool,
) -> Vec<SpringBean> {
    let Some(path) = entries.first().and_then(|e| source_path(e)) else {
        return Vec::new();
    };
    let mut types = Visible {
        unique: HashMap::new(),
        view: View::new(snapshot, path),
    };
    for entry in entries {
        types
            .unique
            .entry(&entry.decl.name)
            .and_modify(|v| *v = None)
            .or_insert(Some(entry));
    }
    let graph = Graph { types: &types };
    let mut beans = Vec::new();
    for entry in entries {
        let Some(stereotype) = component(entry) else {
            continue;
        };
        if !profiles::applies(entry.decl.annotation("Profile"), active, partial) {
            continue;
        }
        if types.unique[entry.decl.name.as_str()].is_none() {
            *partial = true;
            continue;
        }
        beans.push(candidate(graph, entry, None, stereotype));
        for m in &entry.decl.members {
            if m.kind == MemberKind::Method
                && m.ty.name != "void"
                && let Some(a) = m.annotation("Bean")
                && profiles::applies(m.annotation("Profile"), active, partial)
            {
                beans.push(candidate(graph, entry, Some(m), a));
            }
        }
        if beans.len() >= MAX_BEANS {
            *partial = true;
            break;
        }
    }
    beans.sort_by(|a, b| a.bean.name.cmp(&b.bean.name));
    let providers = providers(graph, &beans, partial);
    let mut count = 0;
    let mut edges = Vec::new();
    for owner in 0..beans.len() {
        let mut deps = Dependencies {
            beans: &beans,
            graph,
            providers: &providers,
            owner,
        }
        .collect();
        for dep in &mut deps {
            if dep.targets.len() > MAX_TARGETS {
                dep.targets.truncate(MAX_TARGETS);
                *partial = true;
            }
        }
        count += deps.len();
        if count > MAX_INJECTIONS {
            *partial = true;
            break;
        }
        edges.push(deps);
    }
    for (bean, deps) in beans.iter_mut().zip(edges) {
        bean.bean.dependencies = deps;
    }
    beans.into_iter().map(|c| c.bean).collect()
}
