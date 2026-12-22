//! A separate, short-lived loopback endpoint. It has no Host, no RPC
//! forwarding, no file contents and no commands. The capability is passed
//! only through the environment of the terminal that requested it.

use super::{ActivityLocation, ActivityProgress, gone, snapshot};
use crate::{ErrorCode, HostError, Project, Result, files};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use tokio::sync::oneshot;

pub(super) struct Bridge {
    pub url: String,
    pub token: String,
    // Dropping the sender closes the listener and any live connections.
    _stop: oneshot::Sender<()>,
}

struct Access {
    address: String,
    authorization: String,
    project: Weak<Project>,
    session: u32,
}

impl Bridge {
    pub(super) fn start(project: &Arc<Project>, session: u32) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?.to_string();
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|e| HostError::new(ErrorCode::Io, e.to_string()))?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let access = Arc::new(Access {
            address: address.clone(),
            authorization: format!("Bearer {token}"),
            project: Arc::downgrade(project),
            session,
        });
        let routes = Router::new()
            .route("/mcp", post(mcp))
            .route("/open", post(open))
            .route("/progress", post(progress))
            .route("/context", post(context))
            .layer(DefaultBodyLimit::max(32 * 1024))
            .with_state(access);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        let listener = {
            let _entered = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let (stop, stopped) = oneshot::channel();
        std::thread::Builder::new()
            .name("sampan-agent".into())
            .spawn(move || {
                runtime.block_on(async {
                    tokio::select! {
                        _ = stopped => (),
                        _ = axum::serve(listener, routes) => (),
                    }
                });
            })?;
        Ok(Self {
            url: format!("http://{address}"),
            token,
            _stop: stop,
        })
    }
}

impl Access {
    fn accepts(&self, headers: &HeaderMap) -> bool {
        !headers.contains_key(header::ORIGIN)
            && headers
                .get(header::HOST)
                .is_some_and(|h| h == self.address.as_str())
            && headers
                .get(header::AUTHORIZATION)
                .is_some_and(|h| h == self.authorization.as_str())
    }

    fn call(&self, name: &str, arguments: &Value) -> Result<Value> {
        let project = self.project.upgrade().ok_or_else(gone)?;
        let mut book = project.activity.0.lock();
        let session = book.session(self.session)?;
        if session.bridge.is_none() {
            return Err(gone());
        }
        let state = &mut session.state;
        let result = match name {
            "open_file" => {
                let Open { path, line, column } = parse(arguments)?;
                if line == 0 || column == 0 || path.chars().any(char::is_control) {
                    return Err(invalid());
                }
                let path: PathBuf = project.root.join(path).components().collect();
                #[cfg(windows)]
                let path = crate::plain(path);
                let path = files::resolve(&project.root, path.to_str().ok_or_else(invalid)?)?;
                if path
                    .ancestors()
                    .take_while(|p| *p != project.root)
                    .any(|p| p.file_name().is_some_and(|s| s.eq_ignore_ascii_case(".git")))
                {
                    return Err(invalid());
                }
                let Some(text) = snapshot::text(&project.root, &path) else {
                    return Err(HostError::invalid(
                        "open_file can only display an existing project text file up to 1 MiB. Use your own editing tools to create or modify files.",
                    ));
                };
                let (line, column) = position(&text, line, column);
                state.location = Some(ActivityLocation {
                    path: path.to_string_lossy().into_owned(),
                    line,
                    column,
                    revision: state.revision + 1,
                });
                json!({"requested": true})
            }
            "report_progress" => {
                let Progress { message, step, total } = parse(arguments)?;
                let message = message.trim();
                if message.is_empty()
                    || message.chars().count() > 240
                    || message.chars().any(char::is_control)
                    || !matches!((step, total), (None, None))
                        && !matches!((step, total), (Some(n), Some(max)) if max > 0 && n <= max)
                {
                    return Err(invalid());
                }
                state.progress.insert(
                    0,
                    ActivityProgress {
                        message: message.to_owned(),
                        step,
                        total,
                    },
                );
                state.progress.truncate(12);
                json!({"reported": true})
            }
            "get_context" => {
                if arguments != &json!({}) {
                    return Err(invalid());
                }
                let location = state.shared.as_ref().and_then(|at| {
                    let relative = Path::new(&at.path).strip_prefix(&project.root).ok()?;
                    Some(json!({
                        "path": relative.to_string_lossy().replace('\\', "/"),
                        "startLine": at.start_line, "endLine": at.end_line,
                    }))
                });
                json!({ "location": location })
            }
            "tools/list" => Value::Null,
            _ => return Err(HostError::invalid("unknown tool")),
        };
        if !state.connected || matches!(name, "open_file" | "report_progress") {
            state.connected = true;
            state.revision += 1;
            session.publish(&project);
        }
        Ok(result)
    }
}

fn invalid() -> HostError {
    HostError::invalid("invalid arguments")
}

fn parse<T: serde::de::DeserializeOwned>(arguments: &Value) -> Result<T> {
    T::deserialize(arguments).map_err(|_| invalid())
}

fn one() -> u32 {
    1
}

