//! Connections to databases.
//!
//! All of a project share one small JVM with the drivers in it. It is started
//! with the first connection, and ends when nothing was asked for a while. A
//! connected database is a set of sessions: one to look at its structure, one
//! for rows, and one for each console, so that a slow query holds up nothing
//! else. Servers close connections that nobody uses. Then a session is opened
//! again, and nobody notices unless there was something to lose.

use super::drivers::Wanted;
use super::sources::{DatabaseAbout, PasswordState, Source};
use crate::embedded::{self, Program};
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::project::Project;
use parking_lot::{Condvar, Mutex, RwLock};
use sampan_database::bridge::{self, Opening};
use sampan_database::structure::{Keys, Table};
use sampan_database::{Bridge, Failure, Inspector, Kind, Structure, Why, kind};
use sampan_toolchain::{Jdk, jdk};
use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Sessions that nobody has used for so long are closed.
const IDLE: Duration = Duration::from_secs(10 * 60);
const BROWSE: &str = "browse";

/// What can go wrong: on this side, or over there.
pub(super) enum Trouble {
    Host(HostError),
    Database(Failure),
}

impl From<HostError> for Trouble {
    fn from(e: HostError) -> Self {
        Trouble::Host(e)
    }
}

impl From<Failure> for Trouble {
    fn from(e: Failure) -> Self {
        Trouble::Database(e)
    }
}

impl From<Trouble> for HostError {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Host(e) => e,
            Trouble::Database(e) => {
                let code = match e.why {
                    Why::Cancelled => ErrorCode::Cancelled,
                    Why::Driver => ErrorCode::BadDriver,
                    _ => ErrorCode::Database,
                };
                HostError::new(code, e.to_string())
            }
        }
    }
}

#[derive(Default)]
pub struct Databases {
    bridge: Mutex<Option<Arc<Bridge>>>,
    open: Mutex<HashMap<String, Arc<Connection>>>,
    /// The exports that go on, and whether somebody wants them to end.
    pub(super) exports: Mutex<HashMap<u32, Arc<AtomicBool>>>,
    gates: Mutex<HashMap<String, Arc<Gate>>>,
    /// What is known without a connection.
    pub(super) memory: super::memory::Memory,
    pub(super) scripts: super::scripts::ScriptCache,
    pub(super) mappers: super::mappers::MapperCache,
    /// How many sessions there have been.
    count: AtomicU32,
}

/// Lets only one at a time connect to a database.
#[derive(Default)]
struct Gate {
    turn: Mutex<()>,
    /// How often it was disconnected, also because its settings have changed.
    closed: AtomicU64,
}

fn not_connected() -> HostError {
    HostError::new(ErrorCode::NotConnected, "not connected")
}

struct SessionState {
    used: Instant,
    /// How many wait for an answer.
    busy: u32,
    /// What names without a schema mean.
    schema: String,
    /// There are changes that nobody has committed.
    has_changes: bool,
    /// It has variables or the like that would be lost.
    is_special: bool,
}

pub(super) struct Session {
    name: String,
    bridge: Arc<Bridge>,
    state: Mutex<SessionState>,
}

pub(super) struct Connection {
    pub id: String,
    pub kind: Kind,
    pub read_only: bool,
    pub about: DatabaseAbout,
    /// The database one is in, where that is not the schema.
    catalog: String,
    opening: Opening,
    pub structure: RwLock<Structure>,
    keys: Mutex<HashMap<(String, String), Arc<Keys>>>,
    /// Nothing once it is closed. Whoever still has it cannot open any more.
    sessions: Mutex<Option<HashMap<String, Arc<Session>>>>,
    /// The sessions that collect changes until somebody commits them.
    manual: Mutex<HashSet<String>>,
    /// Held while a session is opened.
    gate: Mutex<()>,
    /// The schemas whose columns are known, or have been tried.
    whole: Mutex<HashSet<String>>,
    arrived: Condvar,
    /// Grows whenever something is forgotten. What was asked for before that is
    /// not worth keeping.
    generation: AtomicU64,
    /// The schemas that a statement has changed and nobody has read again.
    changed: Mutex<HashSet<String>>,
}

impl Databases {
    pub(super) fn connected(&self) -> HashMap<String, DatabaseAbout> {
        let open = self.open.lock();
        open.iter().map(|(id, c)| (id.clone(), c.about.clone())).collect()
    }

    pub(super) fn get(&self, id: &str) -> Result<Arc<Connection>> {
        self.open.lock().get(id).cloned().ok_or_else(not_connected)
    }

