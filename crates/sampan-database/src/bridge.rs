//! The program that has the drivers in it, and how to talk to it.
//!
//! Its source is in `bridge/`, and it is compiled with the JDK of the project.
//! It is a small JVM that only exists while somebody works with a database. It
//! reads requests from its standard input, and ends when that is closed, so it
//! never outlives the IDE. Passwords travel the same way and are in no command
//! line.

use crate::rows::{Answer, Cell, Field, Outcome, Rows, Sense};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

pub const SOURCES: [(&str, &str); 6] = [
    ("Main", include_str!("../bridge/Main.java")),
    ("Wire", include_str!("../bridge/Wire.java")),
    ("Request", include_str!("../bridge/Request.java")),
    ("Reply", include_str!("../bridge/Reply.java")),
    ("Session", include_str!("../bridge/Session.java")),
    ("Cells", include_str!("../bridge/Cells.java")),
];
pub const MAIN: &str = "sampan.database.Main";

/// A small JVM that starts quickly.
pub const OPTIONS: [&str; 5] = [
    "-Xmx256m",
    "-XX:+UseSerialGC",
    "-XX:TieredStopAtLevel=1",
    "-Djava.awt.headless=true",
    "-Dfile.encoding=UTF-8",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The database has refused it.
    Failed,
    Cancelled,
    /// The connection is no longer there.
    Gone,
    /// It was closed while nobody used it, and nothing was sent yet.
    Stale,
    /// The driver cannot be used.
    Driver,
    /// A change meant for one row would have hit `code` rows. `position` is its number.
    Count,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.text())]
pub struct Failure {
    pub why: Why,
    /// The SQLSTATE, such as `42S02`.
    pub state: String,
    /// The number the database has for it.
    pub code: i32,
    /// The character of the statement that is wrong, counted from 1, or 0.
    pub position: usize,
    pub message: String,
    /// What is behind it, if that says more.
    pub cause: String,
}

impl Failure {
    pub fn new(why: Why, message: impl Into<String>) -> Self {
        Failure {
            why,
            state: String::new(),
            code: 0,
            position: 0,
            message: message.into(),
            cause: String::new(),
        }
    }

    /// Drivers explain themselves at length. What matters comes first, and the
    /// reason is often only in the cause: `Connection refused`.
    fn text(&self) -> String {
        let message = self.message.trim();
        let first = message.split("\n\n").next().unwrap_or(message).trim();
        let cause = self.cause.trim().lines().next().unwrap_or("");
        if cause.is_empty() || first.contains(cause) {
            first.to_owned()
        } else {
            format!("{}: {cause}", first.trim_end_matches(['.', ':']))
        }
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// What it takes to connect.
#[derive(Debug, Clone, Default)]
pub struct Opening {
    /// The jar with the driver first.
    pub jars: Vec<PathBuf>,
    /// The class of the driver, if it is known.
    pub driver: String,
    pub url: String,
    pub properties: Vec<(String, String)>,
    pub read_only: bool,
}

/// Who answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub product: String,
    pub version: String,
    pub driver: String,
    pub driver_version: String,
    pub user: String,
    pub catalog: String,
    pub schema: String,
}

/// How a value is handed to the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Text,
    Integer,
    Decimal,
    Real,
    Flag,
    Date,
    Timestamp,
    /// The server makes of the text what the column needs.
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub how: How,
    pub jdbc_type: i32,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub sql: String,
    pub values: Vec<Value>,
    /// Read at most so many rows, characters of a text, bytes of something else,
    /// and bytes in all. 0 is everything.
    pub rows: u32,
    pub text: u32,
    pub bytes: u32,
    pub total: u32,
    /// See [`crate::Kind::streaming`].
    pub fetch: i32,
    pub in_transaction: bool,
    /// It only returns rows, so the server can stop early.
    pub is_query: bool,
}

/// A statement that changes exactly one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub sql: String,
    pub values: Vec<Value>,
}

