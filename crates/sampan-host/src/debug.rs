//! Programs that are being debugged: how they are taken over, what their
//! classes have to do with the source, and what can be asked about them.

use crate::breakpoints::Version;
use crate::compile::{Goal, PartId, Problem};
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::files::byte_offset;
use crate::lines::LineMap;
use crate::nav::{Cursor, Document, Location};
use crate::project::{Project, Snapshot, View};
use crate::run::{RunInfo, RunState};
use parking_lot::Mutex;
use sampan_debug::eval::Names;
use sampan_debug::inject::{Helper, METHOD};
use sampan_debug::session::{
    self, Client, DebugStatus, FrameAt, FrameInfo, Session, Snippet, Step, ThreadInfo, Wishes,
};
use sampan_debug::show::{Children, Display, Role, Variable};
use sampan_debug::{Error, Trouble, TroubleCode};
use sampan_java::classfile::canonical;
use sampan_java::decl::{MemberKind, SourceUnit, Span};
use sampan_java::infer::Symbol;
use sampan_java::places;
use sampan_java::syntax;
use sampan_java::types::{Graph, Origin, Types};
use serde::Serialize;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};
use ts_rs::TS;

/// How long a JVM may take until it asks for its debugger.
const CONNECTING: Duration = Duration::from_secs(60);
/// How long to wait for a program on another computer.
const REMOTE: Duration = Duration::from_secs(8);
/// Next to the code there is only room for short values.
const MAX_INLINE: usize = 80;
/// Fields whose values are shown next to the code at one stop.
const MAX_FIELDS: usize = 12;

/// Libraries and mechanisms that stand between two methods of a project.
const SKIPPED: &[&str] = &[
    "java.*",
    "javax.*",
    "jdk.*",
    "sun.*",
    "com.sun.*",
    "org.springframework.aop.*",
    "org.springframework.cglib.*",
    "org.springframework.transaction.*",
    "org.aopalliance.*",
    "org.apache.ibatis.*",
    "net.bytebuddy.*",
    "org.hibernate.*",
    "javassist.*",
    "org.junit.*",
    "org.mockito.*",
];

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DebugState {
    pub run: u32,
    pub project: u32,
    pub status: DebugStatus,
    /// Classes of which the program has an older version than the project.
    pub outdated: u32,
}

/// One call on the stack of a thread.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Frame {
    pub index: u32,
    /// `<init>` for constructors. For a lambda, the method it is written in.
    pub method: String,
    /// `Order.Item`
    pub class_name: String,
    pub package: String,
    /// In the file as it is now, counted from 0.
    pub line: Option<u32>,
    /// Code of the project.
    pub own: bool,
    pub lambda: bool,
    /// Made by a compiler or a framework.
    pub synthetic: bool,
    /// The code was replaced while it was running.
    pub obsolete: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Frames {
    pub frames: Vec<Frame>,
    pub total: u32,
}

/// The value of something in the code.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeValue {
    pub span: Span,
    pub expression: String,
    pub value: Variable,
}

/// A value to show next to a line of code.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InlineValue {
    pub line: u32,
    pub name: String,
    pub text: String,
}

/// What has come out of replacing code while the program runs.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Swap {
    /// How many classes were replaced.
    pub classes: u32,
    pub refusal: Option<SwapRefusal>,
}

/// What the JVM does not let anyone change while a program runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SwapRefusal {
    Methods,
    Fields,
    Hierarchy,
    Modifiers,
    Other,
}

impl From<Error> for HostError {
    fn from(e: Error) -> Self {
        let trouble = e.into_trouble();
        let code = match trouble.code {
            TroubleCode::Gone | TroubleCode::Ended => ErrorCode::Gone,
            _ => ErrorCode::Invalid,
        };
        let message = match trouble.what.as_str() {
            "" => format!("the debugger cannot do this: {:?}", trouble.code),
            what => what.to_owned(),
        };
        HostError::new(code, message)
    }
}

// ---- all programs ----------------------------------------------------------------------

/// The programs that are being debugged, by the number of their run.
#[derive(Default)]
pub struct Debugger {
    programs: Mutex<BTreeMap<u32, Arc<Program>>>,
}

impl Debugger {
    pub fn get(&self, run: u32) -> Result<Arc<Program>> {
        let gone = || HostError::new(ErrorCode::Gone, "the program is not being debugged");
        self.programs.lock().get(&run).cloned().ok_or_else(gone)
    }

    fn of(&self, project: u32) -> Vec<Arc<Program>> {
        let programs = self.programs.lock();
        programs
            .values()
            .filter(|p| p.project_id == project)
            .cloned()
            .collect()
    }

    pub fn is_active(&self, project: u32) -> bool {
        self.programs.lock().values().any(|p| p.project_id == project)
    }

    /// Lets a program run on without a debugger. A program that is stopped
    /// would not even react when it is asked to end.
    pub fn release(&self, run: u32) {
        let program = self.programs.lock().get(&run).cloned();
        if let Some(session) = program.as_ref().and_then(|p| p.session.get()) {
            session.detach();
        }
    }

