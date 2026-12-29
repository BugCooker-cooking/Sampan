//! Host a real installed desktop client's HWND, never a browser or a URL.
//! The renderer may name an app, but cannot supply a path, PID, HWND or rectangle.
use super::{Action, ChatPhase, Project};
use parking_lot::Mutex;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    Storage::Packaging::Appx::*,
    System::Threading::*,
    UI::{Controls::Dialogs::*, HiDpi::*, WindowsAndMessaging::*},
};

const APPS: [&str; 2] = ["DeepSeek Harness", "ChatGPT"];
const FAMILY: &str = "OpenAI.ChatGPT-Desktop_2p2nqsd0c76g0";

/// Apply only while creating Sampan's top-level window. In particular, Electron
/// clients may be per-monitor v1 while the host is per-monitor v2. Never change
/// the client's DPI awareness (or the process-wide default) to accommodate it.
pub(crate) fn prepare_hosting() -> impl FnOnce() {
    let previous = unsafe { SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED) };
    move || {
        if previous != DPI_HOSTING_BEHAVIOR_INVALID {
            unsafe { SetThreadDpiHostingBehavior(previous) };
        }
    }
}

// Resolve the Store application's actual AUMID instead of guessing its manifest ID.
fn store_id() -> Option<String> {
    let family: Vec<_> = FAMILY.encode_utf16().chain([0]).collect();
    let mut names = [null_mut(); 16];
    let mut buf = [0u16; 4096];
    let mut count = names.len() as u32;
    let mut len = buf.len() as u32;
    // SAFETY: Windows writes the names to buf, and the returned pointers into names.
    unsafe {
        if GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut len,
            buf.as_mut_ptr(),
        ) != 0
        {
            return None;
        }
        for name in &names[..count as usize] {
            let mut package = null_mut();
            if OpenPackageInfoByFullName(*name, 0, &mut package) != 0 {
                continue;
            }
            let mut data = [0usize; 1024]; // aligned array of PWSTRs followed by the strings
            let mut bytes = size_of_val(&data) as u32;
            let mut n = 0;
            let code = GetPackageApplicationIds(package, &mut bytes, data.as_mut_ptr().cast(), &mut n);
            ClosePackageInfo(package);
            if code == 0 && n > 0 {
                let start = data[0] as *const u16;
                let mut len = 0;
                while *start.add(len) != 0 {
                    len += 1;
                }
                let id = String::from_utf16(std::slice::from_raw_parts(start, len)).ok()?;
                if id.starts_with(&format!("{FAMILY}!")) {
                    return Some(id);
                }
            }
        }
    }
    None
}

enum Client {
    Exe(PathBuf),
    Store(String),
}

// Accept local executables only. A saved path is untrusted again on every attach:
// a project could have moved, or a folder could have become a junction.
fn local_executable(root: &Path, path: &str) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    let exe = Path::new(path);
    let mut parts = exe.components();
    let Component::Prefix(prefix) = parts.next()? else {
        return None;
    };
    if !matches!(prefix.kind(), Prefix::Disk(_))
        || parts.next()? != Component::RootDir
        || parts.any(|p| !matches!(p, Component::Normal(_)))
        || path[2..].contains(':')
        || !exe.extension()?.eq_ignore_ascii_case("exe")
        || crate::files::resolve(root, path).is_ok()
    {
        return None;
    }
    let drive = exe.ancestors().last()?;
    crate::files::check_unlinked(drive, exe).ok()?;
    if !exe.is_file() || exe.symlink_metadata().ok()?.file_attributes() & 0x400 != 0 {
        return None;
    }
    let real = exe.canonicalize().ok()?;
    let project = root.canonicalize().ok()?;
    if real
        .ancestors()
        .any(|p| p.as_os_str().eq_ignore_ascii_case(project.as_os_str()))
        || real
            .as_os_str()
            .eq_ignore_ascii_case(std::env::current_exe().ok()?.canonicalize().ok()?.as_os_str())
    {
        return None;
    }
    Some(exe.into())
}

impl Client {
    fn selected(project: &Project, name: &str) -> Option<Self> {
        if name == "custom" {
            let path = project.shared.settings.lock().desktop_app.clone()?;
            return local_executable(&project.root, &path).map(Self::Exe);
        }
        Self::installed(name)
    }

