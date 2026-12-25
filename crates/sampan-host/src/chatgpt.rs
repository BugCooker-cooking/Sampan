//! Borrow just the selected *local* desktop window for one active review.
//! No web client, IPC into ChatGPT, chat access, or arbitrary app/geometry RPC.
use crate::Project;
#[cfg(windows)]
pub(crate) mod windows;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Probe,
    Authorize,
    Attach,
    Check,
    /// Check the same lease while a Sampan dialog is in front of the client.
    Cover,
    Detach,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ChatPhase {
    Unsupported,
    Missing,
    Permission,
    Ready,
    Starting,
    Small,
    Space,
    Unavailable,
    Linked,
    Moved,
    Detached,
    RestoreFailed,
}

#[derive(Default)]
pub(crate) struct Portal {
    #[cfg(all(target_os = "macos", feature = "local-chat"))]
    native: macos::Portal,
    #[cfg(windows)]
    native: windows::Portal,
}

impl Portal {
    #[cfg(windows)]
    pub(crate) fn set_parent(&self, hwnd: isize) {
        self.native.set_parent(hwnd);
    }

    pub(crate) fn choose(
        &self,
        enabled: bool,
        project: &Project,
        clear: bool,
        title: &str,
    ) -> crate::Result<Option<Option<String>>> {
        #[cfg(windows)]
        if enabled && !project.is_closed() {
            return self.native.choose(project, clear, title);
        }
        let _ = (enabled, project, clear, title);
        Err(crate::HostError::invalid("desktop chooser unavailable"))
    }

    pub(crate) fn execute(
        &self,
        enabled: bool,
        project: &Project,
        session: u32,
        action: Action,
        app: &str,
    ) -> ChatPhase {
        if !enabled {
            return ChatPhase::Unsupported;
        }
        if app != "ChatGPT" && !(cfg!(windows) && matches!(app, "DeepSeek Harness" | "custom")) {
            return ChatPhase::Unsupported;
        }
        if session == 0 {
            return ChatPhase::Detached;
        }
        if action == Action::Detach {
            return self.dismiss(project.id, session);
        }
        if project.is_closed() || !project.activity.watching(session) {
            return ChatPhase::Detached;
        }
        #[cfg(all(target_os = "macos", feature = "local-chat"))]
        return self.native.execute(project, session, action);
        #[cfg(windows)]
        return self.native.execute(project, session, action, app);
        #[cfg(not(any(windows, all(target_os = "macos", feature = "local-chat"))))]
        ChatPhase::Unsupported
    }

    pub(crate) fn dismiss(&self, project: u32, session: u32) -> ChatPhase {
        #[cfg(any(windows, all(target_os = "macos", feature = "local-chat")))]
        return self.native.dismiss(project, session);
        #[cfg(not(any(windows, all(target_os = "macos", feature = "local-chat"))))]
        {
            let _ = (project, session);
            ChatPhase::Detached
        }
    }

    pub(crate) fn shutdown(&self) {
        #[cfg(any(windows, all(target_os = "macos", feature = "local-chat")))]
        self.native.shutdown();
    }
}

#[cfg(all(target_os = "macos", feature = "local-chat"))]
mod macos {
    use super::{Action, ChatPhase, Project};
    use parking_lot::{Condvar, Mutex};
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::Arc;
    use std::time::Duration;

    unsafe extern "C" {
        fn sampan_chat_probe(authorize: bool) -> i32;
        fn sampan_chat_request() -> *mut c_void;
        fn sampan_chat_cancel(request: *mut c_void);
        fn sampan_chat_forget(request: *mut c_void);
        fn sampan_chat_attach(request: *mut c_void, result: *mut *mut c_void) -> i32;
        fn sampan_chat_check(window: *mut c_void, covered: bool, request: *mut c_void) -> i32;
        fn sampan_chat_release(window: *mut c_void) -> i32;
    }

    fn phase(result: i32) -> ChatPhase {
        match result {
            1 => ChatPhase::Missing,
            2 => ChatPhase::Permission,
            3 => ChatPhase::Ready,
            4 => ChatPhase::Starting,
            5 => ChatPhase::Small,
            6 => ChatPhase::Space,
            8 => ChatPhase::Linked,
            9 => ChatPhase::Moved,
            10 => ChatPhase::Detached,
            11 => ChatPhase::RestoreFailed,
            _ => ChatPhase::Unavailable,
        }
    }
    fn probe(authorize: bool) -> ChatPhase {
        // SAFETY: no app data or pointers cross this boundary.
        phase(unsafe { sampan_chat_probe(authorize) })
    }

    // A request owns an atomic cancellation flag, never an AppKit window.
    // The main queue can retain its own copy until its activation block runs.
    struct Request(NonNull<c_void>);
    // SAFETY: the only shared mutation is an atomic cancellation setter.
    unsafe impl Send for Request {}
    unsafe impl Sync for Request {}

    impl Drop for Request {
        fn drop(&mut self) {
            // SAFETY: the creation reference is owned by this one Request.
            unsafe { sampan_chat_forget(self.0.as_ptr()) };
        }
    }

    struct Lease(Option<NonNull<c_void>>);
    // SAFETY: a Lease exclusively owns a retained AXUIElement and plain frame
    // data. It moves between workers but is never shared or accessed in parallel.
    unsafe impl Send for Lease {}