    pub fn release_all(&self, project: Option<u32>) {
        let runs: Vec<u32> = {
            let programs = self.programs.lock();
            let wanted = |p: &Program| project.is_none_or(|id| p.project_id == id);
            programs
                .iter()
                .filter(|(_, p)| wanted(p))
                .map(|(run, _)| *run)
                .collect()
        };
        for run in runs {
            self.release(run);
        }
    }

    pub fn forget(&self, run: u32) {
        self.programs.lock().remove(&run);
    }

    pub fn breakpoints_changed(&self, project: &Project) {
        for program in self.of(project.id) {
            program.wish(project);
        }
    }

    /// A file is about to differ from what the programs were made of.
    pub fn text_changed(&self, project: u32, path: &Path, before: &Arc<str>) {
        for program in self.of(project) {
            let mut sources = program.sources.lock();
            sources
                .entry(path.to_path_buf())
                .or_insert_with(|| before.clone());
        }
    }

    pub fn built(&self, project: u32, replaced: &[(String, PathBuf)]) {
        for program in self.of(project) {
            let from = program.swapped.load(Ordering::Relaxed).min(replaced.len());
            let names: BTreeSet<_> = replaced[from..].iter().map(|(name, _)| name).collect();
            let count = names.len() as u32;
            if program.outdated.swap(count, Ordering::Relaxed) != count {
                let _ = program.news.send(());
            }
        }
    }
}

// ---- one program ---------------------------------------------------------------------------

/// A program and what is known about the code it was made of.
pub struct Program {
    run: u32,
    project: Weak<Project>,
    project_id: u32,
    /// What it was started from. Unknown for programs started elsewhere.
    part: Option<PartId>,
    session: OnceLock<Arc<Session>>,
    /// Files as the program knows them, if they have changed since.
    sources: Mutex<HashMap<PathBuf, Arc<str>>>,
    /// How much of the builder's list of replaced classes it has.
    swapped: AtomicUsize,
    outdated: AtomicU32,
    /// Held while the JVM is told about breakpoints, so that the last word is
    /// about the newest ones.
    wishing: Mutex<()>,
    news: Sender<()>,
}

/// Where the source of a class is.
enum Home {
    Project(PathBuf),
    Library { archive: PathBuf, name: String },
}

/// `com.acme.Order` for `com.acme.Order$Item$1`.
pub(crate) fn outermost(class: &str) -> &str {
    let start = class.rfind('.').map_or(0, |dot| dot + 1);
    match class[start..].char_indices().skip(1).find(|(_, c)| *c == '$') {
        Some((end, _)) => &class[..start + end],
        None => class,
    }
}

/// The method a lambda is written in, from `lambda$pay$0`.
fn method_of_lambda(name: &str) -> &str {
    match name.strip_prefix("lambda$").and_then(|n| n.rsplit_once('$')) {
        Some(("new", _)) => "<init>",
        Some(("static", _)) => "<clinit>",
        Some((method, _)) => method,
        None => name,
    }
}

impl Program {
    fn project(&self) -> Result<Arc<Project>> {
        let gone = || HostError::new(ErrorCode::Gone, "the project was closed");
        self.project.upgrade().ok_or_else(gone)
    }

    fn session(&self) -> Result<&Arc<Session>> {
        let early = || HostError::new(ErrorCode::Gone, "the program is not connected yet");
        self.session.get().ok_or_else(early)
    }

    pub fn state(&self) -> Result<DebugState> {
        Ok(DebugState {
            run: self.run,
            project: self.project_id,
            status: self.session()?.status(),
            outdated: self.outdated.load(Ordering::Relaxed),
        })
    }

    fn home(&self, snapshot: &Snapshot, class: &str) -> Option<Home> {
        let view = View {
            snapshot,
            module: self.part.map(|(module, _)| module),
            unsaved: HashMap::new(),
        };
        let name = outermost(class);
        match view.find(name)?.origin {
            Origin::Source { path, .. } => Some(Home::Project(path.to_path_buf())),
            Origin::Library { archive } => Some(Home::Library {
                archive: archive.to_path_buf(),
                name: name.to_owned(),
            }),
        }
    }

    /// The text of a file as the program knows it.
    fn source(&self, path: &Path) -> Option<Arc<str>> {
        let changed = self.sources.lock().get(path).cloned();
        changed.or_else(|| self.project().ok()?.noted_text(path))
    }

    /// Leads from lines of the program to lines of the file as it is now, or
    /// back. `None` if they are the same.
    fn lines(&self, project: &Project, path: &Path, back: bool) -> Option<LineMap> {
        let old = self.sources.lock().get(path).cloned()?;
        let now = project.noted_text(path)?;
        Some(if back {
            LineMap::new(&now, &old)
        } else {
            LineMap::new(&old, &now)
        })
    }

    // ---- breakpoints -------------------------------------------------------------------

    fn wish(&self, project: &Project) {
        if let Some(session) = self.session.get() {
            let _newest_last = self.wishing.lock();
            // If this fails, the program has ended.
            let _ = session.wish(self.wishes(project));
        }
    }