    fn installed(name: &str) -> Option<Self> {
        if !APPS.contains(&name) {
            return None;
        }
        if name == "ChatGPT"
            && let Some(id) = store_id()
        {
            return Some(Self::Store(id));
        }
        for base in [
            dirs::data_local_dir().map(|d| d.join("Programs")),
            std::env::var_os("ProgramFiles").map(PathBuf::from),
            std::env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        ]
        .into_iter()
        .flatten()
        {
            let folder = base.join(name);
            let exe = folder.join(format!("{name}.exe"));
            if exe.is_absolute()
                && exe.is_file()
                && [&base, &folder, &exe].iter().all(|p| {
                    p.symlink_metadata()
                        .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
                })
            {
                return Some(Self::Exe(exe));
            }
        }
        None
    }

    fn launch(&self, root: &Path) -> std::io::Result<()> {
        let mut command = match self {
            Self::Exe(exe) => {
                if exe.canonicalize()?.starts_with(root.canonicalize()?) {
                    return Err(std::io::ErrorKind::PermissionDenied.into());
                }
                let mut cmd = Command::new(exe);
                cmd.current_dir(exe.parent().unwrap());
                cmd
            }
            Self::Store(id) => {
                let win = PathBuf::from(std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?);
                let mut cmd = Command::new(win.join("explorer.exe"));
                cmd.current_dir(win).arg(format!(r"shell:AppsFolder\{id}"));
                cmd
            }
        };
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_remove("NODE_OPTIONS")
            .env_remove("ELECTRON_RUN_AS_NODE")
            .spawn()?;
        Ok(())
    }

    fn matches(&self, pid: u32) -> bool {
        if pid == std::process::id() {
            return false;
        }
        // SAFETY: query-only process handle, closed on every path.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return false;
            }
            let mut buf = [0u16; 2048];
            let mut len = buf.len() as u32;
            let found = match self {
                Self::Exe(path) => {
                    QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) != 0
                        && String::from_utf16_lossy(&buf[..len as usize])
                            .eq_ignore_ascii_case(&path.to_string_lossy())
                }
                Self::Store(_) => {
                    GetPackageFamilyName(process, &mut len, buf.as_mut_ptr()) == 0
                        && String::from_utf16_lossy(&buf[..len.saturating_sub(1) as usize]) == FAMILY
                }
            };
            CloseHandle(process);
            found
        }
    }

    fn find(&self) -> Option<Window> {
        struct Search<'a> {
            client: &'a Client,
            best: Option<Window>,
            area: i64,
        }
        unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
            // SAFETY: EnumWindows invokes this synchronously with the Search below.
            unsafe {
                let s = &mut *(param as *mut Search<'_>);
                if IsWindowVisible(hwnd) == 0
                    || !GetWindow(hwnd, GW_OWNER).is_null()
                    || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
                {
                    return 1;
                }
                let w = Window::capture(hwnd);
                if !s.client.matches(w.pid) || IsHungAppWindow(hwnd) != 0 {
                    return 1;
                }
                let r = w.placement.rcNormalPosition;
                let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
                if area > s.area && w.placement.length != 0 {
                    s.best = Some(w);
                    s.area = area;
                }
                1
            }
        }
        let mut search = Search {
            client: self,
            best: None,
            area: 0,
        };
        unsafe {
            EnumWindows(Some(visit), &mut search as *mut _ as LPARAM);
        }
        search.best
    }
}

pub(crate) fn available() -> Vec<&'static str> {
    APPS.into_iter()
        .filter(|name| Client::installed(name).is_some())
        .collect()
}

struct Window {
    handle: isize,
    pid: u32,
    thread: u32,
    style: u32,
    placement: WINDOWPLACEMENT,
}

impl Window {
    fn capture(hwnd: HWND) -> Self {
        let mut pid = 0;
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe {
            let thread = GetWindowThreadProcessId(hwnd, &mut pid);
            if GetWindowPlacement(hwnd, &mut placement) == 0 {
                placement.length = 0;
            }
            Self {
                handle: hwnd as isize,
                pid,
                thread,
                style: GetWindowLongW(hwnd, GWL_STYLE) as u32,
                placement,
            }
        }
    }

