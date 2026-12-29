//! The window around the host. Everything of interest happens in
//! `sampan-host`; this passes calls in and events out.

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use sampan_host::windows::{DesktopWindows, WindowAction};
use sampan_host::{Dirs, ErrorCode, Event, HostError};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use tauri::ipc::Channel;
use tauri::menu::{AboutMetadata, Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry};

fn io(error: impl std::fmt::Display) -> HostError {
    HostError::new(ErrorCode::Io, error.to_string())
}

fn create_window(app: &AppHandle, label: String) -> Result<(), HostError> {
    // Reuse the platform-specific frame, minimum size and drag/drop policy.
    let mut config = app.config().app.windows[0].clone();
    config.label = label;
    let builder = WebviewWindowBuilder::from_config(app, &config).map_err(io)?;
    #[cfg(windows)]
    let connect = app.state::<DesktopWindows>().prepare_window(&config.label)?;
    let built = builder.build().map_err(io);
    #[cfg(windows)]
    {
        let hwnd = built.as_ref().ok().map(|w| w.hwnd()).transpose();
        // Restore the UI thread's DPI hosting mode even on a failed build.
        connect(
            hwnd.as_ref()
                .ok()
                .and_then(|h| h.as_ref())
                .map_or(0, |h| h.0 as isize),
        );
        hwnd.map_err(io)?;
    }
    built.map(drop)
}

fn present(app: &AppHandle, action: WindowAction) -> Result<(), HostError> {
    match action {
        WindowAction::Focus(label) => {
            // A second click can arrive while creation is still queued. The new
            // window will be focused by the system as soon as it appears.
            if let Some(target) = app.get_webview_window(&label) {
                if target.is_minimized().map_err(io)? {
                    target.unminimize().map_err(io)?;
                }
                target.set_focus().map_err(io)?;
            }
            Ok(())
        }
        WindowAction::Create(label) => {
            // This runs from the async command's worker, never from a synchronous
            // WebView2 callback. Bracket native creation on the UI thread itself.
            let (send, receive) = std::sync::mpsc::channel();
            let ui = app.clone();
            app.run_on_main_thread(move || {
                let _ = send.send(create_window(&ui, label));
            })
            .map_err(io)?;
            receive.recv().map_err(io)?
        }
    }
}

#[tauri::command]
async fn call(
    window: WebviewWindow,
    windows: State<'_, DesktopWindows>,
    method: String,
    params: Value,
) -> Result<Value, HostError> {
    let windows = windows.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        windows.call(window.label(), &method, &params, |action| {
            present(window.app_handle(), action)
        })
    })
    .await
    .map_err(io)?
}

/// A reload only replaces the channel belonging to the calling window.
#[tauri::command]
fn subscribe(
    window: WebviewWindow,
    windows: State<'_, DesktopWindows>,
    channel: Channel<Event>,
) -> Result<(), HostError> {
    windows.subscribe(window.label(), move |event| {
        let _ = channel.send(event);
    })
}

#[tauri::command]
fn startup_folder(window: WebviewWindow, windows: State<'_, DesktopWindows>) -> Option<PathBuf> {
    windows.startup_folder(window.label())
}

/// Whether this is a release that can tell the next one from a forgery.
#[tauri::command]
fn can_update(app: AppHandle) -> bool {
    let updater = app.config().plugins.0.get("updater");
    let key = updater
        .and_then(|updater| updater.get("pubkey"))
        .and_then(Value::as_str);
    !cfg!(debug_assertions) && key.is_some_and(|key| !key.is_empty())
}

/// Starts the new version, after the host has stopped everything it runs.
#[tauri::command]
fn restart(app: AppHandle) {
    app.request_restart();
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
    let startup = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let windows = DesktopWindows::new(Dirs::for_user(), startup);
    #[cfg(windows)]
    let connect_window = windows.prepare_window("main").expect("main window");
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(windows)
        .invoke_handler(tauri::generate_handler![
            call,
            subscribe,
            startup_folder,
            name_menu,
            can_update,
            restart
        ]);
    #[cfg(windows)]
    {
        builder = builder.setup(move |app| {
            let main = app.get_webview_window("main").expect("main window");
            connect_window(main.hwnd()?.0 as isize);
            Ok(())
        });
    }
    if cfg!(target_os = "macos") {
        builder = builder.menu(|app| menu(app, &Words::new()));
    }
    let app = builder
        .build(tauri::generate_context!())
        .expect("the app can be started");
    app.run(|app, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Destroyed,
            ..
        } => {
            app.state::<DesktopWindows>().remove(&label);
        }
        RunEvent::Exit => app.state::<DesktopWindows>().shut_down(),
        _ => {}
    });
}