    fn wishes(&self, project: &Project) -> Wishes {
        type File<'b> = (&'b str, Option<&'b str>);
        let debug = project.debug_settings();
        let mut files: HashMap<File, Option<(Version, Option<LineMap>)>> = HashMap::new();
        let mut breakpoints = Vec::new();
        for b in debug.breakpoints.iter().filter(|b| b.enabled) {
            let file = (b.path.as_str(), b.library_type.as_deref());
            let known = files
                .entry(file)
                .or_insert_with(|| self.version(project, Path::new(file.0), file.1));
            let Some((version, map)) = known else { continue };
            // What was written since then is not in the program.
            let line = match map {
                Some(map) => map.edited(b.line),
                None => Some(b.line),
            };
            if let Some(place) = line.and_then(|line| version.place(b.kind, b.scope, line)) {
                breakpoints.push(session::Breakpoint {
                    id: b.id,
                    place,
                    condition: b.condition.clone(),
                    log: b.log.clone(),
                    halt: b.halt,
                    from_hit: b.from_hit,
                });
            }
        }
        Wishes {
            breakpoints,
            exceptions: debug.exceptions,
            muted: debug.muted,
        }
    }

    /// A file as the program knows it, and how to get there from today's lines.
    fn version(
        &self,
        project: &Project,
        path: &Path,
        library_type: Option<&str>,
    ) -> Option<(Version, Option<LineMap>)> {
        match library_type {
            Some(name) => {
                let source = project.library_text(path, name);
                source.is_source.then(|| (Version::new(source.text), None))
            }
            None => Some((Version::new(self.source(path)?), self.lines(project, path, true))),
        }
    }

    // ---- going on ------------------------------------------------------------------------

    pub fn resume(&self) -> Result<()> {
        Ok(self.session()?.resume()?)
    }

    pub fn pause(&self) -> Result<()> {
        Ok(self.session()?.pause()?)
    }

    pub fn step(&self, thread: u64, step: Step) -> Result<()> {
        Ok(self.session()?.step(thread, step)?)
    }

    pub fn pop_frame(&self, at: FrameAt) -> Result<()> {
        Ok(self.session()?.pop_frame(at)?)
    }

    /// Runs until a line is reached, or the next one with code.
    pub fn run_to(&self, path: &Path, library_type: Option<&str>, line: u32) -> Result<()> {
        let project = self.project()?;
        let no_code = || HostError::new(ErrorCode::NoCode, "there is no code in this line");
        let (version, map) = self.version(&project, path, library_type).ok_or_else(no_code)?;
        let line = map
            .map_or(Some(line), |map| map.edited(line))
            .ok_or_else(no_code)?;
        let place = version.next_code(line).ok_or_else(no_code)?;
        Ok(self.session()?.run_to(place)?)
    }

    // ---- looking around --------------------------------------------------------------------

    pub fn threads(&self) -> Result<Vec<ThreadInfo>> {
        Ok(self.session()?.threads()?)
    }

    pub fn frames(&self, stop: Option<u32>, thread: u64, from: u32, count: u32) -> Result<Frames> {
        let (list, total) = self.session()?.frames_at(stop, thread, from, count)?;
        let project = self.project()?;
        let snapshot = project.snapshot();
        let mut maps: HashMap<PathBuf, Option<LineMap>> = HashMap::new();
        let frames = list.into_iter().zip(from..).map(|(f, index)| {
            let own = self.outside(&f.class).is_none();
            let mut line = f.line.map(|l| l.saturating_sub(1));
            if own && let Some(Home::Project(path)) = self.home(&snapshot, &f.class) {
                let map = maps
                    .entry(path.clone())
                    .or_insert_with(|| self.lines(&project, &path, false));
                line = line.map(|l| map.as_ref().map_or(l, |map| map.nearest(l)));
            }
            let (package, class) = f.class.rsplit_once('.').unwrap_or(("", &f.class));
            Frame {
                index,
                method: method_of_lambda(&f.method).to_owned(),
                class_name: if f.synthetic {
                    class.to_owned()
                } else {
                    class.replace('$', ".")
                },
                package: package.to_owned(),
                line,
                own,
                lambda: f.lambda,
                synthetic: f.synthetic,
                obsolete: f.obsolete,
            }
        });
        Ok(Frames {
            frames: frames.collect(),
            total,
        })
    }

    /// Where the code of a frame can be read.
    pub fn locate(&self, stop: Option<u32>, thread: u64, frame: u32) -> Result<Option<Location>> {
        let (frames, _) = self.session()?.frames_at(stop, thread, frame, 1)?;
        let Some(info) = frames.first() else {
            return Ok(None);
        };
        let project = self.project()?;
        Ok(self.location(&project, info))
    }