    fn alive(&self) -> bool {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(self.handle as HWND, &mut pid) };
        thread != 0 && thread == self.thread && pid == self.pid
    }

    fn attach(&self, parent: HWND, covered: bool) -> ChatPhase {
        let hwnd = self.handle as HWND;
        if !self.alive() || slot(parent).is_none() {
            return ChatPhase::Small;
        }
        // SetParent between incompatible contexts can reset the other process's DPI mode.
        unsafe {
            let host = GetWindowDpiAwarenessContext(parent);
            let client = GetWindowDpiAwarenessContext(hwnd);
            let compatible = GetWindowDpiHostingBehavior(parent) == DPI_HOSTING_BEHAVIOR_MIXED
                && GetAwarenessFromDpiAwarenessContext(host) == DPI_AWARENESS_PER_MONITOR_AWARE
                && GetAwarenessFromDpiAwarenessContext(client) == DPI_AWARENESS_PER_MONITOR_AWARE;
            if !compatible && AreDpiAwarenessContextsEqual(host, client) == 0 {
                return ChatPhase::Unavailable;
            }
            if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            let style = (self.style & !(WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZE | WS_MAXIMIZE))
                | WS_CHILD;
            SetLastError(0);
            if SetWindowLongW(hwnd, GWL_STYLE, style as i32) == 0 && GetLastError() != 0 {
                SetWindowPlacement(hwnd, &self.placement);
                return ChatPhase::Permission;
            }
            SetParent(hwnd, parent);
            if GetParent(hwnd) != parent {
                SetWindowLongW(hwnd, GWL_STYLE, self.style as i32);
                SetWindowPlacement(hwnd, &self.placement);
                return ChatPhase::Unavailable;
            }
        }
        self.fit(parent, true, covered)
    }

    fn fit(&self, parent: HWND, first: bool, covered: bool) -> ChatPhase {
        let hwnd = self.handle as HWND;
        if !self.alive() || unsafe { GetParent(hwnd) } != parent {
            return ChatPhase::Moved;
        }
        if unsafe { IsIconic(parent) } != 0 {
            return ChatPhase::Linked;
        }
        let Some([x, y, width, height]) = slot(parent) else {
            return ChatPhase::Small;
        };
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r);
            let mut pt = POINT { x: r.left, y: r.top };
            ScreenToClient(parent, &mut pt);
            // WebView and client are sibling HWNDs. Keep the client parented,
            // visible and running; only their relative z-order changes.
            let (order, neighbor) = if covered {
                (HWND_BOTTOM, GW_HWNDNEXT)
            } else {
                (HWND_TOP, GW_HWNDPREV)
            };
            if !first
                && [pt.x, pt.y, r.right - r.left, r.bottom - r.top] == [x, y, width, height]
                && IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, neighbor).is_null()
            {
                return ChatPhase::Linked;
            }
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | if first { SWP_FRAMECHANGED } else { 0 };
            if SetWindowPos(hwnd, order, x, y, width, height, flags) == 0 {
                return ChatPhase::Unavailable;
            }
        }
        ChatPhase::Linked
    }

    fn restore(&self, parent: HWND) -> ChatPhase {
        let hwnd = self.handle as HWND;
        if !self.alive() {
            return ChatPhase::Detached;
        }
        unsafe {
            if GetParent(hwnd) != parent {
                return ChatPhase::Detached;
            }
            SetParent(hwnd, null_mut());
            if GetParent(hwnd) == parent {
                return ChatPhase::RestoreFailed;
            }
            SetLastError(0);
            let style = SetWindowLongW(hwnd, GWL_STYLE, self.style as i32);
            let failed = style == 0 && GetLastError() != 0;
            let framed = SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
            if SetWindowPlacement(hwnd, &self.placement) == 0 || failed || framed == 0 {
                return ChatPhase::RestoreFailed;
            }
        }
        ChatPhase::Detached
    }
}

// Logical pixels, shared with the local grid in Companion.css.
fn slot(parent: HWND) -> Option<[i32; 4]> {
    let mut r = RECT::default();
    let dpi = unsafe { GetDpiForWindow(parent) } as i32;
    if dpi == 0 || unsafe { GetClientRect(parent, &mut r) } == 0 {
        return None;
    }
    let px = |value: i32| (value * dpi + 48) / 96;
    let w = r.right - px(326);
    let h = r.bottom - px(52);
    (w >= px(460) && h >= px(340)).then_some([px(6), px(46), w, h])
}

struct Lease {
    project: u32,
    session: u32,
    app: String,
    client: Client,
    started: Instant,
    window: Option<Window>,
}

#[derive(Default)]
pub(super) struct Portal {
    parent: std::sync::atomic::AtomicIsize,
    lease: Mutex<Option<Lease>>,
}

impl Portal {
    pub(super) fn set_parent(&self, hwnd: isize) {
        self.parent.store(hwnd, std::sync::atomic::Ordering::Release);
    }
    fn hwnd(&self) -> HWND {
        self.parent.load(std::sync::atomic::Ordering::Acquire) as HWND
    }

