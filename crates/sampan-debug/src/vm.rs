//! The connection to a running JVM, with the commands a debugger needs.

use crate::wire::*;
use crate::{Error, Result};
use parking_lot::{Mutex, RwLock};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Questions about the state of the JVM are answered at once, unless the
/// computer is very busy.
const ANSWER: Duration = Duration::from_secs(15);
/// How often a method that runs for the debugger is looked after.
const LOOK: Duration = Duration::from_millis(250);

pub mod modifier {
    pub const STATIC: u32 = 0x8;
    pub const BRIDGE: u32 = 0x40;
    pub const VARARGS: u32 = 0x80;
    pub const NATIVE: u32 = 0x100;
    pub const INTERFACE: u32 = 0x200;
    pub const ABSTRACT: u32 = 0x400;
    /// HotSpot reports this bit, others set the one in the class file.
    pub const SYNTHETIC: u32 = 0xf000_0000 | 0x1000;
}

pub const CLASS: u8 = 1;
pub const INTERFACE: u8 = 2;
pub const ARRAY: u8 = 3;

/// An error code, or 0, and the data.
type Reply = (u16, Vec<u8>);

struct Waiting {
    reply: Sender<Reply>,
    /// Set while the thread runs a method for the debugger.
    invoking: Option<ObjectId>,
    /// Nobody waits for the method any more.
    abandoned: bool,
}

/// What the listener passes on.
enum Raw {
    Events(Vec<u8>),
    Returned(ObjectId),
}

pub struct Vm {
    stream: Mutex<TcpStream>,
    next: AtomicU32,
    waiting: Mutex<HashMap<u32, Waiting>>,
    closed: AtomicBool,
    sizes: OnceLock<Sizes>,
    /// Threads that run a method for the debugger right now. Breakpoints they
    /// come across do not count.
    busy: Mutex<HashSet<ObjectId>>,
    /// Suspensions that were taken off a thread for a method that nobody waits
    /// for any more. They are put back when it returns.
    owed: Mutex<HashMap<ObjectId, u32>>,
    types: RwLock<HashMap<TypeId, Arc<Type>>>,
    code: RwLock<HashMap<(TypeId, MethodId), Arc<Code>>>,
}

/// What is known about a loaded type. Filled in when it is needed.
#[derive(Debug)]
pub struct Type {
    pub id: TypeId,
    pub kind: u8,
    /// `Lcom/acme/Order$Item;`
    pub signature: String,
    /// `com.acme.Order$Item`
    pub name: String,
    superclass: OnceLock<Option<TypeId>>,
    interfaces: OnceLock<Vec<TypeId>>,
    fields: OnceLock<Arc<[Field]>>,
    methods: OnceLock<Arc<[Method]>>,
    source: OnceLock<Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: FieldId,
    pub name: String,
    pub signature: String,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Method {
    pub id: MethodId,
    pub name: String,
    pub signature: String,
    pub flags: u32,
}

impl Field {
    pub fn is_static(&self) -> bool {
        self.flags & modifier::STATIC != 0
    }
}

impl Method {
    pub fn is_static(&self) -> bool {
        self.flags & modifier::STATIC != 0
    }

    pub fn is_synthetic(&self) -> bool {
        self.flags & modifier::SYNTHETIC != 0
    }

    pub fn is_lambda(&self) -> bool {
        self.name.starts_with("lambda$")
    }

