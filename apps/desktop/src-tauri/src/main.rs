//! The window around the host. Everything of interest happens in
//! `sampan-host`; this passes calls in and events out.

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use parking_lot::Mutex;
use sampan_host::{Dirs, ErrorCode, Event, Host, HostError};
use serde_json::Value;
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::menu::{AboutMetadata, Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, RunEvent, State, Wry};

type Listener = Arc<Mutex<Option<Channel<Event>>>>;

#[tauri::command]
async fn call(host: State<'_, Host>, method: String, params: Value) -> Result<Value, HostError> {
    let host = host.inner().clone();
    tauri::async_runtime::spawn_blocking(move || host.call(&method, &params))
        .await
        .map_err(|e| HostError {
            code: ErrorCode::Io,
            message: e.to_string(),
            why: None,
        })?
}

/// The page sends a new channel whenever it is loaded.
#[tauri::command]
fn subscribe(listener: State<'_, Listener>, channel: Channel<Event>) {
    *listener.lock() = Some(channel);
}

/// `sampan .` opens the current folder.
#[tauri::command]
fn startup_folder() -> Option<String> {
    let folder = std::env::args().skip(1).find(|a| !a.starts_with('-'))?;
    std::fs::canonicalize(folder)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// The usual menu without the entries whose shortcuts the editor needs:
/// Undo, Redo and Close Window. Copy and paste only work if they are here.
fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let name = &app.package_info().name;
    let about = PredefinedMenuItem::about(app, None, Some(AboutMetadata::default()))?;
    let separator = || PredefinedMenuItem::separator(app);
    let application = Submenu::with_items(
        app,
        name,
        true,
        &[
            &about,
            &separator()?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &separator()?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&application, &edit, &window])
}

fn main() {
    if sampan_host::answered() {
        return;
    }
    let listener = Listener::default();
    let events = listener.clone();
    let host = Host::new(Dirs::for_user(), move |event: Event| {
        if let Some(channel) = &*events.lock() {
            let _ = channel.send(event);
        }
    });

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(host)
        .manage(listener)
        .invoke_handler(tauri::generate_handler![call, subscribe, startup_folder]);
    if cfg!(target_os = "macos") {
        builder = builder.menu(menu);
    }
    let app = builder
        .build(tauri::generate_context!())
        .expect("the app can be started");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Servers that were started must not outlive the IDE.
            app.state::<Host>().shut_down();
        }
    });
}
