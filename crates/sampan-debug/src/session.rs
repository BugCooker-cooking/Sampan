//! A program that is being debugged: breakpoints, steps, and what can be seen
//! whenever it stops.
//!
//! Two threads work for a session. One receives the events, sets breakpoints in
//! classes as they are loaded, and never runs anything inside of the program.
//! The other decides whether an event is a reason to stop, for which it may
//! have to evaluate a condition.

use crate::eval::{Evaluator, FrameView, Names, Pins, Runner, Slot, simple_name};
use crate::inject::{self, Helper};
use crate::show::{Children, Display, Part, Role, TEXT_PATIENCE, Variable};
use crate::vm::{EventSet, Events, Method, Only, Suspend, Type, Vm, VmEvent, event, modifier, signature_of};
use crate::wire::{CodeLocation, ObjectId, TypeId, Value, tag};
use crate::{Error, Result, Trouble, TroubleCode};
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use ts_rs::TS;

/// What the session has to ask about the source code, and whom it tells.
pub trait Client: Send + Sync {
    /// What names mean in the source of a class.
    fn names(&self, class: &str) -> Box<dyn Names>;

    /// `None` if a class belongs to the project. Otherwise a pattern that
    /// covers the class and its neighbours, but nothing of the project.
    fn outside(&self, class: &str) -> Option<String>;

    /// Classes nobody wants to step into.
    fn skipped(&self) -> Vec<String>;

    /// Translates an expression as a method named [`inject::METHOD`] of the
    /// class it is used in. Returns the class file.
    fn compile(&self, snippet: &Snippet) -> Result<Vec<u8>>;

    /// Compiles a class of its own, for the JVM that runs another class.
    fn compile_helper(&self, helper: &Helper, class: &str) -> Result<Vec<u8>>;

    /// A breakpoint that writes something has been hit.
    fn log(&self, breakpoint: u32, text: std::result::Result<String, Trouble>);

    /// The program has stopped, goes on or has ended.
    fn changed(&self);
}

/// An expression and where it is used.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Snippet {
    /// The name the class has for the JVM.
    pub class: String,
    pub method: String,
    pub is_static: bool,
    /// The line of the frame, counted from 1.
    pub line: Option<u32>,
    /// The parameters of the method: names and Java types.
    pub locals: Vec<(String, String)>,
    pub text: String,
}

// ---- breakpoints -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Breakpoint {
    pub id: u32,
    pub place: Place,
    /// Only stops if this is true. May be empty.
    pub condition: String,
    /// Written to the console whenever the breakpoint is hit. May be empty.
    pub log: String,
    pub halt: Halt,
    /// Does not stop before it was hit this often.
    pub from_hit: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Halt {
    /// The whole program stops.
    #[default]
    All,
    /// Only the thread that has reached the breakpoint stops.
    Thread,
    /// Nothing stops. Good for writing to the console.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LineScope {
    /// The line itself, but not the lambdas that start in it.
    #[default]
    Line,
    /// Only the lambdas.
    Lambdas,
    All,
}

/// Where a breakpoint is. Lines are counted from 1.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Line {
        /// The types at the top of the file.
        types: Vec<String>,
        line: u32,
        scope: LineScope,
    },
    /// The start of a method.
    Method {
        types: Vec<String>,
        /// `<init>` for constructors.
        name: String,
        from: u32,
        to: u32,
    },
    /// Stops when a field gets a new value.
    Field { class: String, name: String },
}

impl Place {
    fn types(&self) -> &[String] {
        match self {
            Place::Line { types, .. } | Place::Method { types, .. } => types,
            Place::Field { class, .. } => std::slice::from_ref(class),
        }
    }