fn position(text: &str, line: u32, column: u32) -> (u32, u32) {
    let (at, content) = text
        .split('\n')
        .take(line as usize)
        .enumerate()
        .last()
        .unwrap_or_default();
    let mut units = 1;
    for c in content.chars() {
        let next = units + c.len_utf16() as u32;
        if next > column {
            break;
        }
        units = next;
    }
    (at as u32 + 1, units)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    path: String,
    #[serde(default = "one")]
    line: u32,
    #[serde(default = "one")]
    column: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    message: String,
    step: Option<u32>,
    total: Option<u32>,
}

fn tools() -> Value {
    json!([
        {
            "name": "open_file",
            "description": "Show an existing project file in Sampan. This is navigation only. Use your own editing tools to write files, then open newly created files here. Use a project-relative path. Line and UTF-16 column start at 1. The user may pause following.",
            "annotations": {"destructiveHint": false, "openWorldHint": false},
            "inputSchema": {
                "type": "object", "additionalProperties": false, "required": ["path"],
                "properties": {
                    "path": {"type": "string"},
                    "line": {"type": "integer", "minimum": 1},
                    "column": {"type": "integer", "minimum": 1}
                }
            }
        },
        {
            "name": "report_progress",
            "description": "Tell the user about a milestone in Sampan. Use one short line. Optionally supply both the completed step count and total.",
            "annotations": {"destructiveHint": false, "openWorldHint": false},
            "inputSchema": {
                "type": "object", "additionalProperties": false, "required": ["message"],
                "properties": {
                    "message": {"type": "string", "minLength": 1, "maxLength": 240},
                    "step": {"type": "integer", "minimum": 0},
                    "total": {"type": "integer", "minimum": 1}
                }
            }
        },
        {
            "name": "get_context",
            "description": "Get the project-relative file path and inclusive, one-based line range explicitly shared by the user in Sampan, or null. No file contents.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        }
    ])
}

const CURRENT: &str = "2025-11-25";
const VERSIONS: &[&str] = &[CURRENT, "2025-06-18", "2025-03-26"];

/// Stateless Streamable HTTP. POST replies are JSON, without an SSE stream.
async fn mcp(State(access): State<Arc<Access>>, headers: HeaderMap, Json(request): Json<Value>) -> Response {
    if !access.accepts(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some(v) = headers.get("mcp-protocol-version")
        && !v.to_str().is_ok_and(|v| VERSIONS.contains(&v))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let id = &request["id"];
    let method = request["method"].as_str().unwrap_or_default();
    let params = &request["params"];
    let error = |code: i32, message: &str| {
        Json(json!({
            "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message }
        }))
        .into_response()
    };
    if request["jsonrpc"] != "2.0" || method.is_empty() {
        return error(-32600, "Invalid request");
    }
    if request.get("id").is_none() && method.starts_with("notifications/") {
        return StatusCode::ACCEPTED.into_response();
    }
    if !id.is_number() && !id.is_string() {
        return error(-32600, "Invalid request id");
    }
    let result = match method {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| VERSIONS.contains(v))
                .unwrap_or(CURRENT);
            json!({
                "protocolVersion": version, "capabilities": {"tools": {}},
                "serverInfo": {"name": "sampan", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Write files with your own editing tools. Use open_file to show an existing project file or a new file after creation. Use report_progress at milestones. get_context returns only a location the user chose to share."
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            if access.call("tools/list", &Value::Null).is_err() {
                return StatusCode::GONE.into_response();
            }
            json!({"tools": tools()})
        }
        "tools/call" => {
            let Some(name @ ("open_file" | "report_progress" | "get_context")) = params["name"].as_str()
            else {
                return error(-32602, "Unknown tool");
            };
            let empty = json!({});
            let result = access.call(name, params.get("arguments").unwrap_or(&empty));
            let failed = result.is_err();
            let text = result.map_or_else(|e| e.message, |value| value.to_string());
            json!({"content": [{"type": "text", "text": text}], "isError": failed})
        }
        _ => return error(-32601, "Method not found"),
    };
    Json(json!({"jsonrpc": "2.0", "id": id, "result": result})).into_response()
}

fn script(access: &Access, headers: HeaderMap, name: &str, args: Value) -> Response {
    if !access.accepts(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match access.call(name, &args) {
        Ok(value) => Json(value).into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, Json(e)).into_response(),
    }
}

async fn open(State(access): State<Arc<Access>>, headers: HeaderMap, Json(args): Json<Value>) -> Response {
    script(&access, headers, "open_file", args)
}

async fn context(State(access): State<Arc<Access>>, headers: HeaderMap, Json(args): Json<Value>) -> Response {
    script(&access, headers, "get_context", args)
}

async fn progress(
    State(access): State<Arc<Access>>,
    headers: HeaderMap,
    Json(args): Json<Value>,
) -> Response {
    script(&access, headers, "report_progress", args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_positions_use_one_based_utf16_and_stay_within_the_line() {
        assert_eq!(position("A\n\nB", 2, 5), (2, 1));
        assert_eq!(position("A\n\nB", u32::MAX, 9), (3, 2));
        assert_eq!(position("ab\n", 8, 3), (2, 1));
        assert_eq!(position("💡abc", 1, 2), (1, 1));
        assert_eq!(position("💡abc", 1, 3), (1, 3));
    }

    #[test]
    fn the_only_exposed_tools_are_for_communication() {
        let names: Vec<_> = tools()
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].clone())
            .collect();
        assert_eq!(names, ["open_file", "report_progress", "get_context"]);
    }
}
