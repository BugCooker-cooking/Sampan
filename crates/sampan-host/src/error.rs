use serde::Serialize;
use ts_rs::TS;

/// An error the user interface can show. `code` is stable; `message` is for
/// people.
#[derive(Debug, Clone, PartialEq, Serialize, thiserror::Error, TS)]
#[error("{message}")]
#[ts(export)]
pub struct HostError {
    pub code: ErrorCode,
    pub message: String,
    /// Why git has refused something.
    pub why: Option<sampan_git::Why>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ErrorCode {
    /// The request itself is wrong.
    Invalid,
    NotFound,
    /// The path is outside the project.
    Forbidden,
    /// It comes from a library, so it cannot be changed. The message is its name.
    InLibrary,
    /// There is no name where one should be.
    NoName,
    /// There is no class where one should be, or no method.
    NoClass,
    NoMethod,
    /// The code has mistakes that have to go first.
    Syntax,
    /// There is no expression where one should be, or no statement.
    NoExpression,
    NoStatement,
    /// Nobody knows what type something has.
    UnclearType,
    /// A value that is different from call to call.
    NotConstant,
    /// No statement can stand before this code.
    NoPlace,
    /// Code changes several variables that are needed later.
    SeveralResults,
    /// `return` or `break` would leave the code that gets its own method.
    JumpsOut,
    /// A variable gets more than one value. The message is its name.
    Reassigned,
    /// A lambda or an inner class uses a variable that would no longer be
    /// final. The message is its name.
    Captured,
    /// Instead of one object there would be a new one for each use.
    SeveralObjects,
    /// Only a constructor can give a final field its value.
    SetsFinal,
    /// The project is still being read.
    Loading,
    /// The file changed on disk since it was read.
    Conflict,
    /// There is no JDK that can do this.
    NoJdk,
    NoMaven,
    NoGradle,
    /// Artifacts have to be downloaded first.
    MissingDependencies,
    BuildFailed,
    /// There is nothing a breakpoint could stop at.
    NoCode,
    /// There are no tests where somebody has looked for them.
    NoTests,
    /// Nothing on the class path can run the tests.
    NoTestFramework,
    /// The program has gone on or has ended since the question was asked.
    Gone,
    NoGit,
    /// Git has refused something.
    Git,
    /// There is no driver for this database. The message is its name.
    NoDriver,
    /// There is a driver, but it does not work.
    BadDriver,
    /// The address has names without a value. The message has them.
    NoValue,
    /// The database wants to know who is there, or has not accepted it.
    NeedsPassword,
    NotConnected,
    /// The database has refused something, and the message is what it says.
    Database,
    /// Nothing can be changed with this connection.
    ReadOnly,
    /// A change would not have hit one row, but as many as the message says.
    /// Nothing was changed.
    NotOneRow,
    /// Somebody has stopped it.
    Cancelled,
    /// There is a file with this name already.
    Exists,
    Io,
}

pub type Result<T> = std::result::Result<T, HostError>;

impl HostError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        HostError {
            code,
            message: message.into(),
            why: None,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Invalid, message)
    }

    pub fn not_found(what: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::NotFound, format!("{what} does not exist"))
    }
}

impl From<sampan_git::Error> for HostError {
    fn from(e: sampan_git::Error) -> Self {
        let code = match e {
            sampan_git::Error::NoGit => ErrorCode::NoGit,
            sampan_git::Error::Io(_) => ErrorCode::Io,
            _ => ErrorCode::Git,
        };
        HostError {
            why: e.why(),
            ..HostError::new(code, e.to_string())
        }
    }
}

impl From<std::io::Error> for HostError {
    fn from(e: std::io::Error) -> Self {
        let code = if e.kind() == std::io::ErrorKind::NotFound {
            ErrorCode::NotFound
        } else {
            ErrorCode::Io
        };
        HostError::new(code, e.to_string())
    }
}