    /// Whether code for this place can be in a class.
    fn concerns(&self, class: &str) -> bool {
        self.types().iter().any(|t| {
            class
                .strip_prefix(t.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('$'))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExceptionRule {
    /// `java.lang.NullPointerException`, or empty for all.
    pub class: String,
    pub caught: bool,
    pub uncaught: bool,
}

/// What should stop the program.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Wishes {
    pub breakpoints: Vec<Breakpoint>,
    pub exceptions: Vec<ExceptionRule>,
    pub muted: bool,
}

// ---- what is told to others -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DebugStatus {
    /// Grows with every change.
    pub version: u32,
    pub ended: bool,
    pub stop: Option<Stopped>,
    /// Breakpoints that are set in a loaded class.
    pub bound: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Stopped {
    pub id: u32,
    #[ts(type = "number")]
    pub thread: u64,
    pub thread_name: String,
    pub reason: StopReason,
    /// Whether methods can be called for the debugger.
    pub can_run: bool,
    /// How many other threads have reached a breakpoint in the meantime.
    pub waiting: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export)]
pub enum StopReason {
    Breakpoint {
        id: u32,
        /// The condition could not be evaluated.
        trouble: Option<Trouble>,
    },
    Step,
    Cursor,
    Pause,
    Exception {
        type_name: String,
        /// With the message.
        text: String,
        caught: bool,
    },
    Field {
        id: u32,
        name: String,
        old: String,
        new: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ThreadInfo {
    #[ts(type = "number")]
    pub id: u64,
    pub name: String,
    pub status: ThreadStatus,
    /// Whether its frames can be looked at.
    pub stopped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ThreadStatus {
    Running,
    Sleeping,
    /// Wants a lock that another thread has.
    Blocked,
    Waiting,
    Ended,
}

/// One call on the stack of a thread.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameInfo {
    /// The name the class has for the JVM.
    pub class: String,
    pub method: String,
    /// `(I)V`
    pub signature: String,
    /// Counted from 1.
    pub line: Option<u32>,
    pub lambda: bool,
    /// Made by a compiler or a tool, not written by anyone.
    pub synthetic: bool,
    /// The code was replaced while it was running. Nothing is known about what
    /// runs here, not even the name of the method.
    pub obsolete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Step {
    Into,
    Over,
    Out,
    /// Into everything, also libraries.
    ForceInto,
}

impl Step {
    fn depth(self) -> i32 {
        match self {
            Step::Into | Step::ForceInto => INTO,
            Step::Over => 1,
            Step::Out => OUT,
        }
    }

    /// With no source position, keep looking for a line. On a return
    /// into library code F8 must still check for another user callback.
    /// Some runtimes ship the stream implementation without line tables.
    fn past_unmapped(self, library: bool) -> Option<i32> {
        match self {
            Step::Into | Step::ForceInto => Some(INTO),
            Step::Over if library => None,
            Step::Over | Step::Out => Some(OUT),
        }
    }
}

const INTO: i32 = 0;
const OUT: i32 = 2;

/// A frame of a thread at a certain stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FrameAt {
    pub stop: u32,
    #[ts(type = "number")]
    pub thread: u64,
    /// Counted from the innermost one.
    pub frame: u32,
}

// ---- the session -------------------------------------------------------------------------

/// The breakpoint behind "run to cursor".
const CURSOR: u32 = 0;
/// A line can contain a lot of calls to code nobody wants to see.
const MAX_STEPS: u32 = 300;
/// After this time a step no longer keeps other stops from being shown.
const STEP_PATIENCE: Duration = Duration::from_millis(700);
/// Frames that are looked through to find code of the project.
const MAX_FRAMES: i32 = 400;
/// With this exception Spring's developer tools end the first thread.
const INTENDED: &str = "$SilentExitException";

/// For what the JVM reports an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Breakpoint(u32),
    Exception,
    Step(ObjectId),
}

struct Stepping {
    request: i32,
    kind: Step,
    /// Depth of the stack, method and line where the step began.
    origin: (i32, CodeLocation, Option<u32>),
    /// Classes to pass by, more of them as they are met.
    skipped: Vec<String>,
    /// Allow library lines, e.g. after Force Into or a library breakpoint.
    anywhere: bool,
    tries: u32,
}

struct Stop {
    id: u32,
    thread: ObjectId,
    suspend: Suspend,
    reason: StopReason,
    exception: Option<Value>,
    can_run: bool,
}

#[derive(Default)]
struct State {
    wishes: Wishes,
    /// Breakpoints as they were given to the JVM.
    installed: HashMap<u32, (Place, Halt)>,
    /// The requests for events by their number, with the kind of event.
    requests: HashMap<i32, (u8, Request)>,
    /// Names of classes whose loading is reported.
    awaited: HashSet<String>,
    hits: HashMap<u32, u32>,
    steps: HashMap<ObjectId, Stepping>,
    /// The first one is what the user sees.
    stops: VecDeque<Stop>,
    /// A thread that makes a step while other threads wait to be shown.
    focus: Option<ObjectId>,
    last_stop: u32,
    version: u32,
    ended: bool,
}

impl State {
    fn shown(&self) -> Option<&Stop> {
        self.stops.front().filter(|_| self.focus.is_none())
    }
}

pub struct Session {
    this: Weak<Session>,
    vm: Arc<Vm>,
    client: Arc<dyn Client>,
    state: Mutex<State>,
    /// Held by whoever runs something inside of the program.
    turn: Mutex<()>,
    /// Set when the user goes on while values are still being collected.
    hurry: AtomicBool,
    /// Objects that were made for the current stop.
    pins: Pins,
    compiled: Mutex<HashMap<Snippet, Arc<Type>>>,
    compiled_count: AtomicU32,
}

impl Session {
    /// Takes over a JVM. If it waits for a debugger, it starts now.
    pub fn start(stream: TcpStream, client: Arc<dyn Client>, wishes: Wishes) -> Result<Arc<Session>> {
        let (vm, events) = Vm::connect(stream)?;
        let session = Arc::new_cyclic(|this| Session {
            this: this.clone(),
            vm,
            client,
            state: Mutex::default(),
            turn: Mutex::new(()),
            hurry: AtomicBool::new(false),
            pins: Pins::default(),
            compiled: Mutex::default(),
            compiled_count: AtomicU32::new(0),
        });
        session.wish(wishes)?;
        let (send, receive) = channel();
        let listener = session.clone();
        std::thread::spawn(move || listener.listen(events, &send));
        let judge = session.clone();
        std::thread::spawn(move || {
            for set in receive {
                judge.judge(&set);
            }
        });
        Ok(session)
    }

    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    /// Lets the program run on without a debugger.
    pub fn detach(&self) {
        self.vm.dispose();
    }

    pub fn status(&self) -> DebugStatus {
        let state = self.state.lock();
        let mut bound: Vec<u32> = state
            .requests
            .values()
            .filter_map(|(_, r)| match r {
                Request::Breakpoint(id) if *id != CURSOR => Some(*id),
                _ => None,
            })
            .collect();
        bound.sort_unstable();
        bound.dedup();
        DebugStatus {
            version: state.version,
            ended: state.ended,
            stop: state.shown().map(|stop| Stopped {
                id: stop.id,
                thread: stop.thread.0,
                thread_name: self.vm.thread_name(stop.thread).unwrap_or_default(),
                reason: stop.reason.clone(),
                can_run: stop.can_run,
                waiting: state.stops.len() as u32 - 1,
            }),
            bound,
        }
    }

    fn changed(&self, mut state: MutexGuard<State>) {
        state.version += 1;
        drop(state);
        self.client.changed();
    }

    // ---- events ---------------------------------------------------------------------------

    fn listen(&self, events: Events, serious: &Sender<EventSet>) {
        for set in events {
            let mut is_serious = false;
            for event in &set.events {
                match event {
                    VmEvent::ClassPrepare {
                        class,
                        kind,
                        signature,
                        ..
                    } => {
                        let ty = self.vm.prepared(*class, *kind, signature.clone());
                        let _ = self.prepared(&ty);
                    }
                    VmEvent::Returned { thread } => self.returned(*thread),
                    VmEvent::Start | VmEvent::Death => {}
                    _ => is_serious = true,
                }
            }
            let thread = set.events.first().and_then(VmEvent::thread);
            // What happens in a method that runs for the debugger does not count.
            if is_serious && !thread.is_some_and(|t| self.vm.is_busy(t)) {
                let _ = serious.send(set);
            } else {
                self.release(set.suspend, thread);
            }
        }
        let mut state = self.state.lock();
        state.ended = true;
        state.stops.clear();
        self.changed(state);
    }

    fn release(&self, suspend: Suspend, thread: Option<ObjectId>) {
        // If this fails, the program has ended.
        let _ = match (suspend, thread) {
            (Suspend::All, _) => self.vm.resume_all(),
            (Suspend::Thread, Some(thread)) => self.vm.resume_thread(thread),
            _ => Ok(()),
        };
    }

    /// A method has ended that nobody wanted to wait for. If the program went
    /// on in the meantime, its thread has to as well.
    fn returned(&self, thread: ObjectId) {
        let owed = self.vm.take_owed(thread);
        let state = self.state.lock();
        if state.stops.iter().any(|s| s.thread == thread) {
            for _ in 0..owed {
                let _ = self.vm.suspend_thread(thread);
            }
            self.changed(state);
        } else {
            let _ = self.vm.resume_thread(thread);
        }
    }

    fn judge(&self, set: &EventSet) {
        let Some(thread) = set.events.first().and_then(VmEvent::thread) else {
            return self.release(set.suspend, None);
        };
        let mut verdict: Option<(StopReason, Option<Value>)> = None;
        {
            let _turn = self.turn.lock();
            for event in &set.events {
                let found = self.reason(thread, event).unwrap_or(None);
                // A breakpoint says more than a step that ends at the same place.
                if found.is_some() && verdict.as_ref().is_none_or(|(r, _)| *r == StopReason::Step) {
                    verdict = found;
                }
            }
        }
        let Some((reason, exception)) = verdict else {
            return self.release(set.suspend, Some(thread));
        };
        let mut state = self.state.lock();
        self.cancel_steps(&mut state, Some(thread));
        self.forget_cursor(&mut state);
        state.last_stop += 1;
        let stop = Stop {
            id: state.last_stop,
            thread,
            suspend: set.suspend,
            reason,
            exception,
            can_run: true,
        };
        if state.focus == Some(thread) {
            state.focus = None;
            state.stops.push_front(stop);
        } else {
            state.stops.push_back(stop);
        }
        self.changed(state);
    }

    /// Why an event should stop the program, if it should.
    fn reason(&self, thread: ObjectId, event: &VmEvent) -> Result<Option<(StopReason, Option<Value>)>> {
        match event {
            VmEvent::Breakpoint { request, .. } => {
                let Some(breakpoint) = self.breakpoint(*request) else {
                    return Ok(None);
                };
                if breakpoint.id == CURSOR {
                    return Ok(Some((StopReason::Cursor, None)));
                }
                let (stop, trouble) = self.hit(thread, &breakpoint)?;
                let id = breakpoint.id;
                Ok(stop.then_some((StopReason::Breakpoint { id, trouble }, None)))
            }
            VmEvent::FieldModification {
                request, object, new, ..
            } => {
                let Some(breakpoint) = self.breakpoint(*request) else {
                    return Ok(None);
                };
                let Place::Field { class, name } = &breakpoint.place else {
                    return Ok(None);
                };
                // The event comes before the field has changed.
                let pins = Pins::default();
                let shown = self.with_frame(thread, 0, Some((thread, &pins)), |eval| {
                    let slot = match object {
                        Some(object) => Some(Slot::Member(*object, name)),
                        None => self
                            .vm
                            .loaded(&signature_of(class))?
                            .first()
                            .map(|ty| Slot::Static(ty.id, name)),
                    };
                    let old = slot.map(|slot| eval.current(slot)).transpose()?;
                    let show = |value: Value| self.display(*eval).variable("", Role::Result, value).brief();
                    Ok((old.map(show).unwrap_or_default(), show(*new), old == Some(*new)))
                });
                pins.release(&self.vm);
                let (old, new, same) = shown?;
                if same {
                    return Ok(None);
                }
                let (stop, trouble) = self.hit(thread, &breakpoint)?;
                let reason = match trouble {
                    Some(_) => StopReason::Breakpoint {
                        id: breakpoint.id,
                        trouble,
                    },
                    None => StopReason::Field {
                        id: breakpoint.id,
                        name: format!("{}.{name}", simple_name(class)),
                        old,
                        new,
                    },
                };
                Ok(stop.then_some((reason, None)))
            }
            VmEvent::Exception {
                at,
                exception,
                caught_at,
                ..
            } => {
                let is_ours = |at: &CodeLocation| -> Result<bool> {
                    Ok(self.client.outside(&self.vm.type_of(at.class)?.name).is_none())
                };
                // Libraries throw and catch a lot among themselves.
                if let Some(caught_at) = caught_at
                    && !is_ours(at)?
                    && !is_ours(caught_at)?
                {
                    return Ok(None);
                }
                let id = exception.object().ok_or(Error::Malformed)?;
                let type_name = self.vm.class_of(id)?.name.clone();
                if type_name.ends_with(INTENDED) {
                    return Ok(None);
                }
                let pins = Pins::default();
                let runner = Runner::new(&self.vm, thread, &pins, TEXT_PATIENCE)?;
                let text = runner.describe(id);
                drop(runner);
                pins.release(&self.vm);
                let reason = StopReason::Exception {
                    type_name,
                    text: text?,
                    caught: caught_at.is_some(),
                };
                Ok(Some((reason, Some(*exception))))
            }
            VmEvent::Step { request, at, .. } => Ok(self
                .stepped(thread, *request, *at)?
                .then_some((StopReason::Step, None))),
            _ => Ok(None),
        }
    }

    fn breakpoint(&self, request: i32) -> Option<Breakpoint> {
        let state = self.state.lock();
        let Some((_, Request::Breakpoint(id))) = state.requests.get(&request) else {
            return None;
        };
        state.wishes.breakpoints.iter().find(|b| b.id == *id).cloned()
    }

    /// Looks at the condition and the number of hits, and writes the log.
    fn hit(&self, thread: ObjectId, breakpoint: &Breakpoint) -> Result<(bool, Option<Trouble>)> {
        let pins = Pins::default();
        let result = self.hit_pinned(thread, breakpoint, &pins);
        pins.release(&self.vm);
        result
    }

    fn hit_pinned(
        &self,
        thread: ObjectId,
        breakpoint: &Breakpoint,
        pins: &Pins,
    ) -> Result<(bool, Option<Trouble>)> {
        let runs_in = Some((thread, pins));
        if !breakpoint.condition.trim().is_empty() {
            let holds = self.with_frame(thread, 0, runs_in, |eval| {
                let value = self.run(eval, &breakpoint.condition)?;
                match eval.unbox(value)? {
                    Value::Boolean(holds) => Ok(holds),
                    _ => Err(Error::trouble(TroubleCode::Mismatch, "boolean")),
                }
            });
            match holds {
                Ok(true) => {}
                Ok(false) => return Ok((false, None)),
                Err(Error::Closed) => return Err(Error::Closed),
                // Stopping is safer than to miss what was waited for.
                Err(e) => return Ok((true, Some(e.into_trouble()))),
            }
        }
        let hits = {
            let mut state = self.state.lock();
            let hits = state.hits.entry(breakpoint.id).or_default();
            *hits += 1;
            *hits
        };
        if hits < breakpoint.from_hit {
            return Ok((false, None));
        }
        if !breakpoint.log.trim().is_empty() {
            let text = self.with_frame(thread, 0, runs_in, |eval| {
                eval.to_text(self.run(eval, &breakpoint.log)?)
            });
            self.client.log(breakpoint.id, text.map_err(Error::into_trouble));
        }
        Ok((breakpoint.halt != Halt::Nothing, None))
    }

    // ---- breakpoints -------------------------------------------------------------------------

    /// Says what should stop the program from now on.
    pub fn wish(&self, wishes: Wishes) -> Result<()> {
        let mut state = self.state.lock();
        let cursor = state.wishes.breakpoints.iter().find(|b| b.id == CURSOR).cloned();
        let rules_changed =
            wishes.exceptions != state.wishes.exceptions || wishes.muted != state.wishes.muted;
        state.wishes = wishes;
        state.wishes.breakpoints.extend(cursor);
        self.install(&mut state)?;
        if rules_changed {
            self.install_rules(&mut state)?;
        }
        self.changed(state);
        Ok(())
    }

    /// Makes the JVM know exactly the breakpoints it should know.
    fn install(&self, state: &mut State) -> Result<()> {
        let wanted: Vec<Breakpoint> = state
            .wishes
            .breakpoints
            .iter()
            .filter(|b| !state.wishes.muted || b.id == CURSOR)
            .cloned()
            .collect();
        let is_wanted = |id: u32, known: &(Place, Halt)| {
            wanted
                .iter()
                .any(|b| b.id == id && b.place == known.0 && b.halt == known.1)
        };
        let outdated: Vec<u32> = state
            .installed
            .iter()
            .filter(|(id, known)| !is_wanted(**id, known))
            .map(|(id, _)| *id)
            .collect();
        for id in outdated {
            state.installed.remove(&id);
            self.cancel(state, |r| r == Request::Breakpoint(id));
        }
        let new: Vec<Breakpoint> = wanted
            .into_iter()
            .filter(|b| !state.installed.contains_key(&b.id))
            .collect();
        if new.is_empty() {
            return Ok(());
        }
        for breakpoint in &new {
            for name in breakpoint.place.types() {
                self.await_class(state, name)?;
                if !matches!(breakpoint.place, Place::Field { .. }) {
                    self.await_class(state, &format!("{name}$*"))?;
                }
            }
            let known = (breakpoint.place.clone(), breakpoint.halt);
            state.installed.insert(breakpoint.id, known);
        }
        let loaded = self.vm.all_loaded(|signature| {
            signature.starts_with('L')
                && new
                    .iter()
                    .any(|b| b.place.concerns(&crate::vm::type_name(signature)))
        })?;
        for breakpoint in &new {
            for ty in loaded.iter().filter(|ty| breakpoint.place.concerns(&ty.name)) {
                self.install_in(state, breakpoint, ty)?;
            }
        }
        Ok(())
    }

    fn install_rules(&self, state: &mut State) -> Result<()> {
        self.cancel(state, |r| r == Request::Exception);
        if state.wishes.muted {
            return Ok(());
        }
        for rule in state.wishes.exceptions.clone() {
            if rule.class.is_empty() {
                self.install_rule(state, &rule, None)?;
                continue;
            }
            self.await_class(state, &rule.class)?;
            for ty in self.vm.loaded(&signature_of(&rule.class))? {
                self.install_rule(state, &rule, Some(ty.id))?;
            }
        }
        Ok(())
    }

    fn install_rule(&self, state: &mut State, rule: &ExceptionRule, class: Option<TypeId>) -> Result<()> {
        if !rule.caught && !rule.uncaught {
            return Ok(());
        }
        let only = Only::Exception {
            class,
            caught: rule.caught,
            uncaught: rule.uncaught,
        };
        let request = self.vm.request(event::EXCEPTION, Suspend::All, &[only])?;
        state
            .requests
            .insert(request, (event::EXCEPTION, Request::Exception));
        Ok(())
    }

    fn await_class(&self, state: &mut State, name: &str) -> Result<()> {
        if state.awaited.insert(name.to_owned()) {
            let only = [Only::ClassNamed(name.to_owned())];
            self.vm.request(event::CLASS_PREPARE, Suspend::Thread, &only)?;
        }
        Ok(())
    }

    /// A class was loaded and waits for its breakpoints.
    fn prepared(&self, ty: &Arc<Type>) -> Result<()> {
        let mut state = self.state.lock();
        let before = state.requests.len();
        let wanted: Vec<Breakpoint> = state
            .wishes
            .breakpoints
            .iter()
            .filter(|b| state.installed.contains_key(&b.id) && b.place.concerns(&ty.name))
            .cloned()
            .collect();
        for breakpoint in &wanted {
            self.install_in(&mut state, breakpoint, ty)?;
        }
        if !state.wishes.muted {
            for rule in state.wishes.exceptions.clone() {
                if rule.class == ty.name {
                    self.install_rule(&mut state, &rule, Some(ty.id))?;
                }
            }
        }
        if state.requests.len() != before {
            self.changed(state);
        }
        Ok(())
    }

    /// Sets a breakpoint in one class, if its place is there.
    fn install_in(&self, state: &mut State, breakpoint: &Breakpoint, ty: &Arc<Type>) -> Result<()> {
        let suspend = match breakpoint.halt {
            Halt::All => Suspend::All,
            Halt::Thread | Halt::Nothing => Suspend::Thread,
        };
        let (kind, places) = match &breakpoint.place {
            Place::Field { class, name } => {
                if ty.name != *class {
                    return Ok(());
                }
                let fields = self.vm.fields(ty)?;
                let field = fields.iter().find(|f| f.name == *name);
                let only = field.map(|f| Only::Field(ty.id, f.id));
                (event::FIELD_MODIFICATION, only.into_iter().collect::<Vec<_>>())
            }
            Place::Line { line, scope, .. } => {
                let all = self.locations(ty, *line)?;
                (event::BREAKPOINT, all.in_scope(*scope))
            }
            Place::Method { name, from, to, .. } => {
                let mut out = Vec::new();
                for method in self.vm.methods(ty)?.iter() {
                    if method.name != *name || !method.has_code() || method.is_synthetic() {
                        continue;
                    }
                    let code = self.vm.code(ty.id, method.id)?;
                    if code.lines.iter().any(|(_, line)| (from..=to).contains(&line)) {
                        out.push(Only::Location(location(ty, method, 0)));
                    }
                }
                (event::BREAKPOINT, out)
            }
        };
        for only in places {
            let request = self.vm.request(kind, suspend, &[only])?;
            state
                .requests
                .insert(request, (kind, Request::Breakpoint(breakpoint.id)));
        }
        Ok(())
    }

    /// Where the code of a line starts. A line can have code in several
    /// methods, and in several places of the same one.
    fn locations(&self, ty: &Arc<Type>, line: u32) -> Result<Locations> {
        let mut found = Locations::default();
        for method in self.vm.methods(ty)?.iter() {
            if !method.has_code() || (method.is_synthetic() && !method.is_lambda()) {
                continue;
            }
            let code = self.vm.code(ty.id, method.id)?;
            let mut lines = code.lines.clone();
            lines.sort_unstable();
            let mut last = None;
            for (index, of) in lines {
                // The same line twice in a row is one place.
                if of == line && last != Some(line) {
                    let list = if method.is_lambda() {
                        &mut found.lambdas
                    } else {
                        &mut found.plain
                    };
                    list.push(location(ty, method, index));
                }
                last = Some(of);
            }
        }
        Ok(found)
    }

    fn cancel(&self, state: &mut State, which: impl Fn(Request) -> bool) {
        state.requests.retain(|request, (kind, what)| {
            let gone = which(*what);
            if gone {
                let _ = self.vm.cancel(*kind, *request);
            }
            !gone
        });
    }

    // ---- going on ------------------------------------------------------------------------------

    pub fn resume(&self) -> Result<()> {
        let turn = self.urgent_turn();
        let mut state = self.state.lock();
        // Who wants the program to run does not want older steps to end.
        self.cancel_steps(&mut state, None);
        self.leave(turn, state);
        Ok(())
    }

    /// Waits until nobody else runs something in the program. Whoever collects
    /// values is asked to be content with those there are.
    fn urgent_turn(&self) -> MutexGuard<'_, ()> {
        self.hurry.store(true, Ordering::SeqCst);
        let turn = self.turn.lock();
        self.hurry.store(false, Ordering::SeqCst);
        turn
    }

    /// Gives up the current stop. The next one that waits takes its place.
    fn leave(&self, turn: MutexGuard<()>, mut state: MutexGuard<State>) {
        let Some(stop) = state.stops.pop_front() else {
            return;
        };
        self.pins.release(&self.vm);
        self.release(stop.suspend, Some(stop.thread));
        drop(turn);
        self.changed(state);
    }

    pub fn pause(&self) -> Result<()> {
        // A condition that is being worked out would never end otherwise.
        let _turn = self.turn.lock();
        if !self.state.lock().stops.is_empty() {
            return Ok(());
        }
        self.vm.suspend_all()?;
        let thread = self.thread_of_interest()?;
        let mut state = self.state.lock();
        state.last_stop += 1;
        let stop = Stop {
            id: state.last_stop,
            thread,
            suspend: Suspend::All,
            reason: StopReason::Pause,
            exception: None,
            can_run: false,
        };
        state.stops.push_back(stop);
        self.changed(state);
        Ok(())
    }

    /// The thread to show after a pause: one that runs code of the project.
    fn thread_of_interest(&self) -> Result<ObjectId> {
        let threads = self.vm.threads()?;
        let main = threads
            .iter()
            .find(|t| self.vm.thread_name(**t).is_ok_and(|n| n == "main"));
        for thread in main.into_iter().chain(&threads) {
            if self.next_own_frame(*thread, 0)?.is_some() {
                return Ok(*thread);
            }
        }
        main.or(threads.first()).copied().ok_or(Error::Closed)
    }

    /// The first frame of the project at or after an index.
    fn next_own_frame(&self, thread: ObjectId, from: i32) -> Result<Option<i32>> {
        let count = self.vm.frame_count(thread)?.min(MAX_FRAMES);
        if count <= from {
            return Ok(None);
        }
        for (i, frame) in self.vm.frames(thread, from, count - from)?.iter().enumerate() {
            let class = self.vm.type_of(frame.at.class)?;
            if self.client.outside(&class.name).is_none() {
                return Ok(Some(from + i as i32));
            }
        }
        Ok(None)
    }

    pub fn step(&self, thread: u64, kind: Step) -> Result<()> {
        let thread = ObjectId(thread);
        let turn = self.urgent_turn();
        self.stands(thread)?;
        let frame = self.vm.frames(thread, 0, 1)?;
        let at = frame.first().ok_or(Error::Refused(13))?.at;
        let class = self.vm.type_of(at.class)?;
        let line = self.vm.code(at.class, at.method)?.line_at(at.index);
        // A manual pause can interrupt a native wait under several library
        // wrappers. F8 should finish that call and return to the project.
        let library = self.client.outside(&class.name).is_some();
        let paused_in_library = kind == Step::Over
            && library
            && self
                .state
                .lock()
                .stops
                .front()
                .is_some_and(|s| s.reason == StopReason::Pause);
        let (kind, anywhere) = if paused_in_library && self.next_own_frame(thread, 1)?.is_some() {
            (Step::Out, false)
        } else {
            (kind, kind == Step::ForceInto || library)
        };
        // A step over inside of a native method never ends in newer JVMs.
        let method = self.vm.method(&class, at.method)?;
        let depth = match kind {
            // There are no lines in code that was replaced.
            Step::Over if method.as_ref().is_none_or(|m| m.flags & modifier::NATIVE != 0) => OUT,
            _ => kind.depth(),
        };
        let stepping = Stepping {
            request: 0,
            kind,
            origin: (self.vm.frame_count(thread)?, at, line),
            skipped: self.client.skipped(),
            anywhere,
            tries: 0,
        };
        let mut state = self.state.lock();
        if state.stops.is_empty() {
            return Err(Error::Refused(13));
        }
        self.cancel_steps(&mut state, Some(thread));
        self.request_step(&mut state, thread, stepping, depth)?;
        // If only single threads stop, others run on and may stop while the
        // step is under way, or wait for their turn already. Whoever makes a
        // step wants to see where it leads, though.
        if state.stops[0].suspend == Suspend::Thread {
            state.focus = Some(thread);
            let session = self.this.clone();
            std::thread::spawn(move || {
                std::thread::sleep(STEP_PATIENCE);
                if let Some(session) = session.upgrade() {
                    let mut state = session.state.lock();
                    if state.focus.take().is_some() {
                        session.changed(state);
                    }
                }
            });
        }
        self.leave(turn, state);
        Ok(())
    }

    fn request_step(
        &self,
        state: &mut State,
        thread: ObjectId,
        mut stepping: Stepping,
        depth: i32,
    ) -> Result<()> {
        let mut only = vec![Only::Step(thread, depth)];
        if !stepping.anywhere && depth == INTO {
            let names = stepping.skipped.iter().cloned();
            only.extend(names.map(Only::NotClassNamed));
        }
        only.push(Only::Once);
        // Which threads stop does not depend on how the program was stopped
        // before, unless the user has asked for single threads.
        let suspend = match state.stops.front() {
            Some(stop) if stop.suspend == Suspend::Thread => Suspend::Thread,
            _ => Suspend::All,
        };
        stepping.request = self.vm.request(event::STEP, suspend, &only)?;
        state
            .requests
            .insert(stepping.request, (event::STEP, Request::Step(thread)));
        state.steps.insert(thread, stepping);
        Ok(())
    }

    fn cancel_steps(&self, state: &mut State, of: Option<ObjectId>) {
        self.cancel(
            state,
            |r| matches!(r, Request::Step(thread) if of.is_none_or(|of| of == thread)),
        );
        state.steps.retain(|thread, _| of.is_some_and(|of| of != *thread));
    }

    /// Decides whether a step has arrived somewhere. If not, it goes on.
    fn stepped(&self, thread: ObjectId, request: i32, at: CodeLocation) -> Result<bool> {
        let Some(mut stepping) = ({
            let mut state = self.state.lock();
            let known = state.steps.get(&thread).is_some_and(|s| s.request == request);
            if known {
                self.cancel(&mut state, |r| r == Request::Step(thread));
                state.steps.remove(&thread)
            } else {
                None
            }
        }) else {
            return Ok(false);
        };
        stepping.tries += 1;
        if stepping.tries > MAX_STEPS {
            return Ok(true);
        }
        let Some(depth) = self.where_next(thread, &mut stepping, at)? else {
            return Ok(stepping.tries <= MAX_STEPS);
        };
        let mut state = self.state.lock();
        self.request_step(&mut state, thread, stepping, depth)?;
        Ok(false)
    }

    /// `None` if this is where the user wants to be.
    fn where_next(&self, thread: ObjectId, stepping: &mut Stepping, at: CodeLocation) -> Result<Option<i32>> {
        let class = self.vm.type_of(at.class)?;
        let method = self.vm.method(&class, at.method)?;
        let line = self.vm.code(at.class, at.method)?.line_at(at.index);
        let is_synthetic = method
            .as_ref()
            .is_some_and(|m| m.is_synthetic() && !m.is_lambda());
        let outside = if stepping.anywhere {
            None
        } else {
            self.client.outside(&class.name)
        };
        if (is_synthetic || line.is_none())
            && let Some(depth) = stepping.kind.past_unmapped(outside.is_some())
        {
            return Ok(Some(depth));
        }
        if stepping.anywhere {
            return Ok(None);
        }
        if let Some(pattern) = outside {
            if stepping.kind == Step::Into {
                stepping.skipped.push(pattern);
                return Ok(Some(INTO));
            }
            // A method of the project has returned to a library. Does the
            // library still work for code of the project?
            let Some(own) = self.next_own_frame(thread, 1)? else {
                // No: this thread has done its work, so let it go.
                stepping.tries = MAX_STEPS + 1;
                return Ok(None);
            };
            if stepping.kind == Step::Over && self.is_only_jdk(thread, own)? {
                // Probably a stream. The next call of a lambda is what comes next.
                return Ok(Some(INTO));
            }
            return Ok(Some(OUT));
        }
        // After a call that was skipped, the rest of the line can still contain
        // one that is interesting.
        let (depth, origin, origin_line) = stepping.origin;
        if stepping.kind == Step::Into
            && (at.class, at.method) == (origin.class, origin.method)
            && line == origin_line
            && at.index != origin.index
            && self.vm.frame_count(thread)? == depth
        {
            return Ok(Some(INTO));
        }
        Ok(None)
    }

    /// Whether all frames up to an index belong to the JDK.
    fn is_only_jdk(&self, thread: ObjectId, up_to: i32) -> Result<bool> {
        for frame in self.vm.frames(thread, 0, up_to)? {
            let class = self.vm.type_of(frame.at.class)?;
            if !["java.", "jdk.", "sun."]
                .iter()
                .any(|p| class.name.starts_with(p))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Runs until a line is reached.
    pub fn run_to(&self, place: Place) -> Result<()> {
        let turn = self.urgent_turn();
        let mut state = self.state.lock();
        self.cancel_steps(&mut state, None);
        self.forget_cursor(&mut state);
        state.wishes.breakpoints.push(Breakpoint {
            id: CURSOR,
            place,
            condition: String::new(),
            log: String::new(),
            halt: Halt::All,
            from_hit: 0,
        });
        self.install(&mut state)?;
        self.leave(turn, state);
        Ok(())
    }

    fn forget_cursor(&self, state: &mut State) {
        state.wishes.breakpoints.retain(|b| b.id != CURSOR);
        if state.installed.remove(&CURSOR).is_some() {
            self.cancel(state, |r| r == Request::Breakpoint(CURSOR));
        }
    }

    /// Takes a frame off the stack, so that its method can be called again.
    pub fn pop_frame(&self, at: FrameAt) -> Result<()> {
        let _turn = self.turn(at.stop)?;
        let thread = ObjectId(at.thread);
        self.stands(thread)?;
        let frames = self.vm.frames(thread, at.frame as i32, 1)?;
        let frame = frames.first().ok_or(Error::Refused(30))?;
        self.vm.pop_frames(thread, frame.id)?;
        let mut state = self.state.lock();
        state.last_stop += 1;
        let id = state.last_stop;
        if let Some(stop) = state.stops.front_mut() {
            stop.id = id;
            stop.reason = StopReason::Step;
            stop.exception = None;
        }
        self.changed(state);
        Ok(())
    }

    /// Replaces classes while the program runs. Returns how many were loaded.
    pub fn replace(&self, classes: &[(String, Vec<u8>)]) -> Result<usize> {
        let _turn = self.turn.lock();
        let mut list: Vec<(TypeId, &[u8])> = Vec::new();
        for (name, bytes) in classes {
            for ty in self.vm.loaded(&signature_of(name))? {
                list.push((ty.id, bytes));
            }
        }
        if list.is_empty() {
            return Ok(0);
        }
        self.vm.redefine(&list)?;
        self.compiled.lock().clear();
        // The JVM has forgotten the breakpoints in these classes.
        let mut state = self.state.lock();
        self.cancel(&mut state, |r| matches!(r, Request::Breakpoint(_)));
        state.installed.clear();
        self.install(&mut state)?;
        self.changed(state);
        Ok(list.len())
    }

    // ---- looking around ----------------------------------------------------------------------------

    pub fn threads(&self) -> Result<Vec<ThreadInfo>> {
        let mut out = Vec::new();
        for id in self.vm.threads()? {
            // A thread can end while the list is made.
            let (Ok(name), Ok(status), Ok(count)) = (
                self.vm.thread_name(id),
                self.vm.thread_status(id),
                self.vm.suspend_count(id),
            ) else {
                continue;
            };
            out.push(ThreadInfo {
                id: id.0,
                name,
                status: match status {
                    0 => ThreadStatus::Ended,
                    2 => ThreadStatus::Sleeping,
                    3 => ThreadStatus::Blocked,
                    4 => ThreadStatus::Waiting,
                    _ => ThreadStatus::Running,
                },
                // Methods that run for the debugger do not count.
                stopped: count > 0 || self.vm.is_busy(id),
            });
        }
        Ok(out)
    }

    /// The calls of a thread, the innermost first, and how many there are.
    pub fn frames(&self, thread: u64, from: u32, count: u32) -> Result<(Vec<FrameInfo>, u32)> {
        self.frames_at(None, thread, from, count)
    }

    /// Check the stop under the same lock that excludes resume and stepping.
    /// A delayed read must never look at the next stop or a running thread.
    pub fn frames_at(
        &self,
        stop: Option<u32>,
        thread: u64,
        from: u32,
        count: u32,
    ) -> Result<(Vec<FrameInfo>, u32)> {
        let thread = ObjectId(thread);
        let _turn = match stop {
            Some(stop) => self.turn(stop)?,
            None => self.turn.lock(),
        };
        self.stands(thread)?;
        let all = self.vm.frame_count(thread)? as u32;
        let count = count.min(all.saturating_sub(from));
        if count == 0 {
            return Ok((Vec::new(), all));
        }
        let mut out = Vec::new();
        for frame in self.vm.frames(thread, from as i32, count as i32)? {
            let class = self.vm.type_of(frame.at.class)?;
            let method = self.vm.method(&class, frame.at.method)?;
            let line = self
                .vm
                .code(frame.at.class, frame.at.method)?
                .line_at(frame.at.index);
            let method = method.as_ref();
            out.push(FrameInfo {
                class: class.name.clone(),
                method: method.map(|m| m.name.clone()).unwrap_or_default(),
                signature: method.map(|m| m.signature.clone()).unwrap_or_default(),
                line,
                lambda: method.is_some_and(Method::is_lambda),
                synthetic: class.name.contains("$$") || method.is_some_and(Method::is_synthetic),
                obsolete: frame.at.method.is_obsolete(),
            });
        }
        Ok((out, all))
    }

    /// Waits until nobody else runs something in the program. Fails if the
    /// program has gone on since the question was asked.
    fn turn(&self, stop: u32) -> Result<MutexGuard<'_, ()>> {
        let turn = self.turn.lock();
        match self.state.lock().stops.front() {
            Some(current) if current.id == stop => Ok(turn),
            _ => Err(Error::trouble(TroubleCode::Gone, "")),
        }
    }

    /// Fails if a thread still runs a method that took too long.
    fn stands(&self, thread: ObjectId) -> Result<()> {
        match self.vm.is_busy(thread) {
            true => Err(Error::trouble(TroubleCode::Busy, "")),
            false => Ok(()),
        }
    }

    /// The thread methods can run in at the moment.
    fn runs_in(&self) -> Option<ObjectId> {
        let state = self.state.lock();
        let stop = state.stops.front().filter(|s| s.can_run)?;
        (!self.vm.is_busy(stop.thread)).then_some(stop.thread)
    }

    fn with_frame<T>(
        &self,
        thread: ObjectId,
        index: u32,
        runs_in: Option<(ObjectId, &Pins)>,
        body: impl FnOnce(&Evaluator) -> Result<T>,
    ) -> Result<T> {
        let frame = FrameView::load(&self.vm, thread, index as i32)?;
        let names = self.client.names(&frame.class.name);
        let runner = runs_in
            .map(|(thread, pins)| Runner::new(&self.vm, thread, pins, PATIENCE))
            .transpose()?;
        let eval = Evaluator {
            vm: &self.vm,
            frame: &frame,
            runner: runner.as_ref(),
            names: &*names,
        };
        let result = body(&eval);
        match &runner {
            Some(runner) => runner.explain(result),
            None => result,
        }
    }

    fn display<'a>(&'a self, eval: Evaluator<'a>) -> Display<'a> {
        Display {
            eval,
            until: Instant::now() + SHOWING,
            hurry: &self.hurry,
        }
    }

    /// Does something with a frame the user looks at.
    fn look<T>(&self, at: FrameAt, body: impl FnOnce(&Evaluator) -> Result<T>) -> Result<T> {
        let _turn = self.turn(at.stop)?;
        self.stands(ObjectId(at.thread))?;
        let runs_in = self.runs_in().map(|thread| (thread, &self.pins));
        self.with_frame(ObjectId(at.thread), at.frame, runs_in, body)
    }

    pub fn variables(&self, at: FrameAt) -> Result<Vec<Variable>> {
        let exception = {
            let state = self.state.lock();
            let stop = state.stops.front().filter(|s| s.thread.0 == at.thread);
            stop.and_then(|s| s.exception)
        };
        self.look(at, |eval| self.display(*eval).frame(eval.frame, exception))
    }

    pub fn children(&self, at: FrameAt, of: Children) -> Result<Vec<Variable>> {
        self.look(at, |eval| self.display(*eval).unfold(of))
    }

    pub fn evaluate(&self, at: FrameAt, text: &str) -> Result<Variable> {
        self.look(at, |eval| {
            let value = self.run(eval, text)?;
            Ok(self.display(*eval).variable("", Role::Result, value))
        })
    }

    /// The whole text of a value, as `toString()` returns it.
    pub fn full_text(&self, at: FrameAt, object: u64) -> Result<String> {
        self.look(at, |eval| {
            let object = ObjectId(object);
            let ty = self.vm.class_of(object)?;
            let tag = if ty.name == "java.lang.String" {
                tag::STRING
            } else {
                tag::OBJECT
            };
            eval.to_text(Value::Object(tag, object))
        })
    }

    /// Gives a variable a new value. `inside` is the object it is a part of.
    pub fn assign(&self, at: FrameAt, inside: Option<Children>, name: &str, text: &str) -> Result<()> {
        self.look(at, |eval| {
            let value = self.run(eval, text)?;
            let slot = match inside {
                None => Slot::Variable(name),
                Some(of) if of.of == Part::Statics => Slot::Static(TypeId(of.id), name),
                Some(of) => match name.parse() {
                    Ok(index) => Slot::Element(ObjectId(of.id), index),
                    Err(_) => Slot::Member(ObjectId(of.id), name),
                },
            };
            eval.assign(slot, value)
        })
    }

    /// Works out an expression, with the help of the compiler if needed.
    fn run(&self, eval: &Evaluator, text: &str) -> Result<Value> {
        if Evaluator::understands(text) || eval.runner.is_none() {
            return eval.evaluate(text);
        }
        let runner = eval.runner.ok_or(Error::Malformed)?;
        let frame = eval.frame;
        let typed: Vec<_> = frame
            .locals
            .iter()
            .filter_map(|l| {
                let signature = if l.generic.is_empty() {
                    &l.signature
                } else {
                    &l.generic
                };
                Some((l, source_type(signature)?))
            })
            .collect();
        let code = self.vm.frames(frame.thread, frame.index, 1)?;
        let line = match code.first() {
            Some(f) => self.vm.code(f.at.class, f.at.method)?.line_at(f.at.index),
            None => None,
        };
        let snippet = Snippet {
            class: frame.class.name.clone(),
            method: frame.method.name.clone(),
            is_static: frame.this.is_none(),
            line,
            locals: typed.iter().map(|(l, ty)| (l.name.clone(), ty.clone())).collect(),
            text: text.to_owned(),
        };
        let known = self.compiled.lock().get(&snippet).cloned();
        let class = match known {
            Some(class) => class,
            None => {
                let class_file = self.client.compile(&snippet)?;
                let number = self.compiled_count.fetch_add(1, Ordering::Relaxed);
                let class = inject::define(runner, &frame.class, &class_file, number, |helper| {
                    self.client.compile_helper(helper, &frame.class.name)
                })?;
                self.compiled.lock().insert(snippet, class.clone());
                class
            }
        };
        let locals: Vec<_> = typed.iter().map(|(l, _)| *l).collect();
        inject::call(runner, &class, frame.this, &frame.values(&self.vm, &locals)?)
    }
}

/// How long something may run that the user has asked for.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long the texts of a list of variables may take together.
const SHOWING: Duration = Duration::from_millis(1500);

fn location(ty: &Type, method: &Method, index: u64) -> CodeLocation {
    CodeLocation {
        type_tag: ty.kind,
        class: ty.id,
        method: method.id,
        index,
    }
}

#[derive(Default)]
struct Locations {
    plain: Vec<CodeLocation>,
    lambdas: Vec<CodeLocation>,
}

impl Locations {
    fn in_scope(self, scope: LineScope) -> Vec<Only> {
        let list = match scope {
            // A line inside of a lambda belongs to nothing else.
            LineScope::Line if self.plain.is_empty() => self.lambdas,
            LineScope::Line => self.plain,
            LineScope::Lambdas => self.lambdas,
            LineScope::All => [self.plain, self.lambdas].concat(),
        };
        list.into_iter().map(Only::Location).collect()
    }
}

/// `Ljava/util/Map<TK;[I>;` as it is written in Java. `None` for types without
/// a name.
pub fn source_type(signature: &str) -> Option<String> {
    let mut rest = signature;
    let name = read_type(&mut rest)?;
    rest.is_empty().then_some(name)
}

fn read_type(rest: &mut &str) -> Option<String> {
    let first = rest.chars().next()?;
    *rest = &rest[first.len_utf8()..];
    Some(match first {
        '[' => read_type(rest)? + "[]",
        'T' => {
            let (name, after) = rest.split_once(';')?;
            *rest = after;
            name.to_owned()
        }
        'L' => {
            let mut out = String::new();
            loop {
                let end = rest.find(['<', ';', '.'])?;
                for part in rest[..end].replace('/', ".").split('$') {
                    // Anonymous and local classes.
                    if part.is_empty() || part.starts_with(|c: char| c.is_ascii_digit()) {
                        return None;
                    }
                    if !out.is_empty() {
                        out.push('.');
                    }
                    out.push_str(part);
                }
                let mut after = rest[end..].chars().next()?;
                *rest = &rest[end + 1..];
                if after == '<' {
                    let mut arguments = Vec::new();
                    while !rest.starts_with('>') {
                        let bound = rest.chars().next()?;
                        arguments.push(match bound {
                            '*' => {
                                *rest = &rest[1..];
                                "?".to_owned()
                            }
                            '+' => {
                                *rest = &rest[1..];
                                format!("? extends {}", read_type(rest)?)
                            }
                            '-' => {
                                *rest = &rest[1..];
                                format!("? super {}", read_type(rest)?)
                            }
                            _ => read_type(rest)?,
                        });
                    }
                    out.push_str(&format!("<{}>", arguments.join(", ")));
                    after = rest[1..].chars().next()?;
                    *rest = &rest[2..];
                }
                if after == ';' {
                    break out;
                }
            }
        }
        primitive => {
            let name = crate::vm::type_name(primitive.encode_utf8(&mut [0; 4]));
            (name.len() > 1).then_some(name)?
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_over_a_callback_checks_library_frames_even_without_line_numbers() {
        assert_eq!(Step::Over.past_unmapped(true), None);
        assert_eq!(Step::Over.past_unmapped(false), Some(OUT));
        assert_eq!(Step::Out.past_unmapped(true), Some(OUT));
        assert_eq!(Step::Into.past_unmapped(true), Some(INTO));
        assert_eq!(Step::ForceInto.past_unmapped(false), Some(INTO));
    }

    #[test]
    fn types_as_they_are_written() {
        let write = |s: &str| source_type(s);
        assert_eq!(write("I").unwrap(), "int");
        assert_eq!(write("[[Ljava/lang/String;").unwrap(), "java.lang.String[][]");
        assert_eq!(write("Lshop/Order$Item;").unwrap(), "shop.Order.Item");
        assert_eq!(
            write("Ljava/util/Map<TK;Ljava/util/List<+Lshop/Order;>;>;").unwrap(),
            "java.util.Map<K, java.util.List<? extends shop.Order>>"
        );
        assert_eq!(write("Lx/Outer<TT;>.Inner<*>;").unwrap(), "x.Outer<T>.Inner<?>");
        assert_eq!(
            write("Ljava/util/function/Consumer<-[I>;").unwrap(),
            "java.util.function.Consumer<? super int[]>"
        );
        assert_eq!(write("Lshop/Order$1;"), None);
        assert_eq!(write("Lshop/Order$1Local;"), None);
        assert_eq!(write("Ljava/util/List<"), None);
    }

    #[test]
    fn a_place_covers_the_whole_file() {
        let place = Place::Line {
            types: vec!["shop.Order".into()],
            line: 3,
            scope: LineScope::Line,
        };
        assert!(place.concerns("shop.Order") && place.concerns("shop.Order$Item$1"));
        assert!(!place.concerns("shop.OrderService") && !place.concerns("shop.Orde"));
    }
}
