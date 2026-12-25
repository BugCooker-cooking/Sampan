//! One host and one replaceable event channel per native project window.
//! Only the shell supplies window identities; RPC parameters contain no labels,
//! handles, URLs or executable names.

use crate::{Dirs, Event, EventSink, Host, HostError, Project, Result, project::ProjectStatus};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

pub enum WindowAction {
    Create(String),
    Focus(String),
}

struct Session {
    host: Host,
    listener: Arc<Mutex<Option<Arc<dyn EventSink>>>>,
    // Serialise opening and closing locally, never while asking the UI thread
    // to create or focus a native window.
    lifecycle: Mutex<()>,
}

impl Session {
    fn new(dirs: Dirs, sibling: Option<&Host>) -> Arc<Self> {
        let listener = Arc::new(Mutex::new(None::<Arc<dyn EventSink>>));
        let events = listener.clone();
        let sink = move |event: Event| {
            let receiver = events.lock().clone();
            if let Some(receiver) = receiver {
                receiver.send(event);
            }
        };
        let host = Host::build(dirs, sink, sibling).with_desktop_companion();
        host.keep_passwords();
        Arc::new(Self {
            host,
            listener,
            lifecycle: Mutex::new(()),
        })
    }

    fn stop(&self) {
        let _guard = self.lifecycle.lock();
        self.listener.lock().take();
        self.host.shut_down();
    }
}

struct Entry {
    session: Arc<Session>,
    // Reserved before the native window exists. Two rapid opens of the same
    // canonical folder must not start two imports or two workspace writers.
    root: Option<PathBuf>,
}

#[derive(Default)]
struct Registry {
    next: u64,
    entries: BTreeMap<String, Entry>,
}

#[derive(Clone)]
pub struct DesktopWindows(Arc<Mutex<Registry>>);

impl DesktopWindows {
    pub fn new(dirs: Dirs, startup: Option<String>) -> Self {
        let main = Entry {
            session: Session::new(dirs, None),
            root: startup.and_then(|path| Host::project_root(&path).ok()),
        };
        let mut registry = Registry::default();
        registry.entries.insert("main".into(), main);
        Self(Arc::new(Mutex::new(registry)))
    }

    fn session(&self, label: &str) -> Result<Arc<Session>> {
        self.0
            .lock()
            .entries
            .get(label)
            .map(|e| e.session.clone())
            .ok_or_else(|| HostError::not_found("the window"))
    }

    pub fn startup_folder(&self, label: &str) -> Option<PathBuf> {
        self.0.lock().entries.get(label)?.root.clone()
    }

    #[cfg(windows)]
    pub fn prepare_window(&self, label: &str) -> Result<impl FnOnce(isize) + use<>> {
        Ok(self.session(label)?.host.prepare_desktop_window())
    }

    pub fn subscribe(&self, label: &str, sink: impl EventSink) -> Result<()> {
        *self.session(label)?.listener.lock() = Some(Arc::new(sink));
        Ok(())
    }

    pub fn call(
        &self,
        label: &str,
        method: &str,
        params: &Value,
        present: impl Fn(WindowAction) -> Result<()>,
    ) -> Result<Value> {
        let session = self.session(label)?;
        let window = WindowCall {
            windows: self,
            label,
            session: &session,
            present: &present,
        };
        session.host.call_in(method, params, Some(&window))
    }

    pub fn remove(&self, label: &str) {
        let removed = self.0.lock().entries.remove(label);
        if let Some(entry) = removed {
            entry.session.stop();
        }
    }

    pub fn shut_down(&self) {
        let remaining = std::mem::take(&mut self.0.lock().entries);
        for entry in remaining.into_values() {
            entry.session.stop();
        }
    }
}

pub(crate) struct WindowCall<'a> {
    windows: &'a DesktopWindows,
    label: &'a str,
    session: &'a Session,
    present: &'a dyn Fn(WindowAction) -> Result<()>,
}