    /// No two sessions have the same name, so none can be taken for another.
    fn name(&self, what: &str) -> String {
        format!("{what}#{}", self.count.fetch_add(1, Ordering::Relaxed))
    }

    /// Ends all sessions of a database.
    pub(super) fn close(&self, id: &str) {
        if let Some(gate) = self.gates.lock().get(id) {
            // Whoever is connecting just now learns that it was in vain.
            gate.closed.fetch_add(1, Ordering::SeqCst);
        }
        let connection = self.open.lock().remove(id);
        if let Some(connection) = connection {
            connection.close();
        }
        self.stop_unused();
    }

    /// Ends the JVM if there is nobody who could talk to it.
    fn stop_unused(&self) {
        let unused = self.bridge.lock().take_if(|b| Arc::strong_count(b) == 1);
        // Others need not wait until it has ended.
        drop(unused);
    }

    /// Ends everything at once, also what is still running.
    pub fn close_all(&self) {
        for is_cancelled in self.exports.lock().values() {
            is_cancelled.store(true, Ordering::Relaxed);
        }
        for (_, connection) in self.open.lock().drain() {
            *connection.sessions.lock() = None;
        }
        if let Some(bridge) = self.bridge.lock().take() {
            bridge.stop();
        }
    }

    /// Closes what nobody has used for so long.
    fn tidy(&self, idle: Duration) {
        let open: Vec<Arc<Connection>> = self.open.lock().values().cloned().collect();
        for connection in open {
            let mut sessions = connection.sessions.lock();
            let Some(sessions) = sessions.as_mut() else {
                continue;
            };
            sessions.retain(|_, session| {
                let state = session.state.lock();
                let keeps =
                    state.busy > 0 || state.has_changes || state.is_special || state.used.elapsed() < idle;
                drop(state);
                if !keeps {
                    let _ = session.bridge.close(&session.name);
                }
                keeps
            });
        }
        self.stop_unused();
    }

    /// Looks after the connections from time to time, as long as the JVM runs.
    fn watch(self: &Arc<Self>, bridge: &Arc<Bridge>) {
        let (databases, bridge) = (Arc::downgrade(self), Arc::downgrade(bridge));
        std::thread::spawn(move || {
            while bridge.strong_count() > 0 {
                std::thread::sleep(Duration::from_secs(30));
                let Some(databases) = databases.upgrade() else {
                    return;
                };
                databases.tidy(IDLE);
            }
        });
    }
}

impl Session {
    fn new(name: String, bridge: Arc<Bridge>, schema: &str) -> Arc<Self> {
        Arc::new(Session {
            name,
            bridge,
            state: Mutex::new(SessionState {
                used: Instant::now(),
                busy: 0,
                schema: schema.to_owned(),
                has_changes: false,
                is_special: false,
            }),
        })
    }
}

/// A session that is not closed as long as somebody has this.
struct Busy(Arc<Session>);

impl Busy {
    fn new(session: Arc<Session>) -> Self {
        session.state.lock().busy += 1;
        Busy(session)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut state = self.0.state.lock();
        state.busy -= 1;
        state.used = Instant::now();
    }
}

/// What a session is, for whoever shows it.
pub(super) struct Standing {
    pub schema: String,
    pub is_manual: bool,
    pub has_changes: bool,
}

/// How a statement is sent.
pub(super) struct Errand<'e> {
    /// The session that does it.
    pub session: &'e str,
    /// What names without a schema mean. Empty is where one is after connecting.
    pub schema: &'e str,
    /// Doing it twice does no harm.
    pub is_repeatable: bool,
}

impl Connection {
    /// Ends all sessions, for good.
    fn close(&self) {
        let sessions = self.sessions.lock().take().unwrap_or_default();
        for session in sessions.into_values() {
            let _ = session.bridge.cancel(&session.name);
            let _ = session.bridge.close(&session.name);
        }
    }

    /// The session with this name, if it is open.
    fn known(&self, name: &str) -> Option<Arc<Session>> {
        self.sessions.lock().as_ref()?.get(name).cloned()
    }