    pub fn has_code(&self) -> bool {
        self.flags & (modifier::ABSTRACT | modifier::NATIVE) == 0
    }
}

/// The debug information of a method.
#[derive(Debug, Default)]
pub struct Code {
    /// Code index and line, counted from 1, in the order of the code.
    pub lines: Vec<(u64, u32)>,
    pub locals: Vec<LocalVariable>,
}

impl Code {
    pub fn line_at(&self, index: u64) -> Option<u32> {
        let mut entries: Vec<_> = self.lines.iter().filter(|(at, _)| *at <= index).collect();
        entries.sort_by_key(|(at, _)| *at);
        entries.last().map(|(_, line)| *line)
    }
}

#[derive(Debug, Clone)]
pub struct LocalVariable {
    pub name: String,
    pub signature: String,
    /// The type with its type arguments, if it has any.
    pub generic: String,
    pub slot: i32,
    pub parameter: bool,
    start: u64,
    length: u64,
}

impl LocalVariable {
    pub fn is_visible_at(&self, index: u64) -> bool {
        (self.start..self.start + self.length).contains(&index)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub id: FrameId,
    pub at: CodeLocation,
}

/// `Lcom/acme/Order;` to `com.acme.Order`, `[[I` to `int[][]`.
pub fn type_name(signature: &str) -> String {
    let element = signature.trim_start_matches('[');
    let dims = signature.len() - element.len();
    let name = match element.as_bytes().first() {
        Some(b'L') => element
            .trim_start_matches('L')
            .trim_end_matches(';')
            .replace('/', "."),
        Some(b'Z') => "boolean".into(),
        Some(b'B') => "byte".into(),
        Some(b'C') => "char".into(),
        Some(b'S') => "short".into(),
        Some(b'I') => "int".into(),
        Some(b'J') => "long".into(),
        Some(b'F') => "float".into(),
        Some(b'D') => "double".into(),
        Some(b'V') => "void".into(),
        _ => element.to_owned(),
    };
    name + &"[]".repeat(dims)
}

/// The other way round. Understands primitive names and arrays.
pub fn signature_of(name: &str) -> String {
    let element = name.trim_end_matches("[]");
    let dims = (name.len() - element.len()) / 2;
    let element = match element {
        "boolean" => "Z".to_owned(),
        "byte" => "B".to_owned(),
        "char" => "C".to_owned(),
        "short" => "S".to_owned(),
        "int" => "I".to_owned(),
        "long" => "J".to_owned(),
        "float" => "F".to_owned(),
        "double" => "D".to_owned(),
        "void" => "V".to_owned(),
        other => format!("L{};", other.replace('.', "/")),
    };
    "[".repeat(dims) + &element
}

/// Splits `(ILjava/lang/String;[J)V` into the parameters and the result.
pub fn split_signature(signature: &str) -> (Vec<&str>, &str) {
    let Some((params, result)) = signature.strip_prefix('(').and_then(|s| s.split_once(')')) else {
        return (Vec::new(), signature);
    };
    let mut list = Vec::new();
    let mut rest = params;
    while !rest.is_empty() {
        let element = rest.trim_start_matches('[');
        let dims = rest.len() - element.len();
        let length = if element.starts_with('L') {
            element.find(';').map_or(element.len(), |i| i + 1)
        } else {
            element.len().min(1)
        };
        let (one, more) = rest.split_at(dims + length);
        list.push(one);
        rest = more;
    }
    (list, result)
}

/// How a method is called.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// Finds the overriding method, as Java does.
    Virtual(ObjectId),
    /// Calls exactly this method, as `super.close()` does.
    Exact(ObjectId),
    Static,
    New,
}

/// A request for events. The JVM tests the conditions in this order.
pub enum Only {
    Location(CodeLocation),
    Class(TypeId),
    /// A name that may start or end with `*`.
    ClassNamed(String),
    NotClassNamed(String),
    Field(TypeId, FieldId),
    Exception {
        class: Option<TypeId>,
        caught: bool,
        uncaught: bool,
    },
    /// Into, over or out, one line at a time.
    Step(ObjectId, i32),
    /// Reports only one event.
    Once,
}

pub mod event {
    pub const STEP: u8 = 1;
    pub const BREAKPOINT: u8 = 2;
    pub const EXCEPTION: u8 = 4;
    pub const THREAD_START: u8 = 6;
    pub const THREAD_DEATH: u8 = 7;
    pub const CLASS_PREPARE: u8 = 8;
    pub const FIELD_ACCESS: u8 = 20;
    pub const FIELD_MODIFICATION: u8 = 21;
    pub const VM_START: u8 = 90;
    pub const VM_DEATH: u8 = 99;
}

/// Who stops when an event is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suspend {
    None = 0,
    Thread = 1,
    All = 2,
}

#[derive(Debug, Clone)]
pub struct EventSet {
    pub suspend: Suspend,
    pub events: Vec<VmEvent>,
}

#[derive(Debug, Clone)]
pub enum VmEvent {
    Start,
    Death,
    Step {
        request: i32,
        thread: ObjectId,
        at: CodeLocation,
    },
    Breakpoint {
        request: i32,
        thread: ObjectId,
        at: CodeLocation,
    },
    Exception {
        request: i32,
        thread: ObjectId,
        at: CodeLocation,
        exception: Value,
        caught_at: Option<CodeLocation>,
    },
    ClassPrepare {
        thread: ObjectId,
        class: TypeId,
        kind: u8,
        signature: String,
    },
    FieldModification {
        request: i32,
        thread: ObjectId,
        at: CodeLocation,
        object: Option<ObjectId>,
        new: Value,
    },
    /// A method that took longer than anyone wanted to wait for has ended. Its
    /// thread stands still again.
    Returned {
        thread: ObjectId,
    },
}

impl VmEvent {
    pub fn thread(&self) -> Option<ObjectId> {
        match self {
            VmEvent::Start | VmEvent::Death => None,
            VmEvent::Returned { thread }
            | VmEvent::Step { thread, .. }
            | VmEvent::Breakpoint { thread, .. }
            | VmEvent::Exception { thread, .. }
            | VmEvent::ClassPrepare { thread, .. }
            | VmEvent::FieldModification { thread, .. } => Some(*thread),
        }
    }
}