    fn location(&self, project: &Project, info: &FrameInfo) -> Option<Location> {
        let line = info.line.map(|l| l.saturating_sub(1));
        let at = |path: &Path, library_type: Option<String>, line: u32| Location {
            path: path.to_string_lossy().into_owned(),
            library_type,
            span: Span {
                line,
                ..Span::default()
            },
            title: method_of_lambda(&info.method).to_owned(),
            container: canonical(&info.class.replace('.', "/")),
        };
        match self.home(&project.snapshot(), &info.class)? {
            Home::Project(path) => {
                let map = self.lines(project, &path, false);
                let line = line.map(|l| map.map_or(l, |map| map.nearest(l)));
                Some(at(&path, None, line.unwrap_or(0)))
            }
            Home::Library { archive, name } => {
                let source = project.library_text(&archive, &name);
                if source.is_source {
                    return Some(at(&archive, Some(source.name), line.unwrap_or(0)));
                }
                // Without source there is at least the declaration. Classes
                // inside of others have a text of their own.
                let nested = canonical(&info.class.replace('.', "/"));
                let known = project.library_text(&archive, &nested);
                let source = if known.text.is_empty() { source } else { known };
                let unit = syntax::read(&source.text);
                let simple = source.name.rsplit('.').next().unwrap_or_default();
                let method = match method_of_lambda(&info.method) {
                    "<init>" => simple,
                    method => method,
                };
                let members = unit.types.iter().flat_map(|t| &t.members);
                let declared = members
                    .filter(|m| m.kind.is_callable())
                    .find(|m| m.name == method);
                let line = declared.map_or(0, |m| m.span.line);
                Some(at(&archive, Some(source.name), line))
            }
        }
    }

    pub fn variables(&self, at: FrameAt) -> Result<Vec<Variable>> {
        Ok(self.session()?.variables(at)?)
    }

    pub fn children(&self, at: FrameAt, of: Children) -> Result<Vec<Variable>> {
        Ok(self.session()?.children(at, of)?)
    }

    pub fn full_text(&self, at: FrameAt, object: u64) -> Result<String> {
        Ok(self.session()?.full_text(at, object)?)
    }

    /// The value of an expression, or why there is none.
    pub fn evaluate(&self, at: FrameAt, text: &str) -> Result<Variable> {
        match self.session()?.evaluate(at, text).map_err(Error::into_trouble) {
            Ok(value) => Ok(value),
            Err(t) if matches!(t.code, TroubleCode::Gone | TroubleCode::Ended) => {
                Err(Error::Trouble(t).into())
            }
            Err(t) => Ok(Display::failed("", Role::Result, t)),
        }
    }

    pub fn assign(
        &self,
        at: FrameAt,
        inside: Option<Children>,
        name: &str,
        text: &str,
    ) -> Result<Option<Trouble>> {
        let done = self.session()?.assign(at, inside, name, text);
        Ok(done.map_err(Error::into_trouble).err())
    }

    /// The file and line of a frame, if it is code of the project.
    fn own_place(&self, at: FrameAt) -> Result<Option<(PathBuf, u32)>> {
        let found = self.locate(Some(at.stop), at.thread, at.frame)?;
        Ok(found
            .filter(|l| l.library_type.is_none())
            .map(|l| (PathBuf::from(l.path), l.span.line)))
    }

    /// The value of what the pointer is on.
    pub fn hover(&self, at: FrameAt, cursor: &Cursor) -> Result<Option<CodeValue>> {
        let Some((path, line)) = self.own_place(at)? else {
            return Ok(None);
        };
        // The same name means something else in other files.
        if cursor.library_type.is_some() || path != Path::new(&cursor.path) {
            return Ok(None);
        }
        let project = self.project()?;
        let snapshot = project.snapshot();
        let document = Document::new(&snapshot, &path, cursor.text.clone(), true);
        let offset = byte_offset(&cursor.text, cursor.offset);
        let Some(range) = places::expression_at(&document.text, &document.tree, offset) else {
            return Ok(None);
        };
        let root = document.tree.root_node();
        let first = root.descendant_for_byte_range(range.start, range.start);
        let analysis = document.analysis();
        let is_here = match first.and_then(|n| analysis.symbol(n)) {
            Some(Symbol::Local { span, .. }) => {
                places::can_be_alive(&document.tree, span.offset as usize, line)
            }
            Some(Symbol::Type(_)) => {
                range.start + 1 < range.end && document.text[range.clone()].contains('.')
            }
            Some(Symbol::Package(_)) => false,
            _ => true,
        };
        if !is_here {
            return Ok(None);
        }
        let expression = document.text[range.clone()].to_owned();
        let value = self.evaluate(at, &expression)?;
        let unknown = |t: &Trouble| matches!(t.code, TroubleCode::UnknownName | TroubleCode::UnknownType);
        if value.trouble.as_ref().is_some_and(unknown) {
            return Ok(None);
        }
        let node = root.descendant_for_byte_range(range.start, range.end);
        let span = node
            .map(|n| syntax::span_of(n, &document.text))
            .unwrap_or_default();
        Ok(Some(CodeValue {
            span,
            expression,
            value,
        }))
    }

