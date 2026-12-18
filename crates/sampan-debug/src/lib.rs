//! A debugger for the JVM.
//!
//! It talks to the program through the Java Debug Wire Protocol, so no second
//! JVM is needed. [`vm`] is the protocol with types, [`eval`] works out Java
//! expressions inside of the program, [`show`] turns values into something to
//! look at, and [`session`] ties them together: breakpoints, steps and stops.
//!
//! What names in the source mean and which classes belong to the project is
//! asked through [`session::Client`].

pub mod eval;
pub mod inject;
pub mod session;
pub mod show;
pub mod vm;
pub mod wire;

use serde::Serialize;
use ts_rs::TS;
use wire::ObjectId;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("the program has ended")]
    Closed,
    #[error("the program does not answer")]
    Timeout,
    #[error("there is no JVM that waits for a debugger")]
    NoJvm,
    #[error("the JVM sent something that makes no sense")]
    Malformed,
    #[error("the JVM refused this: {}", refusal(*.0))]
    Refused(u16),
    /// A method that was called for the debugger has thrown this.
    #[error("an exception was thrown")]
    Thrown(ObjectId),
    #[error("{0}")]
    Io(String),
    #[error("{}: {}", .0.code_name(), .0.what)]
    Trouble(Trouble),
}

/// Why an expression has no value. The user interface has words for each code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Trouble {
    pub code: TroubleCode,
    /// What it is about: a name, a type or a message.
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TroubleCode {
    Syntax,
    UnknownName,
    UnknownType,
    NoField,
    NoMethod,
    /// A member of null was used.
    Null,
    /// The code has thrown an exception.
    Thrown,
    /// The types do not go together.
    Mismatch,
    DivisionByZero,
    OutOfBounds,
    /// Legal Java that the debugger cannot work out.
    Unsupported,
    /// What the compiler says about the expression.
    Compiler,
    /// The thread was not stopped by a breakpoint or step, so nothing can run.
    CannotRun,
    Timeout,
    /// The thread still runs something that took too long.
    Busy,
    /// The program has gone on since the question was asked.
    Gone,
    Ended,
    Internal,
}

impl Trouble {
    fn code_name(&self) -> String {
        format!("{:?}", self.code)
    }
}

impl Error {
    pub fn trouble(code: TroubleCode, what: impl Into<String>) -> Self {
        Error::Trouble(Trouble {
            code,
            what: what.into(),
        })
    }

    /// For the user. An exception should be described before this is called.
    pub fn into_trouble(self) -> Trouble {
        let (code, what) = match self {
            Error::Trouble(t) => return t,
            Error::Closed | Error::NoJvm => (TroubleCode::Ended, String::new()),
            Error::Timeout => (TroubleCode::Timeout, String::new()),
            // Not stopped, or not stopped by an event.
            Error::Refused(10 | 13) => (TroubleCode::CannotRun, String::new()),
            other => (TroubleCode::Internal, other.to_string()),
        };
        Trouble { code, what }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}

/// The errors of the protocol that can be met here.
pub fn refusal(code: u16) -> String {
    let known = match code {
        10 => "the thread has ended",
        13 => "the thread is running",
        20 => "the object no longer exists",
        21 => "the class no longer exists",
        22 => "the class is not ready yet",
        30 | 31 => "the frame no longer exists",
        32 => "the frame belongs to native code",
        34 => "the value has another type",
        60..=62 => "the class file is not valid",
        63 => "methods were added",
        64 => "fields were added, removed or changed",
        66 => "the superclass or the interfaces changed",
        67 => "methods were removed",
        68 => "the class file is too new for this JVM",
        70 => "the modifiers of the class changed",
        71 => "the modifiers of a method changed",
        79 => "the attributes of the class changed",
        99 => "it is not supported",
        101 => "there is no debug information",
        112 => "the program has ended",
        502 => "a method is still running in this thread",
        _ => return format!("error {code}"),
    };
    known.to_owned()
}