    impl Lease {
        fn open(request: &Request) -> Result<Self, ChatPhase> {
            let mut window = std::ptr::null_mut();
            // SAFETY: both arguments live through the call. Native code only
            // transfers an owning pointer after verifying the placement.
            let state = phase(unsafe { sampan_chat_attach(request.0.as_ptr(), &mut window) });
            NonNull::new(window).map(|ptr| Self(Some(ptr))).ok_or(state)
        }
        fn check(&mut self, covered: bool, request: &Request) -> ChatPhase {
            // SAFETY: exclusive access to the live handle; the caller retains the request.
            phase(unsafe { sampan_chat_check(self.0.unwrap().as_ptr(), covered, request.0.as_ptr()) })
        }
        fn finish(&mut self) -> ChatPhase {
            if let Some(window) = self.0.take() {
                // SAFETY: take transfers the retained reference exactly once.
                phase(unsafe { sampan_chat_release(window.as_ptr()) })
            } else {
                ChatPhase::Detached
            }
        }
    }
    impl Drop for Lease {
        fn drop(&mut self) {
            self.finish();
        }
    }

    struct Client {
        project: u32,
        session: u32,
        request: Arc<Request>,
        // None while a worker owns the lease during open/check/restore.
        window: Option<Lease>,
        cancelled: bool,
    }

    impl Client {
        fn matches(&self, project: u32, session: u32) -> bool {
            self.project == project && (session == 0 || self.session == session)
        }
        fn cancel(&mut self) {
            self.cancelled = true;
            // SAFETY: this only sets an atomic flag on a retained object.
            unsafe { sampan_chat_cancel(self.request.0.as_ptr()) };
        }
    }

    #[derive(Default)]
    pub(super) struct Portal {
        client: Mutex<Option<Client>>,
        idle: Condvar,
    }

    impl Portal {
        // Never hold a project lock or the portal mutex during a cross-process
        // round trip. Stop/close can immediately cancel an in-flight activation.
        pub(super) fn execute(&self, project: &Project, session: u32, action: Action) -> ChatPhase {
            if matches!(action, Action::Probe | Action::Authorize) {
                return probe(action == Action::Authorize);
            }
            let mut slot = self.client.lock();
            if project.is_closed() || !project.activity.watching(session) {
                return ChatPhase::Detached;
            }
            let mut result = if let Some(link) = slot.as_mut() {
                if !link.matches(project.id, session) || link.cancelled {
                    return ChatPhase::Detached;
                }
                let Some(mut lease) = link.window.take() else {
                    return ChatPhase::Starting;
                };
                let request = link.request.clone();
                drop(slot);
                let state = lease.check(action == Action::Cover, &request);
                (state, Some(lease))
            } else {
                if action != Action::Attach {
                    return ChatPhase::Detached;
                }
                // SAFETY: returns a new retained cancellation token or null.
                let Some(raw) = NonNull::new(unsafe { sampan_chat_request() }) else {
                    return ChatPhase::Unavailable;
                };
                let request = Arc::new(Request(raw));
                *slot = Some(Client {
                    project: project.id,
                    session,
                    request: request.clone(),
                    window: None,
                    cancelled: false,
                });
                drop(slot);
                match Lease::open(&request) {
                    Ok(lease) => (ChatPhase::Linked, Some(lease)),
                    Err(state) => (state, None),
                }
            };
            let mut slot = self.client.lock();
            // The worker exclusively owns this slot until it publishes or
            // releases its window. Other callers can only mark it cancelled.
            let link = slot.as_mut().unwrap();
            if link.cancelled || project.is_closed() || !project.activity.watching(session) {
                if result.0 != ChatPhase::RestoreFailed {
                    result.0 = ChatPhase::Detached;
                }
            } else if result.0 == ChatPhase::Linked {
                link.window = result.1;
                return ChatPhase::Linked;
            }
            drop(slot);
            self.finish(result.0, result.1)
        }

        fn finish(&self, state: ChatPhase, window: Option<Lease>) -> ChatPhase {
            let failed = window.is_some_and(|mut w| w.finish() == ChatPhase::RestoreFailed);
            *self.client.lock() = None;
            self.idle.notify_all();
            if failed { ChatPhase::RestoreFailed } else { state }
        }

        pub(super) fn dismiss(&self, project: u32, session: u32) -> ChatPhase {
            let mut slot = self.client.lock();
            if let Some(link) = slot.as_mut().filter(|c| c.matches(project, session)) {
                link.cancel();
                if let Some(lease) = link.window.take() {
                    drop(slot);
                    return self.finish(ChatPhase::Detached, Some(lease));
                }
            }
            ChatPhase::Detached
        }

        pub(super) fn shutdown(&self) {
            let mut slot = self.client.lock();
            if let Some(link) = slot.as_mut() {
                link.cancel();
                if let Some(mut lease) = link.window.take() {
                    *slot = None;
                    drop(slot);
                    // Exit runs on AppKit's main thread. A non-responding app
                    // must not prevent Sampan from quitting indefinitely.
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(lease.finish());
                    });
                    let _ = rx.recv_timeout(Duration::from_millis(1400));
                } else {
                    self.idle.wait_for(&mut slot, Duration::from_millis(1400));
                }
            }
        }
    }
}
