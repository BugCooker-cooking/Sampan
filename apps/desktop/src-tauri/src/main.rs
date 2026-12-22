//! The window around the host. Everything of interest happens in
//! `sampan-host`; this passes calls in and events out.

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use parking_lot::Mutex;
use sampan_host::{Dirs, ErrorCode, Event, Host, HostError};
use serde_json::Value;
use std::collections::HashMap;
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

/// What the menu says, in the language of the page.
type Words = HashMap<String, String>;

/// The usual menu without the entries whose shortcuts the editor needs:
/// Undo, Redo and Close Window. Copy and paste only work if they are here.
fn menu(app: &AppHandle, words: &Words) -> tauri::Result<Menu<Wry>> {
    let word = |name: &str| words.get(name).map(String::as_str);
    let name = &app.package_info().name;
    let about = PredefinedMenuItem::about(app, word("about"), Some(AboutMetadata::default()))?;
    let separator = || PredefinedMenuItem::separator(app);
    let application = Submenu::with_items(
        app,
        name,
        true,
        &[
            &about,
            &separator()?,
            &PredefinedMenuItem::hide(app, word("hide"))?,
            &PredefinedMenuItem::hide_others(app, word("hideOthers"))?,
            &PredefinedMenuItem::show_all(app, word("showAll"))?,
            &separator()?,
            &PredefinedMenuItem::quit(app, word("quit"))?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        word("edit").unwrap_or("Edit"),
        true,
        &[
            &PredefinedMenuItem::cut(app, word("cut"))?,
            &PredefinedMenuItem::copy(app, word("copy"))?,
            &PredefinedMenuItem::paste(app, word("paste"))?,
            &PredefinedMenuItem::select_all(app, word("selectAll"))?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        word("window").unwrap_or("Window"),
        true,
        &[
            &PredefinedMenuItem::minimize(app, word("minimize"))?,
            &PredefinedMenuItem::fullscreen(app, word("fullscreen"))?,
        ],
    )?;
    Menu::with_items(app, &[&application, &edit, &window])
}

/// The page sends the words when it is loaded, and whenever its language changes.
#[tauri::command]
fn name_menu(app: AppHandle, words: Words) -> Result<(), String> {
    let named = menu(&app, &words).and_then(|menu| app.set_menu(menu));
    named.map(drop).map_err(|e| e.to_string())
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
    })
    .with_desktop_companion();
    // Preview sessions never read or write the regular app’s credential store.

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(host)
        .manage(listener)
        .invoke_handler(tauri::generate_handler![
            call,
            subscribe,
            startup_folder,
            name_menu
        ]);
    if cfg!(target_os = "macos") {
        builder = builder.menu(|app| menu(app, &Words::new()));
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