    /// The session with this name, opened if it has to be.
    fn session(&self, project: &Project, name: &str) -> std::result::Result<Busy, Trouble> {
        let known = || -> std::result::Result<Option<Busy>, Trouble> {
            let mut sessions = self.sessions.lock();
            let sessions = sessions.as_mut().ok_or_else(not_connected)?;
            let Some(session) = sessions.get(name).cloned() else {
                return Ok(None);
            };
            if session.bridge.is_alive() {
                return Ok(Some(Busy::new(session)));
            }
            sessions.remove(name);
            if session.state.lock().has_changes {
                // Nobody should think that they are still there.
                return Err(Failure::new(Why::Gone, "the connection was lost").into());
            }
            Ok(None)
        };
        if let Some(session) = known()? {
            return Ok(session);
        }
        let _one_at_a_time = self.gate.lock();
        if let Some(session) = known()? {
            return Ok(session);
        }
        let full = project.databases.name(name);
        let bridge = project.database_bridge()?;
        bridge.open(&full, &self.opening)?;
        let session = Session::new(full, bridge, &self.about.home);
        let busy = Busy::new(session.clone());
        if self.manual.lock().contains(name)
            && let Err(failure) = session.bridge.transaction(&session.name, "manual")
        {
            let _ = session.bridge.close(&session.name);
            return Err(failure.into());
        }
        if let Some(sessions) = self.sessions.lock().as_mut() {
            sessions.insert(name.to_owned(), session);
            return Ok(busy);
        }
        // It was closed in the meantime.
        let _ = session.bridge.close(&session.name);
        Err(not_connected().into())
    }

    /// Forgets a session that is of no more use.
    fn give_up(&self, name: &str, session: &Arc<Session>) {
        if let Some(sessions) = self.sessions.lock().as_mut()
            && sessions
                .get(name)
                .is_some_and(|known| Arc::ptr_eq(known, session))
        {
            sessions.remove(name);
        }
        let _ = session.bridge.close(&session.name);
    }

    /// Makes names without a schema mean the ones in another schema.
    fn enter(&self, session: &Session, schema: &str) -> std::result::Result<(), Failure> {
        let schema = if schema.is_empty() {
            &self.about.home
        } else {
            schema
        };
        if session.state.lock().schema == schema {
            return Ok(());
        }
        if let Some(sql) = self.kind.enter(schema) {
            session.bridge.rows(&session.name, &sql)?;
        }
        schema.clone_into(&mut session.state.lock().schema);
        Ok(())
    }

    /// Does something in a session. If the server has closed the connection in
    /// the meantime, it is done again in a new one.
    pub fn run<T>(
        &self,
        project: &Project,
        errand: &Errand,
        work: impl Fn(&Bridge, &str) -> std::result::Result<T, Failure>,
    ) -> std::result::Result<T, Trouble> {
        let mut is_again = false;
        loop {
            let busy = self.session(project, errand.session)?;
            let session = &busy.0;
            let done = self
                .enter(session, errand.schema)
                .map_err(|e| (e, true))
                .and_then(|()| work(&session.bridge, &session.name).map_err(|e| (e, errand.is_repeatable)));
            match done {
                Ok(done) => return Ok(done),
                Err((failure, can_repeat)) => {
                    // Nothing was sent if it was found out before.
                    let can_repeat = can_repeat || failure.why == Why::Stale;
                    if !matches!(failure.why, Why::Gone | Why::Stale) {
                        return Err(failure.into());
                    }
                    let had_changes = session.state.lock().has_changes;
                    self.give_up(errand.session, session);
                    if is_again || !can_repeat || had_changes {
                        return Err(failure.into());
                    }
                    is_again = true;
                }
            }
        }
    }

    fn inspect<T>(
        &self,
        project: &Project,
        ask: impl Fn(&Inspector) -> std::result::Result<T, Failure>,
    ) -> std::result::Result<T, Trouble> {
        let errand = Errand {
            session: BROWSE,
            schema: "",
            is_repeatable: true,
        };
        self.run(project, &errand, |bridge, session| {
            ask(&Inspector {
                bridge,
                session,
                kind: self.kind,
                catalog: &self.catalog,
            })
        })
    }

