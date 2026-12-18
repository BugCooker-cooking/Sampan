//! The repositories of a project: what has changed in them, and what the user
//! does with them.

use crate::Shared;
use crate::error::{ErrorCode, HostError, Result};
use crate::event::Event;
use crate::files::{self, LineEnds, is_excluded_dir};
use crate::project::Project;
use notify::{RecursiveMode, Watcher};
use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use sampan_git::ask::Asker;
use sampan_git::{Action, Blame, Done, Git, Repository, Running, Status};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use ts_rs::TS;

/// What is shown about the repositories of a project all the time.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GitState {
    /// `None` if git is not installed.
    pub version: Option<String>,
    /// Git is too old to be used.
    pub outdated: bool,
    pub repositories: Vec<GitRepository>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GitRepository {
    /// The folder of its files. Questions about it name it by this.
    pub root: String,
    pub name: String,
    pub status: Status,
    /// Different whenever a branch, a tag or a stash has changed.
    pub refs: String,
    /// Why git does not want to look at it.
    pub trouble: Option<HostError>,
}

/// A file as it was at some time.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GitText {
    /// `None` if there is nothing to show.
    pub text: Option<String>,
    /// The file was not there.
    pub missing: bool,
}

/// What a commit starts from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GitDraft {
    /// The message of the last commit, to change it.
    pub last: String,
    /// What the user wants every message to start from.
    pub template: String,
    /// Who makes the commits. Empty if git does not know.
    pub name: String,
    pub email: String,
}

/// Something that git or ssh want to know.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GitQuestion {
    pub id: u32,
    /// What has led to the question.
    pub task: u32,
    pub text: String,
    pub kind: GitQuestionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GitQuestionKind {
    Text,
    Secret,
    /// To be answered with `yes` or not at all.
    Confirm,
}

impl GitQuestionKind {
    fn of(text: &str) -> Self {
        if text.contains("(yes/no") {
            GitQuestionKind::Confirm
        } else if text.starts_with("Username") {
            GitQuestionKind::Text
        } else {
            GitQuestionKind::Secret
        }
    }
}

/// The task that waits for an answer, and where the answer goes.
type Waiting = (u32, Sender<Option<String>>);

/// What the user has asked git to do, by numbers the user interface chooses.
#[derive(Default)]
pub struct GitTasks {
    running: Mutex<HashMap<u32, Arc<Running>>>,
    questions: Mutex<HashMap<u32, Waiting>>,
    next: AtomicU32,
}

impl GitTasks {
    /// Ends git. What it has done so far stays.
    pub fn cancel(&self, task: u32) {
        let running = self.running.lock().get(&task).cloned();
        if let Some(running) = running {
            running.cancel();
        }
    }

    pub fn cancel_all(&self) {
        let all: Vec<_> = self.running.lock().values().cloned().collect();
        all.iter().for_each(|running| running.cancel());
    }

    pub fn answer(&self, question: u32, answer: Option<String>) {
        if let Some((_, send)) = self.questions.lock().remove(&question) {
            let _ = send.send(answer);
        }
    }
}

impl Shared {
    /// Git and its version. It can be installed while the IDE is running.
    fn git(&self) -> Option<(Arc<Git>, String, bool)> {
        let mut known = self.git.lock();
        if known.is_none() {
            let machine = self.machine();
            let git = Git {
                program: sampan_toolchain::git::locate(machine)?,
                vars: machine.vars.clone().into_iter().collect(),
            };
            let (version, is_new_enough) = git.version().ok()?;
            *known = Some((Arc::new(git), version, !is_new_enough));
        }
        known.clone()
    }