/// What can be asked about the structure of a database, as JDBC has it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Question<'q> {
    /// `tables`, `columns`, `primary`…, see `Session.java`.
    pub what: &'q str,
    pub catalog: Option<&'q str>,
    pub schema: Option<&'q str>,
    pub name: Option<&'q str>,
    pub kinds: &'q [&'q str],
}

/// A piece of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// In microseconds.
    Took(u64),
    Fields(Vec<Field>),
    Row(Vec<Cell>),
    End {
        more: bool,
    },
    Count(u64),
    Note(String),
}

// ---- bytes -----------------------------------------------------------------

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn int(&mut self, value: i32) -> &mut Self {
        self.0.extend(value.to_be_bytes());
        self
    }

    fn flag(&mut self, value: bool) -> &mut Self {
        self.0.push(value.into());
        self
    }

    fn maybe(&mut self, text: Option<&str>) -> &mut Self {
        let Some(text) = text else { return self.int(-1) };
        self.int(text.len() as i32);
        self.0.extend(text.as_bytes());
        self
    }

    fn text(&mut self, text: &str) -> &mut Self {
        self.maybe(Some(text))
    }

    fn values(&mut self, values: &[Value]) -> &mut Self {
        self.int(values.len() as i32);
        for value in values {
            self.0.push(match value.how {
                How::Text => b's',
                How::Integer => b'i',
                How::Decimal => b'd',
                How::Real => b'f',
                How::Flag => b'b',
                How::Date => b'y',
                How::Timestamp => b't',
                How::Any => b'o',
            });
            self.int(value.jdbc_type).maybe(value.text.as_deref());
        }
        self
    }
}

struct Reader<'b>(&'b [u8]);

