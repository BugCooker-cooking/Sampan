//! Project refactorings with a mandatory preview. Resolve a fresh target,
//! compute edits and check the result in memory both for preview and apply.
//! No project scan, AST cache or copy of the preview lives between requests.

mod delete;
mod move_type;
mod signature;

use super::changes::{Changes, Done, Edit, edited, in_order, shifted};
use super::rename::{NameKind, foreign_code, is_readable, offset_of, qualified};
use super::thing::{Thing, each_identifier, family, symbol_at};
use crate::error::{ErrorCode, HostError, Result};
use crate::files::{self, byte_offset};
use crate::nav::{Cursor, Document, Location, usage};
use crate::project::{Project, Snapshot};
use crate::search::TextMatch;
use sampan_java::decl::*;
use sampan_java::infer::Symbol;
use sampan_java::syntax::{self, children, text_of};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tree_sitter::Node;
use ts_rs::TS;

#[derive(Debug, Clone, Deserialize, Serialize, TS)]
#[ts(export)]
pub struct SignatureParameter {
    /// The original position. New parameters have no source.
    pub source: Option<usize>,
    pub ty: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct RefactorTarget {
    pub kind: NameKind,
    pub name: String,
    pub owner: String,
    pub package: String,
    pub parameters: Vec<SignatureParameter>,
    pub declaration: TextMatch,
}

#[derive(Debug, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum RevisionRequest {
    Signature { parameters: Vec<SignatureParameter> },
    Move { package: String },
    Delete,
}

#[derive(Debug, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RefactorIssue {
    Unsupported,
    Syntax,
    Uncertain,
    InUse,
    Hierarchy,
    SideEffects,
    Conflict,
    InvalidName,
    InvalidParameter,
    UsedParameter,
    MethodReference,
    Functional,
    Same,
    Inaccessible,
    Limit,
    Framework,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct RefactorFile {
    pub path: String,
    /// The path afterwards. Empty for a removed compilation unit.
    pub destination: Option<String>,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct RefactorPreview {
    pub issue: Option<RefactorIssue>,
    pub places: Vec<TextMatch>,
    pub files: Vec<RefactorFile>,
    pub token: Option<String>,
}

use RefactorIssue as Issue;
struct Blocked {
    issue: Issue,
    places: Vec<TextMatch>,
}

type Check<T> = std::result::Result<T, Blocked>;

impl From<Issue> for Blocked {
    fn from(issue: Issue) -> Self {
        Self {
            issue,
            places: Vec::new(),
        }
    }
}

impl Issue {
    fn at(self, path: &Path, text: &str, range: Range<usize>) -> Blocked {
        Blocked {
            issue: self,
            places: vec![usage(&path.to_string_lossy(), text, range)],
        }
    }
}

struct Target {
    path: Arc<Path>,
    symbol: Symbol,
    thing: Thing,
    name: String,
    offset: usize,
    text: Arc<str>,
}

impl Target {
    fn read(project: &Project, snapshot: &Snapshot, at: &Cursor) -> Result<Self> {
        let missing = || HostError::new(ErrorCode::NoName, "no editable declaration here");
        if at.library_type.is_some() {
            return Err(HostError::new(ErrorCode::InLibrary, &at.path));
        }
        let here: Arc<Path> = files::resolve(&project.root, &at.path)?.into();
        let disk = project.text_to_edit(&here, &at.text)?;
        let shown = Document::new(snapshot, &here, at.text.clone(), true);
        let (span, _) = symbol_at(&shown.analysis(), byte_offset(&at.text, at.offset)).ok_or_else(missing)?;
        let offset = offset_of(&disk, span);
        let doc = Document::new(snapshot, &here, disk, false);
        let (_, symbol) = symbol_at(&doc.analysis(), offset).ok_or_else(missing)?;
        let symbol = match symbol {
            Symbol::Member(f) if f.member().kind == MemberKind::Constructor => Symbol::Type(f.owner),
            s => s,
        };
        let name = match &symbol {
            Symbol::Type(entry) => entry.decl.simple_name(),
            Symbol::Member(found) if !found.member().flags.contains(Flags::GENERATED) => &found.member().name,
            Symbol::Local { name, .. } => name,
            _ => return Err(missing()),
        }
        .to_owned();
        let thing = Thing::of(&symbol, &here);
        let Thing::Own(path, index) = &thing else {
            return Err(HostError::new(ErrorCode::InLibrary, name));
        };
        let path = path.clone();
        let offset = *index as usize;
        files::resolve(&project.root, &path.to_string_lossy())?;
        if snapshot.index.unit(&path).is_none() || !path.symlink_metadata()?.is_file() {
            return Err(missing());
        }
        let text: Arc<str> = if path == here {
            doc.text.into()
        } else {
            crate::breakpoints::read_text(&path).ok_or_else(missing)?.into()
        };
        if text.get(offset..offset + name.len()) != Some(&name) {
            return Err(HostError::new(ErrorCode::Conflict, "the declaration changed"));
        }
        Ok(Self {
            path,
            symbol,
            thing,
            name,
            offset,
            text,
        })
    }

    fn range(&self) -> Range<usize> {
        self.offset..self.offset + self.name.len()
    }

    fn declaration<'a>(&self, root: Node<'a>) -> Check<Node<'a>> {
        let n = root
            .descendant_for_byte_range(self.offset, self.range().end)
            .ok_or(Issue::Uncertain)?;
        let parent = n.parent().ok_or(Issue::Unsupported)?;
        if n.byte_range() != self.range() || parent.child_by_field_name("name") != Some(n) {
            return Err(Issue::Unsupported.into());
        }
        Ok(parent)
    }

    fn describe(&self, snapshot: &Snapshot) -> Result<RefactorTarget> {
        let mut parameters = Vec::new();
        let (kind, owner) = match &self.symbol {
            Symbol::Type(t) => (NameKind::Type, t.decl.name.clone()),
            Symbol::Member(f) => {
                let kind = if f.member().kind == MemberKind::Method {
                    let tree = syntax::parse(&self.text);
                    if let Ok(method) = self.declaration(tree.root_node())
                        && let Some(list) = method.child_by_field_name("parameters")
                    {
                        parameters = signature::describe(list, &self.text).unwrap_or_default();
                    }
                    NameKind::Method
                } else {
                    NameKind::Field
                };
                (kind, f.owner.decl.name.clone())
            }
            Symbol::Local { .. } => (NameKind::Variable, String::new()),
            _ => return Err(HostError::new(ErrorCode::NoName, "unsupported declaration")),
        };
        let package = snapshot
            .index
            .unit(&self.path)
            .map(|u| u.package.clone())
            .unwrap_or_default();
        Ok(RefactorTarget {
            kind,
            name: self.name.clone(),
            owner,
            package,
            parameters,
            declaration: usage(&self.path.to_string_lossy(), &self.text, self.range()),
        })
    }
}

