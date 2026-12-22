//! Mappings are read from indexed declarations, as for Search Everywhere.
use super::profiles;
use super::properties::sensitive;
use crate::index::source_path;
use crate::search::collect_endpoints;
use sampan_java::decl::{Annotation, Member, SourceUnit, Span};
use sampan_java::types::TypeEntry;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct SpringMark {
    method: String,
    url: String,
    line: u32,
}

/// Only source locations, never a pre-authorized request or destination.
pub(crate) fn markers(unit: &SourceUnit) -> Option<Vec<SpringMark>> {
    let mut endpoints = Vec::new();
    for ty in &unit.types {
        if ty.annotation("RestController").is_some() || ty.annotation("Controller").is_some() {
            collect_endpoints(ty, std::path::Path::new(""), &mut endpoints, 512);
        }
    }
    if endpoints.is_empty() {
        return None;
    }
    Some(
        endpoints
            .into_iter()
            .map(|e| SpringMark {
                method: e.method,
                url: e.url,
                line: e.span.line,
            })
            .collect(),
    )
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub(super) struct SpringRoute {
    pub method: String,
    pub url: String,
    handler: String,
    path: String,
    span: Span,
    inputs: Vec<SpringInput>,
    consumes: Option<String>,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
struct SpringInput {
    kind: SpringInputKind,
    name: String,
    ty: String,
    required: bool,
    default_value: Option<String>,
}

#[derive(Debug, Serialize, TS, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
enum SpringInputKind {
    Path,
    Query,
    Header,
    Body,
}

fn inputs(member: &Member) -> Vec<SpringInput> {
    member
        .params
        .iter()
        .filter_map(|param| {
            let (a, kind) = param.annotations.iter().find_map(|a| {
                let kind = match a.simple_name() {
                    "PathVariable" => SpringInputKind::Path,
                    "RequestParam" => SpringInputKind::Query,
                    "RequestHeader" => SpringInputKind::Header,
                    "RequestBody" => SpringInputKind::Body,
                    _ => return None,
                };
                Some((a, kind))
            })?;
            let name = match a.arg("name").or_else(|| a.arg("value")) {
                Some(raw) => super::literal(raw)?.to_owned(),
                None => param.name.clone(),
            };
            if name.is_empty() || name.chars().any(char::is_control) {
                return None;
            }
            let default_value = a
                .arg("defaultValue")
                .and_then(super::literal)
                .filter(|_| !sensitive(&name) && kind == SpringInputKind::Query)
                .map(str::to_owned);
            let required = a.arg("required") != Some("false")
                && a.arg("defaultValue").is_none()
                && !matches!(param.ty.name.as_str(), "Optional" | "java.util.Optional");
            Some(SpringInput {
                kind,
                name,
                ty: param.ty.display(),
                required,
                default_value,
            })
        })
        .collect()
}

fn media_type(annotations: &[Annotation]) -> Option<String> {
    let raw = annotations
        .iter()
        .find(|a| a.simple_name().ends_with("Mapping"))?
        .arg("consumes")?;
    match raw {
        "MediaType.APPLICATION_JSON_VALUE" => Some("application/json".into()),
        "MediaType.TEXT_PLAIN_VALUE" => Some("text/plain".into()),
        _ => super::literal(raw)
            .filter(|s| s.contains('/') && !s.contains('*') && !s.chars().any(char::is_control))
            .map(str::to_owned),
    }
}

pub(super) fn list(entries: &[&TypeEntry], active: &[String], partial: &mut bool) -> Vec<SpringRoute> {
    const LIMIT: usize = 5000;
    let mut routes = Vec::new();
    for entry in entries {
        let ty = &entry.decl;
        if ty.annotation("Controller").is_none() && ty.annotation("RestController").is_none() {
            continue;
        }
        if !profiles::applies(ty.annotation("Profile"), active, partial) {
            continue;
        }
        let Some(path) = source_path(entry) else { continue };
        let mut endpoints = Vec::new();
        if !collect_endpoints(ty, path, &mut endpoints, LIMIT - routes.len()) {
            *partial = true;
        }
        for endpoint in endpoints {
            let Some(member) = ty.members.iter().find(|m| m.span == endpoint.span) else {
                continue;
            };
            if !profiles::applies(member.annotation("Profile"), active, partial) {
                continue;
            }
            routes.push(SpringRoute {
                method: endpoint.method,
                url: endpoint.url,
                handler: endpoint.handler,
                path: endpoint.path,
                span: endpoint.span,
                inputs: inputs(member),
                consumes: media_type(&member.annotations).or_else(|| media_type(&ty.annotations)),
            });
        }
        if routes.len() >= LIMIT {
            *partial = true;
            break;
        }
    }
    routes.sort_by(|a, b| (&a.url, &a.method, &a.path).cmp(&(&b.url, &b.method, &b.path)));
    routes
}