    pub(super) fn choose(
        &self,
        project: &Project,
        clear: bool,
        title: &str,
    ) -> crate::Result<Option<Option<String>>> {
        let invalid = || crate::HostError::invalid("desktop application");
        let owner = self.hwnd();
        if owner.is_null() || self.lease.lock().is_some() {
            return Err(invalid());
        }
        if clear {
            return Ok(Some(None));
        }
        let mut file = vec![0u16; 32768];
        let title: Vec<u16> = title.encode_utf16().take(200).chain([0]).collect();
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: windows_sys::w!("*.exe\0*.exe\0"),
            lpstrTitle: title.as_ptr(),
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            Flags: OFN_NOCHANGEDIR
                | OFN_FILEMUSTEXIST
                | OFN_PATHMUSTEXIST
                | OFN_EXPLORER
                | OFN_DONTADDTORECENT,
            ..Default::default()
        };
        // SAFETY: the dialog is synchronous; the title, filter and file buffer live
        // through the entire call. Do not hold a settings/lease lock while it is open.
        if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
            return if unsafe { CommDlgExtendedError() } == 0 {
                Ok(None)
            } else {
                Err(invalid())
            };
        }
        let end = file.iter().position(|&c| c == 0).ok_or_else(invalid)?;
        let path = String::from_utf16(&file[..end]).map_err(|_| invalid())?;
        if project.is_closed() || local_executable(&project.root, &path).is_none() {
            return Err(invalid());
        }
        Ok(Some(Some(path)))
    }

    pub(super) fn execute(&self, project: &Project, session: u32, action: Action, app: &str) -> ChatPhase {
        let mut state = self.lease.lock();
        if project.is_closed() || !project.activity.watching(session) {
            return ChatPhase::Detached;
        }
        if self.hwnd().is_null() {
            return ChatPhase::Unsupported;
        }
        if matches!(action, Action::Probe | Action::Authorize) {
            return if Client::selected(project, app).is_some() {
                ChatPhase::Ready
            } else {
                ChatPhase::Missing
            };
        }
        let mut found = None;
        if state.is_none() {
            if action != Action::Attach {
                return ChatPhase::Detached;
            }
            let Some(client) = Client::selected(project, app) else {
                return ChatPhase::Missing;
            };
            if slot(self.hwnd()).is_none() {
                return ChatPhase::Small;
            }
            found = client.find();
            if found.is_none() && client.launch(&project.root).is_err() {
                return ChatPhase::Unavailable;
            }
            *state = Some(Lease {
                project: project.id,
                session,
                app: app.into(),
                client,
                started: Instant::now(),
                window: None,
            });
            if found.is_none() {
                return ChatPhase::Starting;
            }
        }
        let lease = state.as_mut().unwrap();
        if lease.project != project.id || lease.session != session || lease.app != app {
            return ChatPhase::Unavailable;
        }
        let covered = action == Action::Cover;
        let phase = if let Some(window) = &lease.window {
            window.fit(self.hwnd(), false, covered)
        } else if let Some(window) = found.or_else(|| lease.client.find()) {
            let result = window.attach(self.hwnd(), covered);
            lease.window = Some(window);
            result
        } else if lease.started.elapsed() < Duration::from_secs(20) {
            return ChatPhase::Starting;
        } else {
            ChatPhase::Unavailable
        };
        if phase != ChatPhase::Linked && self.release(&mut state) == ChatPhase::RestoreFailed {
            return ChatPhase::RestoreFailed;
        }
        phase
    }

    fn release(&self, state: &mut Option<Lease>) -> ChatPhase {
        if let Some(window) = state.as_ref().and_then(|l| l.window.as_ref())
            && window.restore(self.hwnd()) == ChatPhase::RestoreFailed
        {
            return ChatPhase::RestoreFailed;
        }
        *state = None;
        ChatPhase::Detached
    }

    pub(super) fn dismiss(&self, project: u32, session: u32) -> ChatPhase {
        let mut state = self.lease.lock();
        if state
            .as_ref()
            .is_some_and(|l| l.project == project && (session == 0 || session == l.session))
        {
            return self.release(&mut state);
        }
        ChatPhase::Detached
    }

    pub(super) fn shutdown(&self) {
        self.release(&mut self.lease.lock());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_app_is_an_external_local_exe_not_a_command_or_the_host() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("workspace");
        std::fs::create_dir(&project).unwrap();
        let app = temp.path().join("My Desktop.EXE");
        std::fs::write(&app, b"not executed").unwrap();
        assert_eq!(
            local_executable(&project, app.to_str().unwrap()),
            Some(app.clone())
        );
        assert!(local_executable(temp.path(), app.to_str().unwrap()).is_none());
        assert!(local_executable(&project, std::env::current_exe().unwrap().to_str().unwrap()).is_none());
        for invalid in [
            "a.exe",
            "cmd.exe /c app",
            r"\\server\bin\share.exe",
            r"C:\app.cmd",
            r"C:\path\..\app.exe",
        ] {
            assert!(local_executable(&project, invalid).is_none());
        }
    }

    #[test]
    fn never_accepts_paths_or_commands() {
        for input in [
            "",
            "powershell",
            "../DeepSeek Harness",
            "ChatGPT.exe",
            "ChatGPT --help",
        ] {
            assert!(Client::installed(input).is_none());
        }
    }

    #[test]
    fn a_dialog_changes_only_the_order_of_the_borrowed_child() {
        // An invisible host with a sibling standing in for the WebView. No
        // installed app is launched and no user window is enumerated.
        unsafe {
            let create = |style, parent| {
                CreateWindowExW(
                    0,
                    windows_sys::w!("STATIC"),
                    null_mut(),
                    style,
                    0,
                    0,
                    1420,
                    820,
                    parent,
                    null_mut(),
                    null_mut(),
                    std::ptr::null(),
                )
            };
            let host = create(WS_OVERLAPPEDWINDOW, null_mut());
            let webview = create(WS_CHILD, host);
            let client = create(WS_CHILD, host);
            assert!(!host.is_null() && !webview.is_null() && !client.is_null());
            let window = Window::capture(client);
            for covered in [false, true, true, false] {
                assert_eq!(window.fit(host, false, covered), ChatPhase::Linked);
                assert_eq!(GetParent(client), host);
                assert_eq!(GetWindow(host, GW_CHILD), if covered { webview } else { client });
            }
            DestroyWindow(host);
        }
    }

    /// Explicit local integration test. Never read the app's contents or close it.
    #[test]
    #[ignore = "launches and temporarily embeds the installed DeepSeek Harness desktop window"]
    fn deepseek_desktop_window() {
        // Capture, restore and compare placement in the same coordinate space.
        // Unlike Tauri, the Rust test executable defaults to DPI-unaware.
        let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let client = Client::installed("DeepSeek Harness").expect("DeepSeek Harness installed");
        if client.find().is_none() {
            client.launch(&std::env::current_dir().unwrap()).unwrap();
        }
        let started = Instant::now();
        let w = loop {
            if let Some(w) = client.find() {
                break w;
            }
            assert!(started.elapsed() < Duration::from_secs(24), "no main window");
            std::thread::sleep(Duration::from_millis(200));
        };
        unsafe {
            let dpi = GetWindowDpiAwarenessContext(w.handle as HWND);
            let finish = prepare_hosting();
            let parent = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                windows_sys::w!("Sampan test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1420,
                820,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            finish();
            assert!(!parent.is_null());
            let original = w.placement.rcNormalPosition;
            let phase = w.attach(parent, false);
            let attached = GetParent(w.handle as HWND) == parent;
            let expected = slot(parent).unwrap();
            let mut actual = RECT::default();
            GetWindowRect(w.handle as HWND, &mut actual);
            let size = [actual.right - actual.left, actual.bottom - actual.top];
            let resized = if attached {
                SetWindowPos(parent, null_mut(), 0, 0, 1350, 750, SWP_NOACTIVATE | SWP_NOZORDER);
                w.fit(parent, false, false)
            } else {
                phase
            };
            let reduced = slot(parent).unwrap();
            GetWindowRect(w.handle as HWND, &mut actual);
            let after = [actual.right - actual.left, actual.bottom - actual.top];
            let restored = w.restore(parent);
            let top = GetParent(w.handle as HWND).is_null();
            let now = Window::capture(w.handle as HWND);
            let r = now.placement.rcNormalPosition;
            if top {
                DestroyWindow(parent);
            }
            SetThreadDpiAwarenessContext(prev);
            eprintln!(
                "phase={phase:?} attached={attached} size={size:?} expected={expected:?} resized={after:?} expected={reduced:?} restore={restored:?} top={top}"
            );
            assert!(w.alive() && top && attached);
            assert_ne!(
                AreDpiAwarenessContextsEqual(dpi, GetWindowDpiAwarenessContext(w.handle as HWND)),
                0
            );
            assert_eq!(phase, ChatPhase::Linked);
            assert_eq!(resized, ChatPhase::Linked);
            assert_eq!(size, expected[2..]);
            assert_eq!(after, reduced[2..]);
            assert_eq!(restored, ChatPhase::Detached);
            assert_eq!(
                now.style & (WS_CHILD | WS_CAPTION | WS_POPUP | WS_THICKFRAME),
                w.style & (WS_CHILD | WS_CAPTION | WS_POPUP | WS_THICKFRAME)
            );
            assert_eq!(
                [r.left, r.top, r.right, r.bottom],
                [original.left, original.top, original.right, original.bottom]
            );
        }
    }
}