    /// Does something that can take long, ask questions and be cancelled.
    pub fn git_task<T>(
        self: &Arc<Self>,
        project: u32,
        task: u32,
        work: impl FnOnce(&Running) -> sampan_git::Result<T>,
    ) -> Result<T> {
        let shared = Arc::downgrade(self);
        let asker = Asker::start(move |question| shared.upgrade()?.ask(task, question))?;
        let shared = self.clone();
        let running = Running::new(asker.vars(&std::env::current_exe()?), move |line| {
            shared.sink.send(Event::GitOutput {
                project,
                task,
                text: line.to_owned(),
            });
        });
        let running = Arc::new(running);
        self.git_tasks.running.lock().insert(task, running.clone());
        let result = work(&running);
        self.git_tasks.running.lock().remove(&task);
        // Nobody needs the answers any more.
        self.git_tasks.questions.lock().retain(|_, (t, _)| *t != task);
        Ok(result?)
    }

    fn ask(&self, task: u32, text: &str) -> Option<String> {
        let id = self.git_tasks.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (send, receive) = channel();
        self.git_tasks.questions.lock().insert(id, (task, send));
        self.sink.send(Event::GitQuestion {
            question: GitQuestion {
                id,
                task,
                text: text.trim().to_owned(),
                kind: GitQuestionKind::of(text),
            },
        });
        receive.recv().ok().flatten()
    }

    /// Copies a repository into a new folder, and returns that.
    pub fn clone_repository(self: &Arc<Self>, task: u32, url: &str, folder: &Path) -> Result<String> {
        let (git, ..) = self.git().ok_or_else(no_git)?;
        if !folder.is_absolute() || folder.read_dir().is_ok_and(|mut d| d.next().is_some()) {
            return Err(HostError::invalid(format!("{} is not empty", folder.display())));
        }
        self.git_task(0, task, |running| git.clone_to(running, url, folder))?;
        Ok(folder.to_string_lossy().into_owned())
    }
}

/// What a project knows about its repositories.
#[derive(Default)]
pub struct Repositories {
    list: RwLock<Vec<Arc<Repository>>>,
    state: Mutex<GitState>,
    /// What git leaves alone. Changes there are of no interest.
    ignored: RwLock<HashSet<PathBuf>>,
    /// Someone is about to look.
    wanted: AtomicBool,
    /// Held while looking. Not before this time again.
    looking: Mutex<Option<Instant>>,
}

impl Project {
    pub fn git_state(&self) -> GitState {
        self.git.state.lock().clone()
    }

    pub fn repository(&self, root: &str) -> Result<Arc<Repository>> {
        let list = self.git.list.read();
        let found = list.iter().find(|r| r.top == Path::new(root)).cloned();
        found.ok_or_else(|| HostError::not_found("the repository"))
    }

    /// Looks for repositories, and at what has changed in them.
    pub fn find_repositories(&self) -> GitState {
        if let Some((git, _, false)) = self.shared.git() {
            let found = find(&self.root, &git, &self.shared.machine().home);
            if let Some(watcher) = &mut *self.watcher.lock() {
                for repo in found.iter().filter(|r| !r.common.starts_with(&self.root)) {
                    let _ = watcher.watch(&repo.common, RecursiveMode::Recursive);
                }
            }
            *self.git.list.write() = found;
        }
        self.look_at_git(&mut self.git.looking.lock())
    }

    /// Finds out soon what has changed. This does not happen all the time, even
    /// if files change all the time.
    pub fn look_at_git_soon(self: &Arc<Self>) {
        if self.git.wanted.swap(true, Ordering::SeqCst) {
            return;
        }
        let project = self.clone();
        std::thread::spawn(move || {
            let mut looking = project.git.looking.lock();
            if let Some(rest) = looking.and_then(|until| until.checked_duration_since(Instant::now())) {
                std::thread::sleep(rest);
            }
            project.git.wanted.store(false, Ordering::SeqCst);
            project.look_at_git(&mut looking);
        });
    }