/// Events as they arrive. They are only read once the size of IDs is known.
pub struct Events {
    raw: Receiver<Raw>,
    vm: Arc<Vm>,
}

impl Iterator for Events {
    type Item = EventSet;

    /// Ends when the connection does.
    fn next(&mut self) -> Option<EventSet> {
        loop {
            match self.raw.recv().ok()? {
                Raw::Events(data) => {
                    if let Ok(set) = read_events(Reader::new(data, self.vm.sizes())) {
                        return Some(set);
                    }
                }
                Raw::Returned(thread) => {
                    return Some(EventSet {
                        suspend: Suspend::None,
                        events: vec![VmEvent::Returned { thread }],
                    });
                }
            }
        }
    }
}

fn read_events(mut r: Reader) -> Result<EventSet> {
    let suspend = match r.byte()? {
        0 => Suspend::None,
        1 => Suspend::Thread,
        _ => Suspend::All,
    };
    let mut events = Vec::new();
    for _ in 0..r.count()? {
        let kind = r.byte()?;
        let request = r.int()?;
        events.push(match kind {
            event::VM_START => {
                r.object()?;
                VmEvent::Start
            }
            event::VM_DEATH => VmEvent::Death,
            event::STEP => VmEvent::Step {
                request,
                thread: r.object()?,
                at: r.location()?,
            },
            event::BREAKPOINT => VmEvent::Breakpoint {
                request,
                thread: r.object()?,
                at: r.location()?,
            },
            event::EXCEPTION => VmEvent::Exception {
                request,
                thread: r.object()?,
                at: r.location()?,
                exception: r.value()?,
                caught_at: Some(r.location()?).filter(|at| at.class.0 != 0),
            },
            event::CLASS_PREPARE => {
                let (thread, kind) = (r.object()?, r.byte()?);
                let (class, signature) = (r.reference()?, r.text()?);
                r.int()?;
                VmEvent::ClassPrepare {
                    thread,
                    class,
                    kind,
                    signature,
                }
            }
            event::FIELD_MODIFICATION => {
                let (thread, at) = (r.object()?, r.location()?);
                r.byte()?;
                r.reference()?;
                r.field()?;
                VmEvent::FieldModification {
                    request,
                    thread,
                    at,
                    object: r.value()?.object(),
                    new: r.value()?,
                }
            }
            // The length of an unknown event is unknown as well.
            _ => return Err(Error::Malformed),
        });
    }
    Ok(EventSet { suspend, events })
}