    /// The values of variables next to the lines that use them, down to the
    /// line where the program is.
    pub fn inline_values(&self, at: FrameAt) -> Result<Vec<InlineValue>> {
        let Some((path, line)) = self.own_place(at)? else {
            return Ok(Vec::new());
        };
        let project = self.project()?;
        let snapshot = project.snapshot();
        let Some(text) = project.noted_text(&path) else {
            return Ok(Vec::new());
        };
        let variables = self.variables(at)?;
        let document = Document::new(&snapshot, &path, text.to_string(), false);
        let analysis = document.analysis();
        let mut fields: HashMap<&str, Option<String>> = HashMap::new();
        let mut out = Vec::new();
        for node in places::used_variables(&document.text, &document.tree, line) {
            let name = syntax::text_of(node, &document.text);
            let text = match analysis.symbol(node) {
                Some(Symbol::Local { .. }) => variables
                    .iter()
                    .find(|v| v.name == name && matches!(v.role, Role::Parameter | Role::Local))
                    .map(|v| v.clone().brief()),
                Some(Symbol::Member(f)) if f.member().kind == MemberKind::Field => {
                    if !fields.contains_key(name) && fields.len() < MAX_FIELDS {
                        let value = self.evaluate(at, name)?;
                        fields.insert(name, value.trouble.is_none().then(|| value.brief()));
                    }
                    fields.get(name).cloned().flatten()
                }
                _ => None,
            };
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                let mut short: String = text.chars().take(MAX_INLINE).collect();
                if short.len() < text.len() {
                    short.push('…');
                }
                out.push(InlineValue {
                    line: node.start_position().row as u32,
                    name: name.to_owned(),
                    text: short,
                });
            }
        }
        Ok(out)
    }
}

// ---- what the session asks --------------------------------------------------------------------

impl Client for Program {
    fn names(&self, class: &str) -> Box<dyn Names> {
        Box::new(Meaning {
            project: self.project.upgrade(),
            home: self
                .project
                .upgrade()
                .and_then(|p| self.home(&p.snapshot(), class)),
            class: class.to_owned(),
            source: OnceCell::new(),
        })
    }

    fn outside(&self, class: &str) -> Option<String> {
        let Some(project) = self.project.upgrade() else {
            return Some(class.to_owned());
        };
        let index = project.snapshot().index;
        let is_own = |class: &str| !index.named(outermost(class)).is_empty();
        // What frameworks and the JVM make of a class: proxies and lambdas.
        if let Some((host, _)) = class.split_once("$$") {
            if is_own(host) {
                return Some(format!("{host}$$*"));
            }
        } else if is_own(class) {
            return None;
        }
        let dots = class.match_indices('.').map(|(i, _)| i);
        let mut packages = dots.map(|end| &class[..end]);
        Some(match packages.find(|p| !index.has_package(p)) {
            Some(package) => format!("{package}.*"),
            None => class.to_owned(),
        })
    }

    fn skipped(&self) -> Vec<String> {
        let Some(project) = self.project.upgrade() else {
            return Vec::new();
        };
        let index = project.snapshot().index;
        let mut out: Vec<String> = SKIPPED.iter().map(|p| (*p).to_owned()).collect();
        // Someone has to write these libraries, too.
        out.retain(|p| !index.has_package(p.trim_end_matches(".*")));
        out
    }

    fn compile(&self, snippet: &Snippet) -> sampan_debug::Result<Vec<u8>> {
        let unsupported = || Error::trouble(TroubleCode::Unsupported, "");
        let project = self.project.upgrade().ok_or(Error::Closed)?;
        let snapshot = project.snapshot();
        let Some(Home::Project(path)) = self.home(&snapshot, &snippet.class) else {
            return Err(unsupported());
        };
        let (Some(text), Some(line)) = (self.source(&path), snippet.line) else {
            return Err(unsupported());
        };
        let part = project.part_of(&path).map_err(|_| unsupported())?;
        let jdk = snapshot.jdk.as_ref().ok_or_else(unsupported)?;
        let compiler = project.builder.lock().apart(&snapshot.reactor, part, jdk);
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();

        let name = canonical(&snippet.class.replace('.', "/"));
        // Anonymous and local classes have no name that could be looked for.
        let is_named = !name
            .split('.')
            .any(|part| part.starts_with(|c: char| c.is_ascii_digit()));
        let params: Vec<String> = snippet.locals.iter().map(|(n, ty)| format!("{ty} {n}")).collect();
        let tree = syntax::parse(&text);
        let mut first_problem = None;
        for body in bodies(&snippet.text) {
            let code = places::add_method(&text, &tree, line - 1, is_named.then_some(&name), |around| {
                let modifier = match (snippet.is_static, around.in_interface) {
                    (true, _) => "static ",
                    (false, true) => "default ",
                    (false, false) => "",
                };
                format!(
                    "{modifier}{} Object {METHOD}({}) throws Throwable {{ {body} }}",
                    around.type_params,
                    params.join(", ")
                )
            })
            .ok_or_else(unsupported)?;
            let compiled = compiler
                .compile(&file_name, &code, &snippet.class, project.language())
                .map_err(|e| Error::Io(e.message))?;
            match compiled {
                Ok(class_file) => return Ok(class_file),
                Err(problems) => {
                    first_problem.get_or_insert_with(|| complaint(&code, problems));
                }
            }
        }
        Err(Error::trouble(
            TroubleCode::Compiler,
            first_problem.unwrap_or_default(),
        ))
    }