    /// The tables of a schema. Those of most are only read when somebody looks.
    pub fn tables(&self, project: &Project, schema: &str) -> std::result::Result<Arc<Vec<Table>>, Trouble> {
        if let Some(known) = self.structure.read().tables.get(schema) {
            return Ok(known.clone());
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let tables = Arc::new(self.inspect(project, |i| i.tables(schema))?);
        let mut structure = self.structure.write();
        if self.generation.load(Ordering::SeqCst) != generation {
            return Ok(tables);
        }
        // Somebody else may have read them by now, and the columns too.
        let known = structure.tables.entry(schema.to_owned()).or_insert(tables);
        Ok(known.clone())
    }

    /// Reads the columns of all tables in a schema.
    fn read_columns(&self, project: &Project, schema: &str) -> std::result::Result<(), Trouble> {
        let generation = self.generation.load(Ordering::SeqCst);
        let tables = self.tables(project, schema)?;
        let found = self.inspect(project, |i| i.columns(schema, None));
        let is_old = || self.generation.load(Ordering::SeqCst) != generation;
        if let Ok(mut columns) = found {
            let mut whole: Vec<Table> = tables.as_ref().clone();
            for table in &mut whole {
                if let Some(columns) = columns.remove(&table.name) {
                    table.columns = columns;
                }
            }
            let mut structure = self.structure.write();
            if is_old() {
                return Ok(());
            }
            structure.tables.insert(schema.to_owned(), Arc::new(whole));
        }
        self.whole.lock().insert(schema.to_owned());
        self.arrived.notify_all();
        Ok(())
    }

    /// Whether the columns of a schema have been read.
    pub fn has_columns(&self, schema: &str) -> bool {
        self.whole.lock().contains(schema)
    }

    /// Waits a moment for the columns of a schema, or reads them.
    pub fn expect_columns(&self, project: &Project, schema: &str, is_coming: bool) {
        if !is_coming {
            let is_known = self.whole.lock().contains(schema);
            if !is_known && self.read_columns(project, schema).is_ok() {
                project.remember(self);
            }
            return;
        }
        let patience = Instant::now() + Duration::from_millis(1500);
        let mut whole = self.whole.lock();
        while !whole.contains(schema) {
            if self.arrived.wait_until(&mut whole, patience).timed_out() {
                return;
            }
        }
    }

    /// One table with its columns.
    pub fn table(&self, project: &Project, schema: &str, name: &str) -> std::result::Result<Table, Trouble> {
        let tables = self.tables(project, schema)?;
        let gone = || HostError::not_found(name);
        let mut table = tables.iter().find(|t| t.name == name).cloned().ok_or_else(gone)?;
        if table.columns.is_empty() {
            let mut found = self.inspect(project, |i| i.columns(schema, Some(name)))?;
            table.columns = found.remove(name).unwrap_or_default();
        }
        let keys = self.keys(project, schema, name)?;
        for column in &mut table.columns {
            column.key = keys.primary.contains(&column.name);
        }
        Ok(table)
    }

    pub fn keys(
        &self,
        project: &Project,
        schema: &str,
        table: &str,
    ) -> std::result::Result<Arc<Keys>, Trouble> {
        let key = (schema.to_owned(), table.to_owned());
        if let Some(known) = self.keys.lock().get(&key) {
            return Ok(known.clone());
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let keys = Arc::new(self.inspect(project, |i| i.keys(schema, table))?);
        let mut known = self.keys.lock();
        if self.generation.load(Ordering::SeqCst) == generation {
            known.insert(key, keys.clone());
        }
        Ok(keys)
    }

    /// Forgets what is known about a schema, or about all of them.
    pub fn forget(&self, schema: Option<&str>) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let is_meant = |name: &String| schema.is_none_or(|s| s == name);
        self.whole.lock().retain(|name| !is_meant(name));
        self.keys.lock().retain(|(name, _), _| !is_meant(name));
        self.structure.write().tables.retain(|name, _| !is_meant(name));
    }

    /// What is known, seen from one schema.
    pub fn structure_at(&self, schema: &str) -> Structure {
        let mut structure = self.structure.read().clone();
        if !schema.is_empty() && structure.home != schema {
            schema.clone_into(&mut structure.home);
            structure.links = Arc::default();
        }
        structure
    }

    /// What is known, with only those tables whose columns have been read.
    pub fn whole_structure(&self) -> Structure {
        let mut structure = self.structure.read().clone();
        let whole = self.whole.lock();
        structure.tables.retain(|schema, _| whole.contains(schema));
        structure
    }

    /// How a session stands, if there is one.
    pub fn standing(&self, session: &str) -> Standing {
        let known = self.known(session);
        let state = known.as_ref().map(|s| s.state.lock());
        Standing {
            schema: state
                .as_ref()
                .map_or_else(|| self.about.home.clone(), |s| s.schema.clone()),
            is_manual: self.manual.lock().contains(session),
            has_changes: state.as_ref().is_some_and(|s| s.has_changes),
        }
    }

    /// Remembers what a statement has done to its session.
    pub fn note(&self, session: &str, change: impl FnOnce(&mut Noted)) {
        let is_manual = self.manual.lock().contains(session);
        if let Some(session) = self.known(session) {
            let mut state = session.state.lock();
            let mut noted = Noted {
                schema: None,
                has_changes: state.has_changes,
                is_special: state.is_special,
            };
            change(&mut noted);
            state.has_changes = noted.has_changes && is_manual;
            state.is_special = noted.is_special;
            if let Some(schema) = noted.schema {
                state.schema = schema;
            }
        }
    }

    /// `manual`, `commit`, `rollback` or `automatic`.
    pub fn transaction(
        &self,
        project: &Project,
        session: &str,
        what: &str,
    ) -> std::result::Result<(), Trouble> {
        let schema = self.standing(session).schema;
        let errand = Errand {
            session,
            schema: &schema,
            is_repeatable: matches!(what, "manual" | "automatic"),
        };
        self.run(project, &errand, |bridge, name| bridge.transaction(name, what))?;
        match what {
            "manual" => drop(self.manual.lock().insert(session.to_owned())),
            "automatic" => drop(self.manual.lock().remove(session)),
            _ => {}
        }
        if let Some(session) = self.known(session) {
            session.state.lock().has_changes = false;
        }
        Ok(())
    }

    /// Whether a session has something that others do not see: changes that are
    /// not committed, variables, or temporary tables.
    pub fn is_special(&self, session: &str) -> bool {
        self.known(session).is_some_and(|s| {
            let state = s.state.lock();
            state.has_changes || state.is_special
        })
    }

    pub fn cancel(&self, session: &str) {
        if let Some(session) = self.known(session) {
            let _ = session.bridge.cancel(&session.name);
        }
    }

    /// Ends one session. What was not committed there is undone.
    pub fn release(&self, session: &str) {
        self.manual.lock().remove(session);
        let session = self.sessions.lock().as_mut().and_then(|all| all.remove(session));
        if let Some(session) = session {
            let _ = session.bridge.cancel(&session.name);
            let _ = session.bridge.close(&session.name);
        }
    }
}

pub(super) struct Noted {
    pub schema: Option<String>,
    pub has_changes: bool,
    pub is_special: bool,
}

/// Whether somebody has to say who they are, or do it again.
fn is_login(failure: &Failure) -> bool {
    const WORDS: [&str; 9] = [
        "password authentication failed",
        "no password was provided",
        "Access denied for user",
        "Invalid username or password",
        "Wrong user name or password",
        "Login failed for user",
        "invalid username/password",
        "用户名或密码",
        "用户名或口令",
    ];
    let code = failure.code;
    failure.state.starts_with("28")
        || matches!(code, 1017 | 1045 | 1698 | 18456)
        || code != 1044 && WORDS.iter().any(|w| failure.message.contains(w))
}

impl Project {
    /// The JDK that runs the drivers: the one of the project, or else any.
    fn database_jdk(&self) -> Result<Jdk> {
        self.jdk()
            .or_else(|e| jdk::choose(&self.shared.jdks(), None).cloned().ok_or(e))
    }