impl Vm {
    /// Greets the JVM and starts to listen to it.
    pub fn connect(mut stream: TcpStream) -> Result<(Arc<Vm>, Events)> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(ANSWER))?;
        stream.write_all(HANDSHAKE)?;
        let mut answer = [0u8; HANDSHAKE.len()];
        stream.read_exact(&mut answer)?;
        if answer != *HANDSHAKE {
            return Err(Error::NoJvm);
        }
        stream.set_read_timeout(None)?;

        let reading = stream.try_clone()?;
        let vm = Arc::new(Vm {
            stream: Mutex::new(stream),
            next: AtomicU32::new(1),
            waiting: Mutex::default(),
            closed: AtomicBool::new(false),
            sizes: OnceLock::new(),
            busy: Mutex::default(),
            owed: Mutex::default(),
            types: RwLock::default(),
            code: RwLock::default(),
        });
        let (send, raw) = channel();
        let listener = vm.clone();
        std::thread::spawn(move || listener.listen(reading, &send));
        let mut r = vm.ask(1, 7, vm.out())?;
        let mut size = || -> Result<u8> {
            // A number of at most 8 bytes is all that fits into an ID here.
            u8::try_from(r.int()?)
                .ok()
                .filter(|n| (1..=8).contains(n))
                .ok_or(Error::Malformed)
        };
        let sizes = Sizes {
            field: size()?,
            method: size()?,
            object: size()?,
            reference: size()?,
            frame: size()?,
        };
        let _ = vm.sizes.set(sizes);
        Ok((vm.clone(), Events { raw, vm }))
    }

    fn listen(&self, mut stream: TcpStream, events: &Sender<Raw>) {
        while let Ok(packet) = Packet::read(&mut stream) {
            match packet {
                Packet::Reply { id, error, data } => {
                    let Some(waiting) = self.waiting.lock().remove(&id) else {
                        continue;
                    };
                    if let Some(thread) = waiting.invoking {
                        self.busy.lock().remove(&thread);
                        if waiting.abandoned {
                            let _ = events.send(Raw::Returned(thread));
                        }
                    }
                    let _ = waiting.reply.send((error, data));
                }
                Packet::Command {
                    set: 64,
                    command: 100,
                    data,
                } => {
                    let _ = events.send(Raw::Events(data));
                }
                Packet::Command { .. } => {}
            }
        }
        self.closed.store(true, Ordering::SeqCst);
        // Whoever still waits learns that there will be no answer.
        self.waiting.lock().clear();
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        let _ = self.stream.lock().shutdown(Shutdown::Both);
    }

    pub fn is_busy(&self, thread: ObjectId) -> bool {
        self.busy.lock().contains(&thread)
    }

    fn sizes(&self) -> Sizes {
        self.sizes.get().copied().unwrap_or_default()
    }

    fn out(&self) -> Writer {
        Writer::new(self.sizes())
    }

    fn send(
        &self,
        set: u8,
        command: u8,
        data: Writer,
        invoking: Option<ObjectId>,
    ) -> Result<(u32, Receiver<Reply>)> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, receive) = channel();
        let waiting = Waiting {
            reply,
            invoking,
            abandoned: false,
        };
        self.waiting.lock().insert(id, waiting);
        // Checked after the entry is made, so that it cannot wait forever.
        if self.is_closed() {
            self.waiting.lock().remove(&id);
            return Err(Error::Closed);
        }
        let mut stream = self.stream.lock();
        write_command(&mut *stream, id, set, command, &data.into_bytes()).map_err(|_| Error::Closed)?;
        Ok((id, receive))
    }

    fn ask_for(
        &self,
        set: u8,
        command: u8,
        data: Writer,
        patience: Duration,
        invoking: Option<ObjectId>,
    ) -> Result<Reader> {
        let (id, reply) = self.send(set, command, data, invoking)?;
        let deadline = Instant::now() + patience;
        let mut lifted = 0;
        let answer = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let wait = if invoking.is_some() { left.min(LOOK) } else { left };
            match reply.recv_timeout(wait) {
                Err(RecvTimeoutError::Timeout) if wait < left => {
                    if let Some(thread) = invoking {
                        lifted += self.lift(thread);
                    }
                }
                Err(RecvTimeoutError::Timeout) => match self.waiting.lock().get_mut(&id) {
                    Some(waiting) => {
                        waiting.abandoned = true;
                        if let Some(thread) = invoking.filter(|_| lifted > 0) {
                            *self.owed.lock().entry(thread).or_default() += lifted;
                        }
                        return Err(Error::Timeout);
                    }
                    // It has arrived at the last moment.
                    None => break reply.recv().map_err(|_| RecvTimeoutError::Disconnected),
                },
                other => break other,
            }
        };
        if let Some(thread) = invoking {
            for _ in 0..lifted {
                let _ = self.suspend_thread(thread);
            }
        }
        match answer {
            Ok((0, data)) => Ok(Reader::new(data, self.sizes())),
            Ok((code, _)) => Err(Error::Refused(code)),
            Err(_) => Err(Error::Closed),
        }
    }

    fn ask(&self, set: u8, command: u8, data: Writer) -> Result<Reader> {
        self.ask_for(set, command, data, ANSWER, None)
    }

    /// A method only runs in a thread that nothing else holds. An event in
    /// another thread that stops all threads can come just as this one is let
    /// go for the method, and then holds it again. The JVM looks at commands
    /// in order, so the count already includes letting it go for the method.
    fn lift(&self, thread: ObjectId) -> u32 {
        let is_held = self.suspend_count(thread).is_ok_and(|count| count > 0);
        u32::from(is_held && self.resume_thread(thread).is_ok())
    }

    /// The suspensions that a method which ran too long took off its thread.
    pub fn take_owed(&self, thread: ObjectId) -> u32 {
        self.owed.lock().remove(&thread).unwrap_or(0)
    }

    // ---- the whole machine -------------------------------------------------

    pub fn version(&self) -> Result<String> {
        let mut r = self.ask(1, 1, self.out())?;
        r.text()?;
        r.int()?;
        r.int()?;
        r.text()
    }

    pub fn suspend_all(&self) -> Result<()> {
        self.ask(1, 8, self.out()).map(drop)
    }

    pub fn resume_all(&self) -> Result<()> {
        self.ask(1, 9, self.out()).map(drop)
    }

    /// Removes all breakpoints, lets everything run and ends the connection.
    pub fn dispose(&self) {
        let _ = self.ask_for(1, 6, self.out(), Duration::from_secs(2), None);
        self.close();
    }

    pub fn threads(&self) -> Result<Vec<ObjectId>> {
        self.ask(1, 4, self.out())?.list(Reader::object)
    }

    pub fn new_string(&self, text: &str) -> Result<Value> {
        let id = self.ask(1, 11, self.out().text(text))?.object()?;
        Ok(Value::Object(tag::STRING, id))
    }

    /// Whether classes can be replaced at all.
    pub fn can_redefine(&self) -> Result<bool> {
        let mut r = self.ask(1, 17, self.out())?;
        for _ in 0..7 {
            r.boolean()?;
        }
        r.boolean()
    }

    /// Replaces the code of loaded classes, all or none of them.
    pub fn redefine(&self, classes: &[(TypeId, &[u8])]) -> Result<()> {
        let mut out = self.out().int(classes.len() as i32);
        for (id, bytes) in classes {
            out = out.reference(*id).int(bytes.len() as i32).bytes(bytes);
        }
        let result = self.ask_for(1, 18, out, Duration::from_secs(60), None).map(drop);
        self.forget_types();
        result
    }

    /// Methods of a class that was replaced have new IDs.
    fn forget_types(&self) {
        self.types.write().clear();
        self.code.write().clear();
    }

    // ---- types ----------------------------------------------------------------

    fn remember(&self, id: TypeId, kind: u8, signature: String) -> Arc<Type> {
        let mut types = self.types.write();
        types
            .entry(id)
            .or_insert_with(|| {
                Arc::new(Type {
                    id,
                    kind,
                    name: type_name(&signature),
                    signature,
                    superclass: OnceLock::new(),
                    interfaces: OnceLock::new(),
                    fields: OnceLock::new(),
                    methods: OnceLock::new(),
                    source: OnceLock::new(),
                })
            })
            .clone()
    }

    /// Takes over what an event says about a class.
    pub fn prepared(&self, id: TypeId, kind: u8, signature: String) -> Arc<Type> {
        self.remember(id, kind, signature)
    }

    pub fn type_of(&self, id: TypeId) -> Result<Arc<Type>> {
        if let Some(known) = self.types.read().get(&id) {
            return Ok(known.clone());
        }
        let signature = self.ask(2, 1, self.out().reference(id))?.text()?;
        let kind = if signature.starts_with('[') {
            ARRAY
        } else if self.ask(2, 3, self.out().reference(id))?.int()? as u32 & modifier::INTERFACE != 0 {
            INTERFACE
        } else {
            CLASS
        };
        Ok(self.remember(id, kind, signature))
    }

    /// The loaded types with a signature. Several class loaders can each have
    /// their own.
    pub fn loaded(&self, signature: &str) -> Result<Vec<Arc<Type>>> {
        let found = self
            .ask(1, 2, self.out().text(signature))?
            .list(|r| Ok((r.byte()?, r.reference()?, r.int()?)))?;
        Ok(found
            .into_iter()
            .map(|(kind, id, _)| self.remember(id, kind, signature.to_owned()))
            .collect())
    }

    /// All loaded types whose signature is wanted.
    pub fn all_loaded(&self, wanted: impl Fn(&str) -> bool) -> Result<Vec<Arc<Type>>> {
        let all = self
            .ask(1, 3, self.out())?
            .list(|r| Ok((r.byte()?, r.reference()?, r.text()?, r.int()?)))?;
        let found = all.into_iter().filter(|(_, _, signature, _)| wanted(signature));
        Ok(found
            .map(|(kind, id, signature, _)| self.remember(id, kind, signature))
            .collect())
    }

    pub fn superclass(&self, ty: &Type) -> Result<Option<Arc<Type>>> {
        let id = match ty.superclass.get() {
            Some(known) => *known,
            None => {
                let found = if ty.kind == CLASS {
                    Some(self.ask(3, 1, self.out().reference(ty.id))?.reference()?).filter(|id| id.0 != 0)
                } else {
                    None
                };
                *ty.superclass.get_or_init(|| found)
            }
        };
        id.map(|id| self.type_of(id)).transpose()
    }

    /// The interfaces a type names itself.
    pub fn interfaces(&self, ty: &Type) -> Result<Vec<Arc<Type>>> {
        let ids = match ty.interfaces.get() {
            Some(known) => known,
            None => {
                let found = if ty.kind == ARRAY {
                    Vec::new()
                } else {
                    self.ask(2, 10, self.out().reference(ty.id))?
                        .list(Reader::reference)?
                };
                ty.interfaces.get_or_init(|| found)
            }
        };
        ids.iter().map(|id| self.type_of(*id)).collect()
    }

    /// The type itself and everything above it, classes first.
    pub fn lineage(&self, ty: &Arc<Type>) -> Result<Vec<Arc<Type>>> {
        let mut out = vec![ty.clone()];
        while let Some(above) = self.superclass(&out[out.len() - 1])? {
            out.push(above);
        }
        let mut i = 0;
        while i < out.len() {
            for interface in self.interfaces(&out[i].clone())? {
                if !out.iter().any(|t| t.id == interface.id) {
                    out.push(interface);
                }
            }
            i += 1;
        }
        Ok(out)
    }

    pub fn fields(&self, ty: &Type) -> Result<Arc<[Field]>> {
        if let Some(known) = ty.fields.get() {
            return Ok(known.clone());
        }
        if ty.kind == ARRAY {
            return Ok(Arc::default());
        }
        let found = self.ask(2, 4, self.out().reference(ty.id))?.list(|r| {
            Ok(Field {
                id: r.field()?,
                name: r.text()?,
                signature: r.text()?,
                flags: r.int()? as u32,
            })
        })?;
        Ok(ty.fields.get_or_init(|| found.into()).clone())
    }

    pub fn methods(&self, ty: &Type) -> Result<Arc<[Method]>> {
        if let Some(known) = ty.methods.get() {
            return Ok(known.clone());
        }
        if ty.kind == ARRAY {
            return Ok(Arc::default());
        }
        let found = self.ask(2, 5, self.out().reference(ty.id))?.list(|r| {
            Ok(Method {
                id: r.method()?,
                name: r.text()?,
                signature: r.text()?,
                flags: r.int()? as u32,
            })
        })?;
        Ok(ty.methods.get_or_init(|| found.into()).clone())
    }

    pub fn method(&self, ty: &Type, id: MethodId) -> Result<Option<Method>> {
        Ok(self.methods(ty)?.iter().find(|m| m.id == id).cloned())
    }

    /// The name of the source file, without a folder.
    pub fn source_file(&self, ty: &Type) -> Result<Option<String>> {
        if let Some(known) = ty.source.get() {
            return Ok(known.clone());
        }
        let found = match self.ask(2, 7, self.out().reference(ty.id)) {
            Ok(mut r) => Some(r.text()?),
            Err(Error::Refused(_)) => None,
            Err(e) => return Err(e),
        };
        Ok(ty.source.get_or_init(|| found).clone())
    }

    /// 0 is the loader of the JDK's own classes.
    pub fn class_loader(&self, ty: TypeId) -> Result<ObjectId> {
        self.ask(2, 2, self.out().reference(ty))?.object()
    }

    pub fn class_object(&self, ty: TypeId) -> Result<Value> {
        let id = self.ask(2, 11, self.out().reference(ty))?.object()?;
        Ok(Value::Object(tag::CLASS_OBJECT, id))
    }

    /// The type a `java.lang.Class` stands for.
    pub fn reflected(&self, class: ObjectId) -> Result<TypeId> {
        let mut r = self.ask(17, 1, self.out().object(class))?;
        r.byte()?;
        r.reference()
    }

    /// Lines and local variables. Empty for code without debug information.
    pub fn code(&self, class: TypeId, method: MethodId) -> Result<Arc<Code>> {
        if method.is_obsolete() {
            // The JVM would not refuse the question but end at once.
            return Ok(Arc::default());
        }
        if let Some(known) = self.code.read().get(&(class, method)) {
            return Ok(known.clone());
        }
        let question = || self.out().reference(class).method(method);
        let lines = match self.ask(6, 1, question()) {
            Ok(mut r) => {
                r.long()?;
                r.long()?;
                r.list(|r| Ok((r.long()? as u64, r.int()? as u32)))?
            }
            Err(Error::Refused(_)) => Vec::new(),
            Err(e) => return Err(e),
        };
        let locals = match self.ask(6, 5, question()) {
            Ok(mut r) => {
                let words = r.int()?;
                r.list(|r| {
                    let start = r.long()? as u64;
                    let (name, signature, generic) = (r.text()?, r.text()?, r.text()?);
                    let (length, slot) = (r.int()? as u64, r.int()?);
                    Ok(LocalVariable {
                        name,
                        signature,
                        generic,
                        slot,
                        parameter: slot < words,
                        start,
                        length,
                    })
                })?
            }
            Err(Error::Refused(_)) => Vec::new(),
            Err(e) => return Err(e),
        };
        let code = Arc::new(Code { lines, locals });
        self.code.write().insert((class, method), code.clone());
        Ok(code)
    }

    // ---- objects -----------------------------------------------------------------

    pub fn class_of(&self, object: ObjectId) -> Result<Arc<Type>> {
        let mut r = self.ask(9, 1, self.out().object(object))?;
        r.byte()?;
        self.type_of(r.reference()?)
    }

    pub fn get_fields(&self, object: ObjectId, fields: &[FieldId]) -> Result<Vec<Value>> {
        self.get_values(9, 2, self.out().object(object), fields)
    }

    pub fn get_static(&self, ty: TypeId, fields: &[FieldId]) -> Result<Vec<Value>> {
        self.get_values(2, 6, self.out().reference(ty), fields)
    }

    fn get_values(&self, set: u8, command: u8, of: Writer, fields: &[FieldId]) -> Result<Vec<Value>> {
        if fields.is_empty() {
            return Ok(Vec::new());
        }
        let list = of.int(fields.len() as i32);
        let question = fields.iter().fold(list, |out, f| out.field(*f));
        self.ask(set, command, question)?.list(Reader::value)
    }

    pub fn set_field(&self, object: ObjectId, field: FieldId, value: Value) -> Result<()> {
        let question = self.out().object(object).int(1).field(field).untagged(value);
        self.ask(9, 3, question).map(drop)
    }

    pub fn set_static(&self, class: TypeId, field: FieldId, value: Value) -> Result<()> {
        let question = self.out().reference(class).int(1).field(field).untagged(value);
        self.ask(3, 2, question).map(drop)
    }

    pub fn text(&self, string: ObjectId) -> Result<String> {
        self.ask(10, 1, self.out().object(string))?.text()
    }

    pub fn array_length(&self, array: ObjectId) -> Result<i32> {
        self.ask(13, 1, self.out().object(array))?.int()
    }

    pub fn array_values(&self, array: ObjectId, from: i32, count: i32) -> Result<Vec<Value>> {
        if count <= 0 {
            return Ok(Vec::new());
        }
        let mut r = self.ask(13, 2, self.out().object(array).int(from).int(count))?;
        let tag = r.byte()?;
        let primitive = !matches!(
            tag,
            tag::ARRAY
                | tag::OBJECT
                | tag::STRING
                | tag::THREAD
                | tag::THREAD_GROUP
                | tag::CLASS_LOADER
                | tag::CLASS_OBJECT
        );
        r.list(|r| if primitive { r.untagged(tag) } else { r.value() })
    }

    pub fn set_array(&self, array: ObjectId, from: i32, values: &[Value]) -> Result<()> {
        let start = self.out().object(array).int(from).int(values.len() as i32);
        let question = values.iter().fold(start, |out, v| out.untagged(*v));
        self.ask(13, 3, question).map(drop)
    }

    pub fn new_array(&self, ty: TypeId, length: i32) -> Result<Value> {
        self.ask(4, 1, self.out().reference(ty).int(length))?.value()
    }

    /// Keeps the garbage collector away from an object, or no longer.
    pub fn pin(&self, object: ObjectId, keep: bool) -> Result<()> {
        let command = if keep { 7 } else { 8 };
        self.ask(9, command, self.out().object(object)).map(drop)
    }

    // ---- threads --------------------------------------------------------------------

    pub fn thread_name(&self, thread: ObjectId) -> Result<String> {
        self.ask(11, 1, self.out().object(thread))?.text()
    }

    /// The state of a thread, as in JVMTI: running, sleeping, waiting.
    pub fn thread_status(&self, thread: ObjectId) -> Result<i32> {
        self.ask(11, 4, self.out().object(thread))?.int()
    }

    pub fn suspend_thread(&self, thread: ObjectId) -> Result<()> {
        self.ask(11, 2, self.out().object(thread)).map(drop)
    }

    pub fn resume_thread(&self, thread: ObjectId) -> Result<()> {
        self.ask(11, 3, self.out().object(thread)).map(drop)
    }

    pub fn suspend_count(&self, thread: ObjectId) -> Result<i32> {
        self.ask(11, 12, self.out().object(thread))?.int()
    }

    pub fn frame_count(&self, thread: ObjectId) -> Result<i32> {
        self.ask(11, 7, self.out().object(thread))?.int()
    }

    /// The frames of a thread that stands still, the innermost first. A length
    /// of -1 means all that are left.
    pub fn frames(&self, thread: ObjectId, start: i32, length: i32) -> Result<Vec<Frame>> {
        self.ask(11, 6, self.out().object(thread).int(start).int(length))?
            .list(|r| {
                Ok(Frame {
                    id: r.frame()?,
                    at: r.location()?,
                })
            })
    }

    pub fn this(&self, thread: ObjectId, frame: FrameId) -> Result<Option<ObjectId>> {
        let question = self.out().object(thread).frame(frame);
        Ok(self.ask(16, 3, question)?.value()?.object())
    }

    pub fn get_locals(
        &self,
        thread: ObjectId,
        frame: FrameId,
        locals: &[&LocalVariable],
    ) -> Result<Vec<Value>> {
        if locals.is_empty() {
            return Ok(Vec::new());
        }
        let start = self.out().object(thread).frame(frame).int(locals.len() as i32);
        let question = locals.iter().fold(start, |out, l| {
            out.int(l.slot)
                .byte(l.signature.as_bytes().first().copied().unwrap_or(tag::OBJECT))
        });
        self.ask(16, 1, question)?.list(Reader::value)
    }

    pub fn set_local(&self, thread: ObjectId, frame: FrameId, slot: i32, value: Value) -> Result<()> {
        let question = self
            .out()
            .object(thread)
            .frame(frame)
            .int(1)
            .int(slot)
            .value(value);
        self.ask(16, 2, question).map(drop)
    }

    /// Takes a frame and all that are further in off the stack.
    pub fn pop_frames(&self, thread: ObjectId, frame: FrameId) -> Result<()> {
        self.ask(16, 4, self.out().object(thread).frame(frame)).map(drop)
    }

    // ---- calling methods --------------------------------------------------------------

    /// Runs a method in a thread that was stopped by an event, and waits for
    /// the result. The other threads stay where they are.
    pub fn invoke(
        &self,
        thread: ObjectId,
        class: &Type,
        method: MethodId,
        target: Target,
        args: &[Value],
        patience: Duration,
    ) -> Result<Value> {
        const ONLY_THIS_THREAD: i32 = 1;
        const EXACTLY_THIS_METHOD: i32 = 2;
        let call = |out: Writer, options: i32| {
            let list = out.int(args.len() as i32);
            args.iter().fold(list, |out, a| out.value(*a)).int(options)
        };
        let (set, command, data) = match target {
            Target::Virtual(object) | Target::Exact(object) => {
                let options = match target {
                    Target::Exact(_) => ONLY_THIS_THREAD | EXACTLY_THIS_METHOD,
                    _ => ONLY_THIS_THREAD,
                };
                let to = self
                    .out()
                    .object(object)
                    .object(thread)
                    .reference(class.id)
                    .method(method);
                (9, 6, call(to, options))
            }
            Target::Static | Target::New => {
                let to = self.out().reference(class.id).object(thread).method(method);
                let (set, command) = match target {
                    Target::New => (3, 4),
                    _ if class.kind == INTERFACE => (5, 1),
                    _ => (3, 3),
                };
                (set, command, call(to, ONLY_THIS_THREAD))
            }
        };
        self.busy.lock().insert(thread);
        let mut reply = self
            .ask_for(set, command, data, patience, Some(thread))
            .inspect_err(|e| {
                // After a timeout the method still runs; its reply ends this.
                if !matches!(e, Error::Timeout) {
                    self.busy.lock().remove(&thread);
                }
            })?;
        let result = reply.value()?;
        match reply.value()?.object() {
            Some(exception) => Err(Error::Thrown(exception)),
            None => Ok(result),
        }
    }

    // ---- events --------------------------------------------------------------------------

    pub fn request(&self, kind: u8, suspend: Suspend, only: &[Only]) -> Result<i32> {
        let start = self.out().byte(kind).byte(suspend as u8).int(only.len() as i32);
        let question = only.iter().fold(start, |out, o| match o {
            Only::Once => out.byte(1).int(1),
            Only::Class(id) => out.byte(4).reference(*id),
            Only::ClassNamed(name) => out.byte(5).text(name),
            Only::NotClassNamed(name) => out.byte(6).text(name),
            Only::Location(at) => out.byte(7).location(*at),
            Only::Exception {
                class,
                caught,
                uncaught,
            } => out
                .byte(8)
                .reference(class.unwrap_or_default())
                .boolean(*caught)
                .boolean(*uncaught),
            Only::Field(ty, field) => out.byte(9).reference(*ty).field(*field),
            Only::Step(thread, depth) => {
                const LINE: i32 = 1;
                out.byte(10).object(*thread).int(LINE).int(*depth)
            }
        });
        self.ask(15, 1, question)?.int()
    }

    pub fn cancel(&self, kind: u8, request: i32) -> Result<()> {
        self.ask(15, 2, self.out().byte(kind).int(request)).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures() {
        for (signature, name) in [
            ("Ljava/util/Map$Entry;", "java.util.Map$Entry"),
            ("[[I", "int[][]"),
            ("Z", "boolean"),
            ("[Lshop/Order;", "shop.Order[]"),
        ] {
            assert_eq!(type_name(signature), name);
            assert_eq!(signature_of(name), signature);
        }
        assert_eq!(
            split_signature("(I[[JLjava/lang/String;[Lx/Y;Z)V"),
            (vec!["I", "[[J", "Ljava/lang/String;", "[Lx/Y;", "Z"], "V")
        );
        assert_eq!(split_signature("()Lx/Y;"), (vec![], "Lx/Y;"));
    }

    #[test]
    fn lines_belong_to_the_code_before_the_next_one() {
        let code = Code {
            // javac writes the update of a `for` loop after its body.
            lines: vec![(0, 3), (12, 5), (8, 4), (20, 3)],
            locals: Vec::new(),
        };
        assert_eq!(code.line_at(0), Some(3));
        assert_eq!(code.line_at(9), Some(4));
        assert_eq!(code.line_at(19), Some(5));
        assert_eq!(code.line_at(99), Some(3));
    }
}