    fn compile_helper(&self, helper: &Helper, class: &str) -> sampan_debug::Result<Vec<u8>> {
        let unsupported = || Error::trouble(TroubleCode::Unsupported, "");
        let project = self.project.upgrade().ok_or(Error::Closed)?;
        let snapshot = project.snapshot();
        let Some(Home::Project(path)) = self.home(&snapshot, class) else {
            return Err(unsupported());
        };
        let part = project.part_of(&path).map_err(|_| unsupported())?;
        let jdk = snapshot.jdk.as_ref().ok_or_else(unsupported)?;
        let compiler = project.builder.lock().apart(&snapshot.reactor, part, jdk);
        let simple = helper.name.rsplit('.').next().unwrap_or_default();
        let compiled = compiler
            .compile(
                &format!("{simple}.java"),
                &helper.source,
                &helper.name,
                project.language(),
            )
            .map_err(|e| Error::Io(e.message))?;
        compiled
            .map_err(|problems| Error::trouble(TroubleCode::Compiler, complaint(&helper.source, problems)))
    }

    fn log(&self, breakpoint: u32, text: std::result::Result<String, Trouble>) {
        let Some(project) = self.project.upgrade() else {
            return;
        };
        let breakpoints = project.debug_settings().breakpoints;
        let place = breakpoints.iter().find(|b| b.id == breakpoint).map(|b| {
            let path = b.library_type.as_deref().unwrap_or(&b.path).replace('.', "/");
            let name = path.trim_end_matches("/java").rsplit(['/', '\\']).next();
            format!("{}:{}", name.unwrap_or_default(), b.line + 1)
        });
        let place = place.unwrap_or_default();
        let text = match text {
            Ok(text) => format!("\u{1b}[36m{place}\u{1b}[0m {text}\n"),
            Err(t) => {
                let sorry = match project.language() {
                    "zh" => "无法计算表达式",
                    _ => "the expression has no value",
                };
                format!(
                    "\u{1b}[36m{place}\u{1b}[0m \u{1b}[31m{sorry}: {}\u{1b}[0m\n",
                    t.what
                )
            }
        };
        project.shared.runs.logpoint(self.run, &project.shared, text);
    }

    fn changed(&self) {
        let _ = self.news.send(());
    }
}

/// The ways to make the body of a method from what the user has typed, best
/// first. Only the compiler knows whether a method returns something.
fn bodies(text: &str) -> Vec<String> {
    let text = text.trim().trim_end_matches(';').trim_end();
    let inside = |code: String| syntax::parse(&format!("class X {{ Object x() {{ {code} }} }}"));
    let tree = inside(format!("return ({text}\n);"));
    if !tree.root_node().has_error() {
        // `;` in the next line, in case the text ends with a comment.
        let as_value = format!("return {text}\n;");
        let start = "class X { Object x() { return (".len();
        let expression = tree
            .root_node()
            .descendant_for_byte_range(start, start + text.len());
        let can_stand_alone = expression.is_some_and(|e| {
            matches!(
                e.kind(),
                "method_invocation"
                    | "assignment_expression"
                    | "update_expression"
                    | "object_creation_expression"
            )
        });
        let as_statement = can_stand_alone.then(|| format!("{text}\n; return null;"));
        return std::iter::once(as_value).chain(as_statement).collect();
    }
    let statements = format!("{text}\n;");
    let tree = inside(statements.clone());
    let root = tree.root_node();
    let end = "class X { Object x() { ".len() + text.len();
    let mut last = root.descendant_for_byte_range(end - 1, end);
    while let Some(node) = last.filter(|n| n.parent().is_some_and(|p| p.kind() != "block")) {
        last = node.parent();
    }
    if last.is_some_and(|n| matches!(n.kind(), "return_statement" | "throw_statement")) {
        return vec![statements];
    }
    vec![format!("{statements} return null;")]
}

/// What the compiler says about the code that was added, which begins in the
/// line with the method. Other messages are about the rest of the file.
fn complaint(code: &str, problems: Vec<Problem>) -> String {
    let start = code.lines().position(|l| l.contains(METHOD)).unwrap_or(0) as u32;
    let is_new = |p: &&Problem| p.span.line >= start;
    let about = problems.iter().find(is_new).or(problems.first());
    about.map(|p| p.message.clone()).unwrap_or_default()
}

/// What names mean in the source of a class.
struct Meaning {
    project: Option<Arc<Project>>,
    home: Option<Home>,
    class: String,
    /// Only read if there is a name to look up.
    source: OnceCell<Option<(Snapshot, PathBuf, Arc<SourceUnit>)>>,
}