    /// The program with the drivers, started if it does not run.
    fn database_bridge(&self) -> Result<Arc<Bridge>> {
        let mut bridge = self.databases.bridge.lock();
        if let Some(running) = bridge.as_ref().filter(|b| b.is_alive()) {
            return Ok(running.clone());
        }
        let jdk = self.database_jdk()?;
        let cache = self.shared.dirs.cache.join("database");
        let program = Program {
            name: "bridge",
            sources: &bridge::SOURCES,
            jars: &[],
        };
        let classes = embedded::compile(&program, &jdk, &cache)?;
        let mut command = Command::new(jdk.java());
        command
            .args(bridge::OPTIONS)
            .arg(format!("-Duser.language={}", self.language()))
            .arg("-cp")
            .arg(classes)
            .arg(bridge::MAIN)
            // Some drivers leave files where they are started.
            .current_dir(&cache);
        crate::run::no_window(&mut command);
        let started = Arc::new(Bridge::start(command)?);
        *bridge = Some(started.clone());
        self.databases.watch(&started);
        Ok(started)
    }

    pub(super) fn wanted<'w>(&self, source: &'w Source) -> Wanted<'w> {
        Wanted {
            kind: source.view.kind,
            class: &source.view.driver,
            chosen: &source.view.jars,
            module: source.module,
            java: self.database_jdk().map_or(8, |jdk| jdk.major),
        }
    }

    /// Everything that the driver needs to connect.
    fn opening(&self, source: &Source, password: Option<String>) -> Result<Opening> {
        let view = &source.view;
        if !view.missing.is_empty() {
            return Err(HostError::new(ErrorCode::NoValue, view.missing.join(", ")));
        }
        let no_driver = || HostError::new(ErrorCode::NoDriver, view.kind.name());
        let driver = self.find_driver(&self.wanted(source)).ok_or_else(no_driver)?;
        let url = kind::plain(&view.url);
        let mut properties: Vec<(String, String)> = Vec::new();
        let mut set = |name: &str, value: &str| {
            properties.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            properties.push((name.to_owned(), value.to_owned()));
        };
        for (name, value) in view.kind.properties(&url) {
            set(name, value);
        }
        if view.read_only && view.kind == Kind::Sqlite {
            set("open_mode", "1");
        }
        if !view.user.is_empty() {
            set("user", &view.user);
        }
        if let Some(password) = &password {
            set("password", password);
        }
        for (name, value) in &view.properties {
            set(name, value);
        }
        // Only the class of the kind is sure to be in the jar that was found:
        // the configuration can name one that writes statements down.
        let is_known = view.kind != Kind::Other;
        Ok(Opening {
            jars: driver.jars,
            driver: if is_known {
                view.kind.driver().to_owned()
            } else {
                view.driver.clone()
            },
            url,
            properties,
            read_only: view.read_only,
        })
    }

    /// Connects once, only to see whether that works.
    pub(super) fn try_database(&self, source: &Source, password: Option<String>) -> Result<DatabaseAbout> {
        let opening = self.opening(source, password)?;
        let bridge = self.database_bridge()?;
        let name = self.databases.name("test");
        let opened = bridge.open(&name, &opening);
        let _ = bridge.close(&name);
        drop(bridge);
        self.databases.stop_unused();
        Ok(about(source.view.kind, opened.map_err(refused)?))
    }

    /// Connects to a database, with a password if one was typed.
    pub fn connect_database(
        self: &Arc<Self>,
        id: &str,
        mut password: Option<(String, bool)>,
    ) -> Result<DatabaseAbout> {
        let gates = &self.databases.gates;
        let gate = gates.lock().entry(id.to_owned()).or_default().clone();
        let _one_at_a_time = gate.turn.lock();
        loop {
            if let Ok(open) = self.databases.get(id) {
                return Ok(open.about.clone());
            }
            let closed = gate.closed.load(Ordering::SeqCst);
            let is_old = || gate.closed.load(Ordering::SeqCst) != closed;
            let typed = password.take();
            let connected = self.new_connection(id, typed.as_ref().map(|(typed, _)| typed.as_str()));
            if is_old() {
                // That was with settings that somebody has changed by now.
                connected.iter().for_each(|c| c.close());
                continue;
            }
            let connection = connected?;
            if let Some((typed, keep)) = typed {
                let keeps = self.shared.vault.put(&self.account(id), &typed, keep);
                self.keep_password(id, keeps)
                    .inspect_err(|_| connection.close())?;
            }
            let mut open = self.databases.open.lock();
            if is_old() {
                drop(open);
                connection.close();
                continue;
            }
            open.insert(id.to_owned(), connection.clone());
            drop(open);
            self.read_structure(&connection, &connection.about.home);
            return Ok(connection.about.clone());
        }
    }

    /// Connects to a database with the settings it has now.
    fn new_connection(&self, id: &str, typed: Option<&str>) -> Result<Arc<Connection>> {
        let source = self.source(id)?;
        let known = match typed {
            Some(typed) => Some(typed.to_owned()),
            None => self.password_of(&source),
        };
        if known.is_none() && source.view.password == PasswordState::Encrypted {
            return Err(HostError::new(ErrorCode::NeedsPassword, ""));
        }
        let opening = self.opening(&source, known)?;
        let kind = source.view.kind;
        let bridge = self.database_bridge()?;
        let full = self.databases.name(BROWSE);
        let found = bridge.open(&full, &opening).map_err(|failure| {
            // The next try asks again, also if the password was right once.
            if is_login(&failure) && typed.is_none() {
                self.shared.vault.forget(&self.account(id), false);
            }
            refused(failure)
        })?;
        let catalog = found.catalog.clone();
        let about = about(kind, found);
        let home = about.home.clone();
        let session = Session::new(full, bridge, &home);
        let connection = Arc::new(Connection {
            id: id.to_owned(),
            kind,
            read_only: source.view.read_only,
            about,
            catalog,
            opening,
            structure: RwLock::default(),
            keys: Mutex::default(),
            sessions: Mutex::new(Some(HashMap::from([(BROWSE.to_owned(), session)]))),
            manual: Mutex::default(),
            gate: Mutex::default(),
            whole: Mutex::default(),
            arrived: Condvar::new(),
            generation: AtomicU64::new(0),
            changed: Mutex::default(),
        });
        let schemas = connection.inspect(self, |i| i.schemas()).map_err(|trouble| {
            connection.close();
            HostError::from(trouble)
        })?;
        *connection.structure.write() = Structure {
            // Where nothing is chosen, all schemas are as far away.
            home,
            schemas,
            ..Structure::default()
        };
        Ok(connection)
    }

    fn keep_password(&self, id: &str, keeps: bool) -> Result<()> {
        self.change_databases(|d| {
            if let Some(saved) = d.sources.iter_mut().find(|s| s.id == id) {
                saved.keeps_password = keeps;
            } else if keeps {
                d.sources.push(super::sources::SourceSettings {
                    id: id.to_owned(),
                    keeps_password: true,
                    ..Default::default()
                });
            }
        })
    }

    /// Reads all columns of a schema while the user goes on.
    pub(super) fn read_structure(self: &Arc<Self>, connection: &Arc<Connection>, schema: &str) {
        let (project, connection, schema) = (self.clone(), connection.clone(), schema.to_owned());
        std::thread::spawn(move || {
            if connection.read_columns(&project, &schema).is_err() {
                return;
            }
            if schema == connection.about.home {
                let links = connection.inspect(&project, |i| Ok(i.links(&schema)));
                if let Ok(links) = links {
                    connection.structure.write().links = Arc::new(links);
                }
            }
            project.remember(&connection);
        });
    }

    /// Reads schemas again because they are different now.
    pub(super) fn structure_changed(self: &Arc<Self>, connection: &Arc<Connection>, schemas: Vec<String>) {
        for schema in &schemas {
            connection.forget(Some(schema));
        }
        {
            let mut changed = connection.changed.lock();
            let is_waiting = !changed.is_empty();
            changed.extend(schemas);
            if is_waiting {
                return;
            }
        }
        let (project, connection) = (self.clone(), connection.clone());
        std::thread::spawn(move || {
            // A script changes many things, one after the other.
            for _ in 0..12 {
                let generation = connection.generation.load(Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(200));
                if connection.generation.load(Ordering::SeqCst) == generation {
                    break;
                }
            }
            let changed = std::mem::take(&mut *connection.changed.lock());
            if let Ok(schemas) = connection.inspect(&project, |i| i.schemas()) {
                connection.structure.write().schemas = schemas;
            }
            for schema in changed {
                let _ = connection.tables(&project, &schema);
                project.shared.sink.send(Event::DatabaseChanged {
                    project: project.id,
                    source: connection.id.clone(),
                    schema: schema.clone(),
                });
                project.read_structure(&connection, &schema);
            }
        });
    }
}