impl<'b> Reader<'b> {
    fn take(&mut self, length: usize) -> Option<&'b [u8]> {
        let (head, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn int(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'b [u8]> {
        let length = self.int()?;
        self.take(length.try_into().ok()?)
    }

    fn text(&mut self) -> Option<String> {
        Some(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    /// The pieces of an answer. A row is only complete with the fields before it.
    fn item(&mut self, width: &mut usize) -> Option<Item> {
        Some(match self.byte()? {
            b'T' => Item::Took(self.long()?.try_into().unwrap_or(0)),
            b'S' => {
                *width = self.int()?.try_into().ok()?;
                let fields: Option<Vec<Field>> = (0..*width).map(|_| self.field()).collect();
                Item::Fields(fields?)
            }
            b'r' => {
                let cells: Option<Vec<Cell>> = (0..*width).map(|_| self.cell()).collect();
                Item::Row(cells?)
            }
            b'e' => Item::End {
                more: self.byte()? != 0,
            },
            b'C' => Item::Count(self.long()?.try_into().unwrap_or(0)),
            b'W' => Item::Note(self.text()?),
            _ => return None,
        })
    }

    fn field(&mut self) -> Option<Field> {
        let (label, name, table) = (self.text()?, self.text()?, self.text()?);
        let (schema, catalog) = (self.text()?, self.text()?);
        let (jdbc_type, type_name) = (self.int()?, self.text()?);
        Some(Field {
            label,
            name,
            table,
            schema: if schema.is_empty() { catalog } else { schema },
            sense: Sense::of(jdbc_type, &type_name),
            jdbc_type,
            type_name,
            precision: self.int()?,
            scale: self.int()?,
        })
    }

    fn cell(&mut self) -> Option<Cell> {
        Some(match self.byte()? {
            b'0' => Cell::Nothing,
            b't' => Cell::Text(self.text()?),
            b'c' => {
                let length = self.long()?.try_into().ok();
                Cell::Cut {
                    text: self.text()?,
                    length,
                }
            }
            b'b' => {
                let size = self.long()?.try_into().ok()?;
                let hex = self.bytes()?.iter().map(|b| format!("{b:02X}")).collect();
                Cell::Binary { hex, size }
            }
            b'!' => Cell::Bad { error: self.text()? },
            _ => return None,
        })
    }
}

fn failure(body: &[u8]) -> Option<Failure> {
    let mut r = Reader(body);
    let why = match r.byte()? {
        1 => Why::Cancelled,
        2 => Why::Gone,
        3 => Why::Driver,
        4 => Why::Count,
        5 => Why::Stale,
        _ => Why::Failed,
    };
    Some(Failure {
        why,
        state: r.text()?,
        code: r.int()?,
        position: r.int()?.try_into().unwrap_or(0),
        message: r.text()?,
        cause: r.text()?,
    })
}

fn garbled() -> Failure {
    Failure::new(Why::Gone, "the answer makes no sense")
}

// ---- the program -----------------------------------------------------------

struct Frame {
    what: u8,
    body: Vec<u8>,
}

/// Who waits for which answer. Nobody can once the program has ended.
type Waiting = Arc<Mutex<Option<HashMap<u32, Sender<Frame>>>>>;

pub struct Bridge {
    child: Mutex<Child>,
    input: Mutex<Option<ChildStdin>>,
    waiting: Waiting,
    /// The last it has written to its standard error.
    said: Arc<Mutex<String>>,
    next: AtomicU32,
}

impl Bridge {
    /// Starts the program. The command has everything but the pipes.
    pub fn start(mut command: Command) -> std::io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (input, output, errors) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let said = Arc::new(Mutex::new(String::new()));
        if let Some(output) = output {
            let waiting = waiting.clone();
            std::thread::spawn(move || {
                let mut output = BufReader::with_capacity(1 << 16, output);
                while let Some((request, frame)) = read_frame(&mut output) {
                    let mut waiting = waiting.lock();
                    let Some(waiting) = waiting.as_mut() else { break };
                    let is_last = frame.what != b'R';
                    if let Some(sender) = waiting.get(&request) {
                        let _ = sender.send(frame);
                    }
                    if is_last {
                        waiting.remove(&request);
                    }
                }
                // Whoever still waits learns that nothing will come.
                *waiting.lock() = None;
            });
        }
        if let Some(mut errors) = errors {
            let said = said.clone();
            std::thread::spawn(move || {
                let mut buffer = [0; 4096];
                while let Ok(length @ 1..) = errors.read(&mut buffer) {
                    let mut said = said.lock();
                    said.push_str(&String::from_utf8_lossy(&buffer[..length]));
                    let spare = said.len().saturating_sub(8192);
                    let spare = (spare..said.len())
                        .find(|i| said.is_char_boundary(*i))
                        .unwrap_or(0);
                    said.drain(..spare);
                }
            });
        }
        Ok(Bridge {
            child: Mutex::new(child),
            input: Mutex::new(input),
            waiting,
            said,
            next: AtomicU32::new(1),
        })
    }

    /// Ends the program, and with it everything that is still running there.
    pub fn stop(&self) {
        *self.input.lock() = None;
    }

    pub fn is_alive(&self) -> bool {
        self.waiting.lock().is_some()
    }

    fn over(&self) -> Failure {
        let said = self.said.lock();
        let last = said.trim().lines().next_back().unwrap_or("").trim().to_owned();
        Failure {
            cause: last,
            ..Failure::new(Why::Gone, "the program with the driver has ended")
        }
    }

    fn send(&self, what: u8, session: &str, write: impl FnOnce(&mut Writer)) -> Result<Receiver<Frame>> {
        let request = self.next.fetch_add(1, Ordering::Relaxed);
        let mut body = Writer::default();
        body.int(request as i32);
        body.0.push(what);
        body.text(session);
        write(&mut body);
        let (sender, receiver) = channel();
        match self.waiting.lock().as_mut() {
            Some(waiting) => waiting.insert(request, sender),
            None => return Err(self.over()),
        };
        let mut input = self.input.lock();
        let written = input.as_mut().map(|input| {
            input.write_all(&(body.0.len() as i32).to_be_bytes())?;
            input.write_all(&body.0)?;
            input.flush()
        });
        match written {
            Some(Ok(())) => Ok(receiver),
            _ => Err(self.over()),
        }
    }

    /// Hands over every part of an answer, and at last the rest.
    fn wait(&self, receiver: &Receiver<Frame>, mut part: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        loop {
            let frame = receiver.recv().map_err(|_| self.over())?;
            match frame.what {
                b'E' => return Err(failure(&frame.body).unwrap_or_else(garbled)),
                what => {
                    part(&frame.body)?;
                    if what == b'D' {
                        return Ok(());
                    }
                }
            }
        }
    }

    fn do_it(&self, what: u8, session: &str, write: impl FnOnce(&mut Writer)) -> Result<()> {
        let receiver = self.send(what, session, write)?;
        self.wait(&receiver, |_| Ok(()))
    }

    /// Connects. Every session needs a name of its own.
    pub fn open(&self, session: &str, how: &Opening) -> Result<About> {
        let opened = self.try_to_open(session, how);
        if opened.is_err() {
            // Otherwise it would stay there without a connection.
            let _ = self.close(session);
        }
        opened
    }

    fn try_to_open(&self, session: &str, how: &Opening) -> Result<About> {
        let receiver = self.send(b'O', session, |w| {
            w.int(how.jars.len() as i32);
            for jar in &how.jars {
                w.text(&jar.to_string_lossy());
            }
            w.text(&how.driver).text(&how.url);
            w.int(how.properties.len() as i32);
            for (name, value) in &how.properties {
                w.text(name).text(value);
            }
            w.flag(how.read_only);
        })?;
        let mut about = None;
        self.wait(&receiver, |body| {
            let mut r = Reader(body);
            let mut next = || r.text().ok_or_else(garbled);
            about = Some(About {
                product: next()?,
                version: next()?,
                driver: next()?,
                driver_version: next()?,
                user: next()?,
                catalog: next()?,
                schema: next()?,
            });
            Ok(())
        })?;
        about.ok_or_else(garbled)
    }

    /// Runs a statement, and hands over the pieces of the answer as they come.
    /// It is stopped when `sink` does not want any more.
    pub fn stream(&self, session: &str, query: &Query, sink: &mut dyn FnMut(Item) -> bool) -> Result<()> {
        let receiver = self.send(b'X', session, |w| {
            w.text(&query.sql)
                .int(query.rows as i32)
                .int(query.text as i32)
                .int(query.bytes as i32)
                .int(query.total as i32)
                .int(query.fetch)
                .flag(query.is_query)
                .flag(query.in_transaction)
                .values(&query.values);
        })?;
        let (mut width, mut goes_on) = (0, true);
        self.wait(&receiver, |body| {
            let mut r = Reader(body);
            while goes_on && !r.0.is_empty() {
                goes_on = sink(r.item(&mut width).ok_or_else(garbled)?);
                if !goes_on {
                    // What is on its way still has to arrive.
                    self.send(b'C', session, |_| {})?;
                }
            }
            Ok(())
        })
    }

    pub fn execute(&self, session: &str, query: &Query) -> Result<Outcome> {
        let mut outcome = Outcome::default();
        self.stream(session, query, &mut |item| {
            match item {
                Item::Took(micros) => outcome.micros = micros,
                Item::Fields(fields) => outcome.answers.push(Answer::Rows(Rows {
                    fields,
                    ..Rows::default()
                })),
                Item::Row(row) => {
                    if let Some(Answer::Rows(rows)) = outcome.answers.last_mut() {
                        rows.rows.push(row);
                    }
                }
                Item::End { more } => {
                    if let Some(Answer::Rows(rows)) = outcome.answers.last_mut() {
                        rows.more = more;
                    }
                }
                Item::Count(count) => outcome.answers.push(Answer::Count { count }),
                Item::Note(note) => outcome.notes.push(note),
            }
            true
        })?;
        Ok(outcome)
    }

    /// Runs a query and returns its first rows.
    pub fn rows(&self, session: &str, sql: &str) -> Result<Rows> {
        let query = Query {
            sql: sql.to_owned(),
            is_query: true,
            ..Query::default()
        };
        let outcome = self.execute(session, &query)?;
        Ok(outcome
            .answers
            .into_iter()
            .find_map(|a| match a {
                Answer::Rows(rows) => Some(rows),
                Answer::Count { .. } => None,
            })
            .unwrap_or_default())
    }

    pub fn describe(&self, session: &str, question: Question) -> Result<Rows> {
        let receiver = self.send(b'M', session, |w| {
            w.text(question.what)
                .maybe(question.catalog)
                .maybe(question.schema)
                .maybe(question.name)
                .int(question.kinds.len() as i32);
            for kind in question.kinds {
                w.text(kind);
            }
        })?;
        let (mut width, mut rows) = (0, Rows::default());
        self.wait(&receiver, |body| {
            let mut r = Reader(body);
            while !r.0.is_empty() {
                match r.item(&mut width).ok_or_else(garbled)? {
                    Item::Fields(fields) => rows.fields = fields,
                    Item::Row(row) => rows.rows.push(row),
                    _ => {}
                }
            }
            Ok(())
        })?;
        Ok(rows)
    }

    /// Makes all of these changes, or none of them.
    pub fn change(&self, session: &str, changes: &[Change]) -> Result<()> {
        self.do_it(b'U', session, |w| {
            w.int(changes.len() as i32);
            for change in changes {
                w.text(&change.sql).values(&change.values);
            }
        })
    }

    /// `manual` starts to collect changes, `commit` and `rollback` decide on
    /// them, and `automatic` commits each one by itself again.
    pub fn transaction(&self, session: &str, what: &str) -> Result<()> {
        self.do_it(b'T', session, |w| {
            w.text(what);
        })
    }

    /// Stops the statement that is running. It fails then.
    pub fn cancel(&self, session: &str) -> Result<()> {
        self.do_it(b'C', session, |_| {})
    }

    /// Closes a connection. What was not committed is undone.
    pub fn close(&self, session: &str) -> Result<()> {
        self.do_it(b'Q', session, |_| {})
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // It ends by itself once nothing can come in any more.
        self.stop();
        let mut child = self.child.lock();
        let patience = Instant::now() + Duration::from_millis(500);
        while Instant::now() < patience {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A length, the number of the request, a letter, and the rest.
fn read_frame(input: &mut impl Read) -> Option<(u32, Frame)> {
    let mut head = [0; 9];
    input.read_exact(&mut head).ok()?;
    let mut r = Reader(&head);
    let length = usize::try_from(r.int()?).ok()?.checked_sub(5)?;
    let request = r.int()? as u32;
    let what = r.byte()?;
    let mut body = vec![0; length];
    input.read_exact(&mut body).ok()?;
    Some((request, Frame { what, body }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_say_what_matters() {
        let failure = |message: &str, cause: &str| {
            Failure {
                cause: cause.to_owned(),
                ..Failure::new(Why::Failed, message)
            }
            .to_string()
        };
        assert_eq!(
            failure(
                "Communications link failure\n\nThe last packet sent successfully to the server was 0 milliseconds ago.",
                "Connection refused"
            ),
            "Communications link failure: Connection refused"
        );
        assert_eq!(
            failure("Table 'a.b' doesn't exist", ""),
            "Table 'a.b' doesn't exist"
        );
        assert_eq!(
            failure("The connection attempt failed.", "no route\nat x"),
            "The connection attempt failed: no route"
        );
        assert_eq!(failure("it broke: why", "why"), "it broke: why");
    }

    #[test]
    fn half_an_answer_is_noticed() {
        let mut width = 0;
        let mut body = Writer::default();
        body.0.push(b'S');
        body.int(1);
        for text in ["id", "id", "t", "", "shop"] {
            body.text(text);
        }
        body.int(4).text("INT").int(10).int(0);
        body.0.extend(b"rt");
        body.text("42");
        let mut r = Reader(&body.0);
        let Some(Item::Fields(fields)) = r.item(&mut width) else {
            panic!()
        };
        assert_eq!(
            (fields[0].schema.as_str(), fields[0].sense),
            ("shop", Sense::Number)
        );
        assert_eq!(
            r.item(&mut width),
            Some(Item::Row(vec![Cell::Text("42".to_owned())]))
        );
        let mut cut = Reader(&body.0[..body.0.len() - 1]);
        assert!(cut.item(&mut width).is_some());
        assert_eq!(cut.item(&mut width), None);
    }
}