impl Meaning {
    fn source(&self) -> Option<&(Snapshot, PathBuf, Arc<SourceUnit>)> {
        let read = || {
            let project = self.project.as_ref()?;
            let snapshot = project.snapshot();
            let (path, unit) = match self.home.as_ref()? {
                Home::Project(path) => (path.clone(), snapshot.index.unit(path)?.clone()),
                Home::Library { archive, name } => {
                    let text = project.library_text(archive, name).text;
                    (archive.clone(), Arc::new(syntax::read(&text)))
                }
            };
            Some((snapshot, path, unit))
        };
        self.source.get_or_init(read).as_ref()
    }
}

impl Names for Meaning {
    fn types(&self, name: &str) -> Vec<String> {
        let Some((snapshot, path, unit)) = self.source() else {
            return Vec::new();
        };
        let view = View::new(snapshot, path);
        let graph = Graph { types: &view };
        let enclosing = canonical(&self.class.replace('.', "/"));
        let found = graph.resolve_name(name, unit, &enclosing);
        found.map(|t| t.decl.name.clone()).into_iter().collect()
    }

    fn static_imports(&self, member: &str) -> Vec<String> {
        let Some((_, _, unit)) = self.source() else {
            return Vec::new();
        };
        let imports = unit.imports.iter().filter(|i| i.is_static);
        imports
            .filter_map(|i| match i.path.rsplit_once('.') {
                _ if i.wildcard => Some(i.path.clone()),
                Some((class, name)) if name == member => Some(class.to_owned()),
                _ => None,
            })
            .collect()
    }
}

// ---- getting hold of programs --------------------------------------------------------------------

impl Project {
    /// Prepares for a program that will be taken over soon. From now on,
    /// changes to files are changes to what it was made of.
    fn expect_program(self: &Arc<Self>, run: u32, part: Option<PartId>) -> (Arc<Program>, Receiver<()>) {
        let (news, changes) = channel();
        let program = Arc::new(Program {
            run,
            project: Arc::downgrade(self),
            project_id: self.id,
            part,
            session: OnceLock::new(),
            sources: Mutex::default(),
            swapped: AtomicUsize::new(self.builder.lock().replaced().len()),
            outdated: AtomicU32::new(0),
            wishing: Mutex::new(()),
            news,
        });
        self.shared.debugger.programs.lock().insert(run, program.clone());
        (program, changes)
    }

    /// Waits for a JVM that will connect to this listener.
    pub(crate) fn await_program(self: &Arc<Self>, run: u32, part: Option<PartId>, listener: TcpListener) {
        let (program, changes) = self.expect_program(run, part);
        let project = self.clone();
        std::thread::spawn(move || {
            let shared = project.shared.clone();
            let connected = accept(&listener, || shared.runs.is_over(run));
            let result = match connected {
                Ok(Some(stream)) => program.take_over(&project, stream, changes),
                Ok(None) => return shared.debugger.forget(run),
                Err(e) => Err(e.into()),
            };
            if let Err(e) = result {
                shared.debugger.forget(run);
                let text = format!("\u{1b}[31m{}\u{1b}[0m\n", HostError::from(e).message);
                shared.runs.print(run, &shared, text);
            }
        });
    }

    /// Debugs a program that runs already, perhaps on another computer.
    pub fn attach(self: &Arc<Self>, address: &str) -> Result<RunInfo> {
        self.attach_with(address, None)
    }

    /// Attaches the debugger for a configuration, given by its id and name.
    pub(crate) fn attach_with(
        self: &Arc<Self>,
        address: &str,
        config: Option<(String, String)>,
    ) -> Result<RunInfo> {
        let address = address.trim();
        let full = match address.rsplit_once(':') {
            Some(("", port)) => format!("localhost:{port}"),
            Some(_) => address.to_owned(),
            None => format!("localhost:{address}"),
        };
        let targets: Vec<_> = full.to_socket_addrs()?.collect();
        let mut failure = HostError::not_found(&full);
        let mut stream = None;
        for target in targets {
            match TcpStream::connect_timeout(&target, REMOTE) {
                Ok(connected) => {
                    stream = Some(connected);
                    break;
                }
                Err(e) => failure = HostError::new(ErrorCode::Io, format!("{target}: {e}")),
            }
        }
        let stream = stream.ok_or(failure)?;
        self.change_debug(|d| d.remote = address.to_owned())?;

        let shared = &self.shared;
        let (config, title) = match config {
            Some((id, name)) => (Some(id), name),
            None => (None, full.clone()),
        };
        let info = shared.runs.start(
            self.id,
            title,
            String::new(),
            RunState::Running,
            true,
            None,
            config,
        );
        shared.sink.send(Event::RunChanged { run: info.clone() });
        let (program, changes) = self.expect_program(info.id, None);
        if let Err(e) = program.take_over(self, stream, changes) {
            shared.debugger.forget(info.id);
            shared
                .runs
                .change(info.id, shared, |r| r.info.state = RunState::Exited);
            shared.runs.forget(info.id);
            return Err(e.into());
        }
        let text = match self.language() {
            "zh" => format!("已连接到 {full}。程序的输出在它自己的控制台里。\n"),
            _ => format!("Connected to {full}. The output of the program is where it was started.\n"),
        };
        shared.runs.print(info.id, shared, text);
        Ok(info)
    }