fn refused(failure: Failure) -> HostError {
    if is_login(&failure) {
        HostError::new(ErrorCode::NeedsPassword, failure.to_string())
    } else {
        Trouble::from(failure).into()
    }
}

fn about(kind: Kind, found: bridge::About) -> DatabaseAbout {
    let home = match kind {
        Kind::Sqlite => String::new(),
        k if k.uses_catalogs() => found.catalog,
        k if k.is_oracle() && found.schema.is_empty() => found.user.to_uppercase(),
        _ => found.schema,
    };
    DatabaseAbout {
        product: found.product,
        version: found.version,
        driver: found.driver,
        driver_version: plain_version(&found.driver_version),
        user: found.user,
        home,
    }
}

/// The number in `mysql-connector-j-8.0.33 (Revision: 7d6b0800528b6b25c68b)`.
fn plain_version(text: &str) -> String {
    let word = text.split_whitespace().next().unwrap_or_default();
    let is_number = |at: usize| word[at..].starts_with(|c: char| c.is_ascii_digit());
    let after_names = word.match_indices('-').map(|(at, _)| at + 1);
    let start = std::iter::once(0).chain(after_names).find(|at| is_number(*at));
    start.map_or(text, |at| &word[at..]).to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::sources::SourceDraft;
    use super::*;
    use crate::{Dirs, Host};
    use sampan_database::kind::without_login;

    #[test]
    fn versions_are_plain_numbers() {
        assert_eq!(
            plain_version("mysql-connector-j-8.0.33 (Revision: 7d6b08)"),
            "8.0.33"
        );
        assert_eq!(
            plain_version("mysql-connector-java-5.1.49 ( Revision: ad86 )"),
            "5.1.49"
        );
        assert_eq!(plain_version("8.1.3.62 - 20230927"), "8.1.3.62");
        assert_eq!(plain_version("42.7.4"), "42.7.4");
        assert_eq!(plain_version("unknown"), "unknown");
        assert_eq!(plain_version(""), "");
    }

    struct Place {
        host: Host,
        project: Arc<Project>,
        draft: SourceDraft,
        _tmp: tempfile::TempDir,
    }

    /// Needs the MySQL that the other tests use, and its driver in `~/.m2`.
    fn mysql() -> Option<Place> {
        let url = std::env::var("SAMPAN_TEST_MYSQL").ok()?;
        let tmp = tempfile::tempdir().unwrap();
        let dirs = Dirs {
            data: tmp.path().join("data"),
            cache: tmp.path().join("cache"),
        };
        let host = Host::new(dirs, |_| {});
        let project = host.open_project(&tmp.path().to_string_lossy()).unwrap();
        let (url, user, password) = without_login(&url);
        let draft = SourceDraft {
            url,
            user: user.unwrap_or_default(),
            password,
            ..Default::default()
        };
        Some(Place {
            host,
            project,
            draft,
            _tmp: tmp,
        })
    }

    /// Somebody sees that the address is wrong while it is still being tried.
    #[test]
    fn new_settings_count_at_once() {
        let Some(Place {
            host, project, draft, ..
        }) = mysql()
        else {
            return;
        };
        // Takes calls, and says nothing.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let wrong = SourceDraft {
            url: format!("jdbc:mysql://127.0.0.1:{port}/shop"),
            ..draft.clone()
        };
        let id = project.save_database(wrong).unwrap();
        let connecting = {
            let (project, id) = (project.clone(), id.clone());
            std::thread::spawn(move || project.connect_database(&id, None))
        };
        let (call, _) = silent.accept().unwrap();
        let right = SourceDraft {
            id: id.clone(),
            read_only: true,
            ..draft
        };
        project.save_database(right).unwrap();
        drop((silent, call));
        assert_eq!(connecting.join().unwrap().unwrap().product, "MySQL");
        assert!(project.databases.get(&id).unwrap().read_only);
        host.shut_down();
    }

    #[test]
    fn what_is_idle_is_closed_and_opened_again() {
        let Some(Place {
            host, project, draft, ..
        }) = mysql()
        else {
            return;
        };
        let id = project.save_database(draft).unwrap();
        project.connect_database(&id, None).unwrap();
        let connection = project.databases.get(&id).unwrap();
        let ask = |session: &str| {
            let errand = Errand {
                session,
                schema: "",
                is_repeatable: true,
            };
            let found = connection.run(&project, &errand, |b, s| b.rows(s, "select connection_id()"));
            found.map_err(HostError::from)
        };
        let number = |session: &str| ask(session).unwrap().rows[0][0].text().unwrap().to_owned();
        let (a, b) = (number("a"), number("b"));
        connection.note("b", |n| n.is_special = true);
        project.databases.tidy(Duration::from_secs(60));
        assert_eq!((number("a"), number("b")), (a.clone(), b.clone()));
        // One of them has something that would be lost.
        project.databases.tidy(Duration::ZERO);
        assert!(project.databases.bridge.lock().is_some());
        assert_ne!(number("a"), a);
        assert_eq!(number("b"), b);
        connection.release("b");
        project.databases.tidy(Duration::ZERO);
        assert!(
            project.databases.bridge.lock().is_none(),
            "nobody needs the program"
        );
        number("a");

        // Nothing is repeated that was not committed.
        connection
            .transaction(&project, "a", "manual")
            .map_err(HostError::from)
            .unwrap();
        connection.note("a", |n| n.has_changes = true);
        project.databases.bridge.lock().take().unwrap().stop();
        std::thread::sleep(Duration::from_millis(500));
        let lost = connection
            .transaction(&project, "a", "commit")
            .map_err(HostError::from);
        assert_eq!(lost.unwrap_err().code, ErrorCode::Database);
        assert!(!connection.standing("a").has_changes);
        number("a");
        assert!(connection.standing("a").is_manual);

        // Whoever still has an old connection cannot get in the way of a new one.
        project.databases.close(&id);
        assert!(project.databases.bridge.lock().is_none());
        assert_eq!(ask("a").unwrap_err().code, ErrorCode::NotConnected);
        assert!(project.databases.bridge.lock().is_none());
        host.shut_down();
    }
}