    fn look_at_git(&self, looking: &mut Option<Instant>) -> GitState {
        let start = Instant::now();
        let list = self.git.list.read().clone();
        let version = self
            .shared
            .git()
            .map(|(_, version, outdated)| (version, outdated));
        let state = GitState {
            outdated: version.as_ref().is_some_and(|(_, outdated)| *outdated),
            version: version.map(|(version, _)| version),
            repositories: list.par_iter().map(|repo| self.look_at(repo)).collect(),
        };
        let ignored = list.iter().zip(&state.repositories);
        let ignored = ignored.flat_map(|(repo, view)| view.status.ignored.iter().map(|p| repo.absolute(p)));
        *self.git.ignored.write() = ignored.collect();
        let is_new = std::mem::replace(&mut *self.git.state.lock(), state.clone()) != state;
        if is_new {
            self.shared.sink.send(Event::Git {
                project: self.id,
                state: Box::new(state.clone()),
            });
        }
        // At most a sixth of the time is spent on this.
        *looking = Some(Instant::now() + (start.elapsed() * 5).min(Duration::from_secs(10)));
        state
    }

    fn look_at(&self, repo: &Repository) -> GitRepository {
        // The project can be one folder of many.
        let scope = repo.relative(&self.root).unwrap_or_default();
        let (status, trouble) = match repo.status(&scope) {
            Ok(status) => (status, None),
            Err(e) => (Status::default(), Some(e.into())),
        };
        GitRepository {
            root: repo.top.to_string_lossy().into_owned(),
            name: repo
                .top
                .file_name()
                .unwrap_or(OsStr::new("/"))
                .to_string_lossy()
                .into_owned(),
            status,
            refs: repo.fingerprint().unwrap_or_default(),
            trouble,
        }
    }

    /// Looks again if a change on disk can have made a difference for git.
    pub fn changed_for_git(self: &Arc<Self>, changed: &BTreeSet<PathBuf>) {
        let is_repository =
            |p: &PathBuf| p.file_name() == Some(OsStr::new(".git")) || p.ends_with(".git/HEAD");
        if changed.iter().any(is_repository) {
            let project = self.clone();
            std::thread::spawn(move || project.find_repositories());
            return;
        }
        let list = self.git.list.read();
        let ignored = self.git.ignored.read();
        let is_seen = |path: &PathBuf| {
            let is_inside = |r: &Arc<Repository>| path.starts_with(&r.dir) || path.starts_with(&r.common);
            match list.iter().any(is_inside) {
                true => list.iter().any(|r| r.is_concerned_by(path)),
                false => !path.ancestors().any(|above| ignored.contains(above)),
            }
        };
        if !list.is_empty() && changed.iter().any(is_seen) {
            self.look_at_git_soon();
        }
    }

    pub fn act_on_git(self: &Arc<Self>, repo: &Repository, task: u32, action: &Action) -> Result<Done> {
        let done = self
            .shared
            .git_task(self.id, task, |running| repo.perform(running, action));
        // Also after a refusal: there can be conflicts now.
        self.look_at_git(&mut self.git.looking.lock());
        done
    }

    pub fn start_repository(self: &Arc<Self>, task: u32) -> Result<GitState> {
        let (git, ..) = self.shared.git().ok_or_else(no_git)?;
        self.shared
            .git_task(self.id, task, |running| git.init(running, &self.root))?;
        Ok(self.find_repositories())
    }

    /// Tells git to leave a file or a folder alone.
    pub fn ignore(&self, repo: &Repository, path: &str) -> Result<()> {
        let target = repo.absolute(path);
        // Files above the project are none of our business.
        let folder = if self.root.starts_with(&repo.top) {
            &self.root
        } else {
            &repo.top
        };
        let inside = target
            .strip_prefix(folder)
            .map_err(|_| HostError::invalid("the file is outside the project"))?;
        let file = folder.join(".gitignore");
        let mut text = std::fs::read_to_string(&file).unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&pattern(inside, target.is_dir()));
        text.push('\n');
        Ok(std::fs::write(file, text)?)
    }
}