enum Plan {
    Edit(Changes),
    Remove(PathBuf, Arc<str>),
}

const MAX_PREVIEW: usize = 8 * 1024 * 1024;

impl Plan {
    fn files(&self) -> Check<Vec<RefactorFile>> {
        match self {
            Self::Remove(path, text) => Ok(vec![RefactorFile {
                path: path.to_string_lossy().into_owned(),
                destination: None,
                before: text.to_string(),
                after: String::new(),
            }]),
            Self::Edit(changes) => {
                if changes.files.is_empty() {
                    return Err(Issue::Same.into());
                }
                let mut bytes = 0;
                changes
                    .files
                    .iter()
                    .map(|(path, (before, edits))| {
                        let destination = changes.moves.get(path).unwrap_or(path);
                        let after = edited(before, edits);
                        bytes += before.len() + after.len();
                        if bytes > MAX_PREVIEW {
                            return Err(Issue::Limit.into());
                        }
                        Ok(RefactorFile {
                            path: path.to_string_lossy().into_owned(),
                            destination: Some(destination.to_string_lossy().into_owned()),
                            before: before.to_string(),
                            after,
                        })
                    })
                    .collect()
            }
        }
    }
}

fn prepare(
    project: &Project,
    snapshot: &Snapshot,
    target: &Target,
    request: &RevisionRequest,
) -> Check<Plan> {
    if target.text.len() > MAX_PREVIEW {
        return Err(Issue::Limit.into());
    }
    match request {
        RevisionRequest::Delete => delete::plan(project, snapshot, target),
        RevisionRequest::Signature { parameters } => signature::plan(project, snapshot, target, parameters),
        RevisionRequest::Move { package } => move_type::plan(project, snapshot, target, package),
    }
}

/// A preview is never authoritative input to a write. Recompute the operation
/// on current sources, check its fingerprint, then recheck the bytes on disk.
fn preview(plan: &Plan) -> Check<RefactorPreview> {
    let files = plan.files()?;
    let mut key = DefaultHasher::new();
    for file in &files {
        (&file.path, &file.destination, &file.before, &file.after).hash(&mut key);
    }
    Ok(RefactorPreview {
        issue: None,
        places: Vec::new(),
        files,
        token: Some(format!("{:016x}", key.finish())),
    })
}

impl Project {
    fn ready_for_revision(&self) -> Result<Snapshot> {
        if self.status().loading {
            return Err(HostError::new(
                ErrorCode::Loading,
                "the project is still being read",
            ));
        }
        Ok(self.snapshot())
    }

    pub fn inspect_refactor(&self, at: &Cursor) -> Result<RefactorTarget> {
        let snapshot = self.ready_for_revision()?;
        Target::read(self, &snapshot, at)?.describe(&snapshot)
    }