impl WindowCall<'_> {
    pub fn other_roots(&self) -> Vec<PathBuf> {
        self.windows
            .0
            .lock()
            .entries
            .iter()
            .filter(|(label, _)| *label != self.label)
            .filter_map(|(_, e)| e.root.clone())
            .collect()
    }

    pub fn focus_project(&self, id: u32) -> Result<()> {
        let label = self
            .windows
            .0
            .lock()
            .entries
            .iter()
            .find(|(_, entry)| entry.session.host.projects.read().contains_key(&id))
            .map(|(label, _)| label.clone())
            .ok_or_else(|| HostError::not_found("the window"))?;
        (self.present)(WindowAction::Focus(label))
    }

    pub fn projects(&self) -> Vec<Arc<Project>> {
        let sessions: Vec<_> = self
            .windows
            .0
            .lock()
            .entries
            .values()
            .map(|e| e.session.clone())
            .collect();
        let mut projects = Vec::new();
        for session in sessions {
            projects.extend(session.host.projects.read().values().cloned());
        }
        projects
    }

    fn reserve(&self, registry: &mut Registry, root: Option<PathBuf>) -> String {
        registry.next += 1;
        let label = format!("project-{}", registry.next);
        let host = &self.session.host;
        let session = Session::new(host.shared.dirs.clone(), Some(host));
        registry.entries.insert(label.clone(), Entry { session, root });
        label
    }

    fn create(&self, label: String) -> Result<()> {
        if let Err(error) = (self.present)(WindowAction::Create(label.clone())) {
            self.windows.remove(&label);
            return Err(error);
        }
        Ok(())
    }

    pub fn new_window(&self) -> Result<()> {
        let label = self.reserve(&mut self.windows.0.lock(), None);
        self.create(label)
    }

    /// A null reply leaves the caller's workbench exactly as it was.
    pub fn open(&self, path: &str) -> Result<Option<ProjectStatus>> {
        let guard = self.session.lifecycle.lock();
        let host = &self.session.host;
        let root = match Host::project_root(path) {
            Ok(root) => root,
            Err(error) => {
                // The selected directory may have vanished during window creation.
                if host.projects.read().is_empty() {
                    self.release();
                }
                return Err(error);
            }
        };
        let mut registry = self.windows.0.lock();
        let current = registry
            .entries
            .get(self.label)
            .ok_or_else(|| HostError::not_found("the window"))?;
        if let Some((label, _)) = registry
            .entries
            .iter()
            .find(|(label, e)| *label != self.label && e.root.as_ref() == Some(&root))
        {
            let target = label.clone();
            drop(registry);
            drop(guard);
            (self.present)(WindowAction::Focus(target))?;
            return Ok(None);
        }
        if current.root.as_ref().is_some_and(|open| *open != root) {
            let label = self.reserve(&mut registry, Some(root));
            drop(registry);
            drop(guard);
            self.create(label)?;
            return Ok(None);
        }
        registry.entries.get_mut(self.label).unwrap().root = Some(root.clone());
        drop(registry);
        match host.open_root(root) {
            Ok(project) => Ok(Some(project.status())),
            Err(error) => {
                self.release();
                Err(error)
            }
        }
    }

    pub fn close(&self, id: u32) -> Result<()> {
        let _guard = self.session.lifecycle.lock();
        self.session.host.project(id)?;
        self.session.host.close_project(id);
        self.release();
        Ok(())
    }

    fn release(&self) {
        if let Some(entry) = self.windows.0.lock().entries.get_mut(self.label) {
            entry.root = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc;

    fn fixture() -> (tempfile::TempDir, DesktopWindows, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = Dirs {
            data: tmp.path().join("data"),
            cache: tmp.path().join("cache"),
        };
        let a = tmp.path().join("a/shop");
        let b = tmp.path().join("项目 B/shop");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let windows = DesktopWindows::new(dirs, Some(a.to_string_lossy().into_owned()));
        (
            tmp,
            windows,
            Host::project_root(a.to_str().unwrap()).unwrap(),
            Host::project_root(b.to_str().unwrap()).unwrap(),
        )
    }

    fn local(w: &DesktopWindows, label: &str, method: &str, params: Value) -> Value {
        w.call(label, method, &params, |_| panic!("unexpected window operation"))
            .unwrap()
    }

    #[test]
    fn companion_is_scoped_to_the_watch_and_never_takes_over_a_sibling_session() {
        let (_tmp, w, a, b) = fixture();
        let file = b.join("Example.java");
        std::fs::write(&file, "class Example {}\n").unwrap();
        let first = local(&w, "main", "project.open", json!({"path": a}));
        let (tx, rx) = mpsc::channel();
        w.call("main", "project.open", &json!({"path": b}), |action| {
            tx.send(action).unwrap();
            Ok(())
        })
        .unwrap();
        let WindowAction::Create(label) = rx.recv().unwrap() else {
            panic!()
        };
        let second = local(&w, &label, "project.open", json!({"path": b}));
        let (id, target) = (&first["id"], &second["id"]);
        let ready = |label: &str, id: &Value| {
            let p = w
                .session(label)
                .unwrap()
                .host
                .project(id.as_u64().unwrap() as u32)
                .unwrap();
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while p.watcher.lock().is_none() {
                assert!(std::time::Instant::now() < limit);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            p
        };
        ready("main", id);
        let other = ready(&label, target);
        let watch = local(&w, "main", "activity.start", json!({"project":id,"kind":"watch"}));
        let session = &watch["session"];
        let root = json!({"project":id,"session":session,"target":target,"path":b});
        let join = |roots: Value| {
            local(
                &w,
                "main",
                "companion.join",
                json!({"project":id,"session":session,"roots":roots}),
            )
        };
        let poll = || {
            local(
                &w,
                "main",
                "companion.projects",
                json!({"project":id,"session":session,"known":{}}),
            )
        };
        assert!(w.call("main", "companion.list", &root, |_| panic!()).is_err());
        join(json!([b]));
        assert_eq!(
            local(&w, "main", "companion.list", root.clone())[0]["path"],
            json!(file)
        );
        let outside = json!({"project":id,"session":session,"target":target,"path":a});
        assert!(w.call("main", "companion.list", &outside, |_| panic!()).is_err());
        assert!(local(&w, &label, "activity.status", json!({"project":target})).is_null());
        let sibling = local(
            &w,
            &label,
            "activity.start",
            json!({"project":target,"kind":"watch"}),
        );
        std::fs::write(&file, "class Example { int n; }\n").unwrap();
        other.track_changes(std::slice::from_ref(&file), &[Arc::from(file.as_path())]);
        let result = poll();
        assert_eq!(result[0]["files"][0]["path"], json!(file));
        let known = json!({(target.to_string()): result[0]["revision"]});
        let refresh = || {
            local(
                &w,
                "main",
                "companion.projects",
                json!({"project":id,"session":session,"known":known}),
            )
        };
        let unchanged = refresh();
        assert_eq!(unchanged[0]["id"], *target);
        assert_eq!(unchanged[0].get("files"), Some(&Value::Null));
        let revision = &result[0]["files"][0]["revision"];
        local(
            &w,
            "main",
            "companion.reviewed",
            json!({"project":id,"session":session,"target":target,"path":file,"revision":revision,"reviewed":true}),
        );
        assert_eq!(refresh()[0]["files"][0]["reviewed"], true);
        let (tx, events) = mpsc::channel();
        w.subscribe(&label, move |event: Event| {
            if let Event::CompanionOpen { view, .. } = event {
                tx.send(view).unwrap();
            }
        })
        .unwrap();
        w.call("main","companion.show",&json!({"project":id,"session":session,"target":target,"destination":{"kind":"diff","path":file,"revision":revision}}), |action| {
            assert!(matches!(action, WindowAction::Focus(l) if l==label)); Ok(())
        }).unwrap();
        assert!(matches!(
            events.try_recv().unwrap(),
            crate::activity::companion::CompanionView::Diff { .. }
        ));
        join(json!([]));
        assert_eq!(poll(), json!([]));
        let original = local(&w, &label, "activity.status", json!({"project":target}));
        assert_eq!(original["session"], sibling["session"]);
        assert_eq!(original["running"], true);
        assert!(original["files"][0]["reviewed"].is_null());
        join(json!([b]));
        assert_eq!(poll()[0]["files"][0]["path"], json!(file));
        w.remove(&label);
        assert_eq!(poll(), json!([]));
        local(
            &w,
            "main",
            "activity.stop",
            json!({"project":id,"session":session}),
        );
        assert!(
            w.call(
                "main",
                "companion.projects",
                &json!({"project":id,"session":session,"known":{}}),
                |_| panic!()
            )
            .is_err()
        );
        w.shut_down();
    }

    #[test]
    fn routes_by_canonical_folder_and_closes_only_the_owner() {
        let (_tmp, w, a, b) = fixture();
        let first = local(&w, "main", "project.open", json!({"path":a}));
        assert_eq!(first["root"], json!(a));
        let (tx, rx) = mpsc::channel();
        let route = |action| {
            tx.send(action).unwrap();
            Ok(())
        };
        assert!(
            w.call("main", "project.open", &json!({"path":b}), route)
                .unwrap()
                .is_null()
        );
        let WindowAction::Create(label) = rx.recv().unwrap() else {
            panic!()
        };
        assert_eq!(w.startup_folder(&label), Some(b.clone()));
        // Even before the second page has loaded it owns the reservation.
        w.call("main", "project.open", &json!({"path":b.join(".")}), route)
            .unwrap();
        assert!(matches!(rx.recv().unwrap(), WindowAction::Focus(id) if id == label));
        let second = local(&w, &label, "project.open", json!({"path":b}));
        assert_ne!(first["id"], second["id"]);
        assert_eq!(local(&w, "main", "window.projects", json!({})), json!([b]));
        assert_eq!(local(&w, &label, "window.projects", json!({})), json!([a]));
        assert!(
            w.call("main", "project.status", &json!({"project":second["id"]}), route)
                .is_err()
        );
        local(
            &w,
            &label,
            "settings.appearance",
            json!({"theme":"dark", "language":"zh"}),
        );
        let settings = local(&w, "main", "settings.get", json!({}));
        assert_eq!(settings["recent"], json!([b, a]));
        assert_eq!(settings["theme"], "dark");
        w.remove("main");
        assert_eq!(
            local(&w, &label, "project.status", json!({"project":second["id"]}))["root"],
            json!(b)
        );
        assert_eq!(local(&w, &label, "window.projects", json!({})), json!([]));
        local(&w, &label, "project.close", json!({"project":second["id"]}));
        assert!(w.startup_folder(&label).is_none());
        assert_eq!(
            local(&w, &label, "project.open", json!({"path":a}))["root"],
            json!(a)
        );
        w.shut_down();
    }

    #[test]
    fn concurrent_opens_reserve_one_window_and_recover_if_the_folder_disappears() {
        let (tmp, w, a, b) = fixture();
        let third = tmp.path().join("third");
        std::fs::create_dir(&third).unwrap();
        let actions = Mutex::new(Vec::new());
        let show = |action| {
            actions.lock().push(action);
            Ok(())
        };
        w.call("main", "project.open", &json!({"path": b}), show).unwrap();
        let WindowAction::Create(second) = actions.lock().pop().unwrap() else {
            panic!()
        };
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|threads| {
            let open = |label: &str| {
                start.wait();
                w.call(label, "project.open", &json!({"path": third}), show)
                    .unwrap();
            };
            threads.spawn(move || open("main"));
            open(&second);
        });
        let actions = actions.into_inner();
        let owner = match actions.as_slice() {
            [WindowAction::Create(new), WindowAction::Focus(old)]
            | [WindowAction::Focus(old), WindowAction::Create(new)]
                if new == old =>
            {
                new
            }
            _ => panic!("expected one window and a switch to it"),
        };
        std::fs::remove_dir(&third).unwrap();
        assert!(
            w.call(owner, "project.open", &json!({"path": third}), |_| panic!())
                .is_err()
        );
        assert!(w.startup_folder(owner).is_none());
        assert_eq!(w.startup_folder("main"), Some(a));
        assert_eq!(w.startup_folder(&second), Some(b));
        w.shut_down();
    }

    #[test]
    fn subscriptions_and_native_creation_failures_do_not_affect_siblings() {
        let (_tmp, w, a, b) = fixture();
        let error = |_: WindowAction| Err(HostError::invalid("creation failed"));
        assert!(w.call("main", "project.open", &json!({"path":b}), error).is_err());
        assert_eq!(local(&w, "main", "window.projects", json!({})), json!([]));
        assert_eq!(w.startup_folder("main"), Some(a.clone()));
        let (tx, rx) = mpsc::channel();
        w.call("main", "window.new", &json!({}), |action| {
            tx.send(action).unwrap();
            Ok(())
        })
        .unwrap();
        let WindowAction::Create(label) = rx.recv().unwrap() else {
            panic!()
        };
        assert!(w.startup_folder(&label).is_none());
        let (sent, received) = mpsc::channel();
        for id in ["main", label.as_str(), "main"] {
            let sent = sent.clone();
            let name = id.to_owned();
            w.subscribe(id, move |_: Event| sent.send(name.clone()).unwrap())
                .unwrap();
        }
        let event = Event::TerminalOutput {
            terminal: 1,
            text: "isolated".into(),
        };
        let main = w.session("main").unwrap();
        main.host.shared.sink.send(event.clone());
        w.session(&label).unwrap().host.shared.sink.send(event.clone());
        w.remove("main");
        main.host.shared.sink.send(event);
        assert_eq!(received.try_iter().collect::<Vec<_>>(), ["main", label.as_str()]);
        assert!(main.host.call("window.new", &json!({})).is_err());
        assert!(w.call("main", "settings.get", &json!({}), error).is_err());
        w.shut_down();
    }
}