/// What `.gitignore` says for exactly one file.
fn pattern(path: &Path, is_dir: bool) -> String {
    let mut out = String::new();
    for part in path.iter() {
        out.push('/');
        for c in part.to_string_lossy().chars() {
            if matches!(c, '*' | '?' | '[' | ']' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
    }
    if is_dir {
        out.push('/');
    } else if out.ends_with(' ') {
        out.insert(out.len() - 1, '\\');
    }
    out
}

/// The repository around a folder, and those below it: submodules, or a folder
/// with several projects.
fn find(root: &Path, git: &Arc<Git>, home: &Path) -> Vec<Arc<Repository>> {
    const DEEP: usize = 4;
    let around = Repository::around(git.clone(), root)
        // Some keep the settings in their home folder in one.
        .filter(|repo| repo.top == root || repo.top != home);
    let mut found: Vec<_> = around.into_iter().collect();
    let mut level = vec![root.to_path_buf()];
    for _ in 0..DEEP {
        let mut next = Vec::new();
        for entry in level
            .iter()
            .filter_map(|dir| dir.read_dir().ok())
            .flatten()
            .flatten()
        {
            let path = entry.path();
            // This does not follow links.
            if entry.file_type().is_ok_and(|t| t.is_dir()) && !is_excluded_dir(&path) {
                found.extend(Repository::at(git.clone(), &path));
                next.push(path);
            }
        }
        level = next;
    }
    found.sort_by(|a, b| a.top.cmp(&b.top));
    found.into_iter().map(Arc::new).collect()
}

fn no_git() -> HostError {
    HostError::new(ErrorCode::NoGit, "git is not installed")
}

pub fn text_at(repo: &Repository, at: &str, path: &str) -> Result<GitText> {
    let Some(size) = repo.size(at, path)? else {
        return Ok(GitText {
            text: None,
            missing: true,
        });
    };
    let bytes = match size as u64 <= files::MAX_TEXT {
        true => repo.contents(at, path)?,
        false => None,
    };
    Ok(GitText {
        text: bytes
            .and_then(files::decode)
            .map(|(text, _)| LineEnds::split_off(text).0),
        missing: false,
    })
}

pub fn draft(repo: &Repository) -> Result<GitDraft> {
    let last = match repo.head()? {
        Some(id) => repo.details(&id)?.message,
        None => String::new(),
    };
    let template = repo
        .setting_path("commit.template")
        .map(|path| repo.top.join(path));
    let template = template
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let without_advice: Vec<&str> = template.lines().filter(|l| !l.starts_with('#')).collect();
    Ok(GitDraft {
        last,
        template: without_advice.join("\n").trim_end().to_owned(),
        name: repo.setting("user.name").unwrap_or_default(),
        email: repo.setting("user.email").unwrap_or_default(),
    })
}

pub fn blame(
    repo: &Repository,
    path: &str,
    text: &str,
    encoding: &str,
    line_ends: LineEnds,
) -> Result<Blame> {
    let text = line_ends.put_back(text);
    Ok(repo.blame(path, &files::encode(&text, encoding)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_fit_one_file_only() {
        assert_eq!(pattern(Path::new("logs"), true), "/logs/");
        assert_eq!(
            pattern(&Path::new("a").join("b [1]*.txt"), false),
            "/a/b \\[1\\]\\*.txt"
        );
        assert_eq!(pattern(Path::new("#odd "), false), "/#odd\\ ");
    }

    #[test]
    fn questions_are_told_apart() {
        let kind = GitQuestionKind::of;
        assert_eq!(kind("Username for 'https://github.com': "), GitQuestionKind::Text);
        assert_eq!(
            kind("Password for 'https://li@github.com': "),
            GitQuestionKind::Secret
        );
        assert_eq!(
            kind("Enter passphrase for key '/home/li/.ssh/id': "),
            GitQuestionKind::Secret
        );
        assert_eq!(
            kind("Are you sure you want to continue connecting (yes/no/[fingerprint])? "),
            GitQuestionKind::Confirm
        );
    }
}