    pub fn preview_refactor(&self, at: &Cursor, request: RevisionRequest) -> Result<RefactorPreview> {
        let snapshot = self.ready_for_revision()?;
        let target = Target::read(self, &snapshot, at)?;
        Ok(prepare(self, &snapshot, &target, &request)
            .and_then(|plan| preview(&plan))
            .unwrap_or_else(|mut blocked| {
                blocked.places.truncate(200);
                RefactorPreview {
                    issue: Some(blocked.issue),
                    places: blocked.places,
                    files: Vec::new(),
                    token: None,
                }
            }))
    }

    pub fn apply_refactor(
        self: &Arc<Self>,
        at: &Cursor,
        request: RevisionRequest,
        token: &str,
    ) -> Result<Done> {
        let snapshot = self.ready_for_revision()?;
        let target = Target::read(self, &snapshot, at)?;
        let stale = |_| HostError::new(ErrorCode::Conflict, "preview is out of date");
        let plan = prepare(self, &snapshot, &target, &request).map_err(stale)?;
        if preview(&plan).map_err(stale)?.token.as_deref() != Some(token)
            || (!matches!(target.symbol, Symbol::Local { .. }) && self.inputs_changed(&snapshot))
        {
            return Err(HostError::new(ErrorCode::Conflict, "preview is out of date"));
        }
        match plan {
            Plan::Edit(changes) => self.perform(changes),
            Plan::Remove(path, text) => self.remove_unit(&path, &text),
        }
    }

    /// A freshly created caller may still be waiting in the watcher queue.
    /// Check just the file set when applying a project-wide refactoring,
    /// without parsing a second index or doing any extra work at startup.
    fn inputs_changed(&self, snapshot: &Snapshot) -> bool {
        let input = |path: &Path| path.extension().is_some_and(|ext| ext == "java") || is_readable(path);
        let mut expected: HashSet<_> = snapshot
            .index
            .files()
            .map(AsRef::as_ref)
            .filter(|p| input(p))
            .collect();
        for path in crate::index::find_files(&self.root) {
            if input(&path) && !expected.remove(path.as_ref()) {
                return true;
            }
        }
        !expected.is_empty()
    }

    pub fn unused_members(&self, path: Option<&str>) -> Result<Vec<Location>> {
        let only = path.map(|path| files::resolve(&self.root, path)).transpose()?;
        Ok(delete::unused(self, &self.ready_for_revision()?, only.as_deref()))
    }
}

/// Reject overlapping rewrites (for example nested calls) instead of
/// accidentally dropping an inner edit. Check each changed tree and index
/// the entire candidate set together for resolution checks.
fn trial(snapshot: &Snapshot, changes: &mut Changes) -> Check<Snapshot> {
    let mut inputs = Vec::new();
    let mut bytes = 0;
    for (path, (before, edits)) in &mut changes.files {
        let count = edits.len();
        *edits = in_order(std::mem::take(edits));
        if edits.len() != count {
            return Err(Issue::Uncertain.into());
        }
        let after = edited(before, edits);
        bytes += before.len() + after.len();
        if bytes > MAX_PREVIEW {
            return Err(Issue::Limit.into());
        }
        if snapshot.index.unit(path).is_some() {
            if syntax::parse(&after).root_node().has_error() {
                return Err(Issue::Syntax.into());
            }
            let to = changes.moves.get(path).unwrap_or(path);
            inputs.push((Arc::from(path.as_path()), Arc::from(to.as_path()), after));
        }
    }
    Ok(Snapshot {
        index: Arc::new(snapshot.index.with(inputs)),
        ..snapshot.clone()
    })
}

/// Include selectors such as Helper.calc, not just standalone names. For
/// languages without a resolver this is a reason to stop, never an edit.
fn possible_use(text: &str, name: &str) -> Option<Range<usize>> {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    text.match_indices(name).find_map(|(start, _)| {
        let end = start + name.len();
        (!text[..start].ends_with(part) && !text[end..].starts_with(part)).then_some(start..end)
    })
}

fn source(project: &Project, path: &Path) -> Check<Arc<str>> {
    let path = files::resolve(&project.root, &path.to_string_lossy()).map_err(|_| Issue::Uncertain)?;
    files::check_unlinked(&project.root, &path).map_err(|_| Issue::Uncertain)?;
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= files::MAX_TEXT)
    {
        return Err(Issue::Uncertain.into());
    }
    crate::breakpoints::read_text(&path)
        .map(Into::into)
        .ok_or(Issue::Uncertain.into())
}

fn identifier(root: Node, range: Range<usize>) -> Check<Node> {
    root.descendant_for_byte_range(range.start, range.end)
        .filter(|n| n.byte_range() == range)
        .ok_or(Issue::Uncertain.into())
}

fn pure(n: Node) -> bool {
    matches!(
        n.kind(),
        "decimal_integer_literal"
            | "hex_integer_literal"
            | "octal_integer_literal"
            | "binary_integer_literal"
            | "decimal_floating_point_literal"
            | "hex_floating_point_literal"
            | "true"
            | "false"
            | "null_literal"
            | "character_literal"
            | "string_literal"
            | "this"
    ) || matches!(n.kind(), "parenthesized_expression" | "unary_expression") && children(n).all(pure)
}
