//! Serves the user interface and the host API to a browser on this computer.
//!
//! Anyone who can call the API can run programs, so the server listens on the
//! loopback address only, wants a token, and turns away requests that come
//! from other web pages.

use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use parking_lot::Mutex;
use sampan_host::{Dirs, Event, Host, HostError};
use serde::Deserialize;
use std::convert::Infallible;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::UnboundedReceiverStream;

type Clients = Arc<Mutex<Vec<UnboundedSender<Arc<str>>>>>;

#[derive(Clone)]
struct App {
    host: Host,
    clients: Clients,
    token: Arc<str>,
    address: Arc<str>,
    web: Arc<Path>,
}

#[derive(Deserialize)]
struct Call {
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

impl App {
    /// A page on another site can send requests here, but it cannot hide where
    /// they come from: the browser sets `Origin` and `Host`.
    fn is_local(&self, headers: &HeaderMap) -> bool {
        let text = |name| {
            headers
                .get(name)
                .and_then(|v: &header::HeaderValue| v.to_str().ok())
        };
        let host = text(header::HOST).is_some_and(|h| h == &*self.address);
        let origin = text(header::ORIGIN).is_none_or(|o| o.strip_prefix("http://") == Some(&self.address));
        host && origin
    }
}

async fn call(State(app): State<App>, headers: HeaderMap, Json(request): Json<Call>) -> Response {
    let token = headers.get("x-sampan-token").and_then(|t| t.to_str().ok());
    if token != Some(&app.token) || !app.is_local(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let host = app.host.clone();
    let result = tokio::task::spawn_blocking(move || host.call(&request.method, &request.params)).await;
    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(error)) => (StatusCode::UNPROCESSABLE_ENTITY, Json::<HostError>(error)).into_response(),
        Err(panic) => (StatusCode::INTERNAL_SERVER_ERROR, panic.to_string()).into_response(),
    }
}

async fn events(State(app): State<App>, headers: HeaderMap, Query(query): Query<Token>) -> Response {
    // `EventSource` cannot send headers, so the token is in the address.
    if *query.token != *app.token || !app.is_local(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (send, receive) = unbounded_channel();
    app.clients.lock().push(send);
    let stream =
        UnboundedReceiverStream::new(receive).map(|e| Ok::<_, Infallible>(SseEvent::default().data(&*e)));
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

async fn asset(State(app): State<App>, headers: HeaderMap, uri: Uri) -> Response {
    if !app.is_local(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = Path::new(uri.path().trim_start_matches('/'));
    if !path.components().all(|c| matches!(c, Component::Normal(_))) && !path.as_os_str().is_empty() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let file = if path.as_os_str().is_empty() {
        app.web.join("index.html")
    } else {
        app.web.join(path)
    };
    let kind = match file.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    };
    match tokio::task::spawn_blocking(move || std::fs::read(file)).await {
        Ok(Ok(bytes)) => ([(header::CONTENT_TYPE, kind)], Bytes::from(bytes)).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn option(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() -> std::io::Result<()> {
    if sampan_host::answered() {
        return Ok(());
    }
    serve()
}

#[tokio::main]
async fn serve() -> std::io::Result<()> {
    let web = option("--web").map_or_else(|| PathBuf::from("apps/desktop/dist"), PathBuf::from);
    let dirs = match option("--data") {
        Some(dir) => Dirs {
            data: Path::new(&dir).join("data"),
            cache: Path::new(&dir).join("cache"),
        },
        None => Dirs::for_user(),
    };
    let clients: Clients = Arc::default();
    let listeners = clients.clone();
    let host = Host::new(dirs, move |event: Event| {
        if let Ok(json) = serde_json::to_string(&event) {
            let json: Arc<str> = json.into();
            listeners.lock().retain(|c| c.send(json.clone()).is_ok());
        }
    });

    let port = option("--port").and_then(|p| p.parse().ok()).unwrap_or(0u16);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let address: Arc<str> = listener.local_addr()?.to_string().into();
    let token: Arc<str> = option("--token").unwrap_or_else(random_token).into();
    println!("http://{address}/?token={token}");

    let app = App {
        host: host.clone(),
        clients,
        token,
        address,
        web: web.into(),
    };
    let routes = Router::new()
        .route("/api/call", post(call))
        .route("/api/events", get(events))
        .fallback(asset)
        .with_state(app);
    // A Windows parent cannot send Ctrl+C with ChildProcess.kill. Closing
    // its pipe gives the host time to stop JDBC, PTYs and other child processes.
    let parent = async {
        let (done, wait) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            let _ = done.send(());
        });
        let _ = wait.await;
    };
    tokio::select! {
        result = axum::serve(listener, routes) => result?,
        _ = tokio::signal::ctrl_c() => {}
        _ = parent, if std::env::args().any(|arg| arg == "--exit-on-stdin-close") => {}
    }
    host.shut_down();
    Ok(())
}

fn random_token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has a source of randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