    /// Brings the project up to date and replaces what has changed in a
    /// program, without starting it again.
    pub fn swap(&self, run: u32) -> Result<Swap> {
        let program = self.shared.debugger.get(run)?;
        let session = program.session()?.clone();
        if !self
            .build(program.part.map_or(Goal::Main, |p| Goal::Parts(vec![p])))?
            .ok
        {
            return Err(HostError::new(ErrorCode::BuildFailed, "the build failed"));
        }
        let (end, files) = {
            let builder = self.builder.lock();
            let all = builder.replaced();
            let from = program.swapped.load(Ordering::Relaxed).min(all.len());
            // The last version of each class counts.
            let files: BTreeMap<String, PathBuf> = all[from..].iter().cloned().collect();
            (all.len(), files)
        };
        let classes = files
            .into_iter()
            .map(|(name, file)| Ok((name, std::fs::read(file)?)))
            .collect::<Result<Vec<_>>>()?;
        let mut swap = Swap {
            classes: 0,
            refusal: None,
        };
        match session.replace(&classes) {
            Ok(count) => swap.classes = count as u32,
            Err(Error::Refused(code)) => {
                swap.refusal = Some(match code {
                    63 | 67 => SwapRefusal::Methods,
                    64 => SwapRefusal::Fields,
                    66 => SwapRefusal::Hierarchy,
                    70 | 71 => SwapRefusal::Modifiers,
                    _ => SwapRefusal::Other,
                });
                return Ok(swap);
            }
            Err(e) => return Err(e.into()),
        }
        program.swapped.store(end, Ordering::Relaxed);
        program.outdated.store(0, Ordering::Relaxed);
        // The program is now made of the files as they are.
        program.sources.lock().clear();
        program.wish(self);
        Ok(swap)
    }
}

/// Waits for a connection, unless `over` says that nobody will come.
pub(crate) fn accept(listener: &TcpListener, over: impl Fn() -> bool) -> std::io::Result<Option<TcpStream>> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + CONNECTING;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                return Ok(Some(stream));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        if over() {
            return Ok(None);
        }
        if Instant::now() > deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Program {
    fn take_over(
        self: &Arc<Self>,
        project: &Arc<Project>,
        stream: TcpStream,
        changes: Receiver<()>,
    ) -> sampan_debug::Result<()> {
        let session = {
            let _nobody_else = self.wishing.lock();
            let session = Session::start(stream, self.clone(), self.wishes(project))?;
            let _ = self.session.set(session.clone());
            session
        };
        // Breakpoints may have changed while nobody could be told.
        self.wish(project);
        let (program, shared) = (self.clone(), project.shared.clone());
        std::thread::spawn(move || {
            while changes.recv().is_ok() {
                while changes.try_recv().is_ok() {}
                let status = session.status();
                let ended = status.ended;
                if ended {
                    shared.debugger.forget(program.run);
                    shared.runs.disconnected(program.run, &shared);
                }
                shared.sink.send(Event::Debug {
                    state: Box::new(DebugState {
                        run: program.run,
                        project: program.project_id,
                        status,
                        outdated: program.outdated.load(Ordering::Relaxed),
                    }),
                });
                if ended {
                    break;
                }
            }
        });
        Ok(())
    }
}

/// The argument that makes a JVM connect to a listener and wait for orders.
pub fn agent(listener: &TcpListener) -> Result<String> {
    let port = listener.local_addr()?.port();
    Ok(format!(
        "-agentlib:jdwp=transport=dt_socket,server=n,suspend=y,address=127.0.0.1:{port}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_classes_and_lambdas() {
        assert_eq!(outermost("shop.Order$Item$1"), "shop.Order");
        assert_eq!(outermost("shop.$Proxy12"), "shop.$Proxy12");
        assert_eq!(outermost("Order"), "Order");
        assert_eq!(method_of_lambda("lambda$pay$0"), "pay");
        assert_eq!(method_of_lambda("lambda$new$3"), "<init>");
        assert_eq!(method_of_lambda("pay"), "pay");
    }

    #[test]
    fn expressions_and_statements_become_methods() {
        assert_eq!(bodies("a + b;"), ["return a + b\n;"]);
        assert_eq!(
            bodies("list.forEach(x -> x.pay())"),
            [
                "return list.forEach(x -> x.pay())\n;",
                "list.forEach(x -> x.pay())\n; return null;"
            ]
        );
        assert_eq!(bodies("int a = 1; a++;"), ["int a = 1; a++\n; return null;"]);
        assert_eq!(bodies("int a = 1; return a * 2;"), ["int a = 1; return a * 2\n;"]);
        assert_eq!(
            bodies("if (a) { return 1; } return 2"),
            ["if (a) { return 1; } return 2\n;"]
        );
        assert_eq!(
            bodies("for (int i = 0; i < 3; i++) { if (i == 2) return i; }"),
            ["for (int i = 0; i < 3; i++) { if (i == 2) return i; }\n; return null;"]
        );
    }
}
