//! With the git of this computer, in folders of its own.

use sampan_git::{
    Action, ChangeKind, CommitRequest, Done, Error, Git, LogQuery, Operate, OperationKind, Pull, Repository,
    Reset, Running, Side, StartPoint, Target, Why,
};
use std::sync::Arc;
use tempfile::TempDir;

struct Place {
    root: TempDir,
    git: Arc<Git>,
}

impl Place {
    /// Without the settings of whoever runs the tests.
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join("settings");
        let text = "[user]\n\tname = Li\n\temail = li@example.com\n[init]\n\tdefaultBranch = main\n";
        std::fs::write(&settings, text).unwrap();
        let vars = [
            ("GIT_CONFIG_GLOBAL", settings.to_string_lossy().into_owned()),
            ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
        ];
        let git = Git {
            program: "git".into(),
            vars: vars.map(|(name, value)| (name.to_owned(), value)).into(),
        };
        Place {
            root,
            git: Arc::new(git),
        }
    }

    fn repository(&self, name: &str) -> Repository {
        let folder = self.root.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        self.git.init(&Running::quietly(), &folder).unwrap();
        self.open(name)
    }

    /// One with a file that says `one`.
    fn started(&self) -> Repository {
        let repo = self.repository("shop");
        write(&repo, "a.txt", "one\n");
        commit(&repo, "One", &["a.txt"]);
        repo
    }

    fn open(&self, name: &str) -> Repository {
        Repository::at(self.git.clone(), &self.root.path().join(name)).unwrap()
    }

    /// As it would be typed.
    fn plain(&self, folder: &str, args: &[&str]) {
        let mut command = self.git.command(&self.root.path().join(folder));
        command.args(args).output().unwrap();
    }
}

fn write(repo: &Repository, path: &str, text: &str) {
    let file = repo.absolute(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn read(repo: &Repository, path: &str) -> String {
    std::fs::read_to_string(repo.absolute(path)).unwrap()
}

fn owned(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| (*p).to_owned()).collect()
}

fn perform(repo: &Repository, action: Action) -> Result<Done, Error> {
    repo.perform(&Running::quietly(), &action)
}

/// Does what is refused, and returns why.
fn refused(repo: &Repository, action: Action) -> Why {
    let error = perform(repo, action).unwrap_err();
    println!("{error}");
    error.why().unwrap()
}

fn committing(message: &str, paths: &[&str]) -> Action {
    Action::Commit {
        request: CommitRequest {
            paths: owned(paths),
            message: message.to_owned(),
            ..CommitRequest::default()
        },
    }
}

fn commit(repo: &Repository, message: &str, paths: &[&str]) -> String {
    perform(repo, committing(message, paths)).unwrap().after.unwrap()
}

fn changes(repo: &Repository) -> Vec<(String, ChangeKind)> {
    let status = repo.status("").unwrap();
    status.changes.into_iter().map(|c| (c.path, c.kind)).collect()
}

fn everything() -> LogQuery {
    LogQuery {
        count: 100,
        ..LogQuery::default()
    }
}

fn subjects(repo: &Repository) -> Vec<String> {
    let log = repo.log(&everything()).unwrap();
    log.into_iter().map(|c| c.subject).collect()
}

fn start(name: &str) -> Action {
    Action::Checkout {
        to: StartPoint::NewBranch {
            name: name.to_owned(),
            from: String::new(),
        },
        carry: false,
    }
}

fn checkout(name: &str) -> Action {
    Action::Checkout {
        to: StartPoint::Branch {
            name: name.to_owned(),
        },
        carry: false,
    }
}

#[test]
fn only_what_was_chosen_is_committed() {
    let place = Place::new();
    let repo = place.repository("shop");
    assert!(repo.log(&everything()).unwrap().is_empty());
    assert_eq!(
        (repo.head().unwrap(), repo.branch().unwrap()),
        (None, Some("main".into()))
    );

    let notes = "notes [1] 备忘.txt";
    write(&repo, "src/Order.java", "class Order {}\n");
    write(&repo, notes, "later\n");
    commit(&repo, "First\n\nWith a reason", &["src/Order.java"]);
    assert_eq!(changes(&repo), [(notes.to_owned(), ChangeKind::Untracked)]);
    commit(&repo, "Notes", &[notes]);
    assert_eq!(
        refused(&repo, committing("Nothing", &[notes])),
        Why::NothingToCommit
    );

    write(&repo, "src/Order.java", "class Order { }\n");
    write(&repo, notes, "sooner\n");
    commit(&repo, "More space", &["src/Order.java"]);
    assert_eq!(changes(&repo), [(notes.to_owned(), ChangeKind::Modified)]);

    // Moved by hand, next to another new file.
    let (old, new) = ("src/Order.java", "src/Purchase.java");
    std::fs::rename(repo.absolute(old), repo.absolute(new)).unwrap();
    write(
        &repo,
        "src/New.java",
        "interface New { void nothing_like_the_other_one(); }\n",
    );
    let now = [
        (notes.to_owned(), ChangeKind::Modified),
        ("src/New.java".to_owned(), ChangeKind::Untracked),
        (new.to_owned(), ChangeKind::Renamed),
    ];
    assert_eq!(changes(&repo), now);
    let id = commit(&repo, "Another name", &[new]);
    let file = repo.details(&id).unwrap().files.remove(0);
    assert_eq!(
        (file.kind, file.from.as_deref()),
        (ChangeKind::Renamed, Some(old))
    );
    assert_eq!(changes(&repo), now[..2]);

    let query = LogQuery {
        path: Some(new.to_owned()),
        ..everything()
    };
    let history = repo.log(&query).unwrap();
    let history: Vec<_> = history
        .iter()
        .map(|c| (c.subject.as_str(), c.path.as_deref().unwrap_or("?")))
        .collect();
    assert_eq!(
        history,
        [("Another name", new), ("More space", old), ("First", old)]
    );

    let request = CommitRequest {
        message: "A better name".into(),
        amend: true,
        ..CommitRequest::default()
    };
    perform(&repo, Action::Commit { request }).unwrap();
    assert_eq!(subjects(&repo), ["A better name", "More space", "Notes", "First"]);
    assert_eq!(changes(&repo), now[..2]);

    let by_id = LogQuery {
        text: repo.head().unwrap().unwrap()[..9].to_owned(),
        ..everything()
    };
    assert_eq!(repo.log(&by_id).unwrap()[0].subject, "A better name");
    let by_word = LogQuery {
        text: "SPACE".into(),
        ..everything()
    };
    assert_eq!(repo.log(&by_word).unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn nobody_commits_under_a_name_that_git_has_made_up() {
    let place = Place::new();
    let repo = place.started();
    std::fs::write(place.root.path().join("settings"), "").unwrap();
    write(&repo, "a.txt", "two\n");
    assert_eq!(refused(&repo, committing("Two", &["a.txt"])), Why::Identity);
    // Nobody reads that name.
    perform(
        &repo,
        Action::Stash {
            message: String::new(),
            paths: vec![],
        },
    )
    .unwrap();

    write(&repo, "a.txt", "two\n");
    perform(
        &repo,
        Action::Identify {
            name: "Wang".to_owned(),
            email: "wang@example.com".to_owned(),
            everywhere: false,
        },
    )
    .unwrap();
    commit(&repo, "Two", &["a.txt"]);
    assert_eq!(repo.log(&everything()).unwrap()[0].author, "Wang");
}

#[test]
fn reading_runs_nothing_that_a_repository_brings_along() {
    let place = Place::new();
    let repo = place.repository("trap");
    write(&repo, "a.txt", "a\n");
    write(&repo, "b.txt", "a text that is moved and not forgotten\n");
    write(&repo, ".gitattributes", "*.txt filter=trap diff=trap\n");
    commit(&repo, "First", &["a.txt", "b.txt", ".gitattributes"]);

    let (sprung, trap) = (
        place.root.path().join("sprung"),
        place.root.path().join("trap.sh"),
    );
    // Git for Windows also runs shebang scripts with sh. Keep the script
    // path in shell form and put the marker beside it, regardless of cwd.
    std::fs::write(&trap, "#!/bin/sh\necho \"$@\" >> \"${0%/*}/sprung\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&trap, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let trap = trap.to_string_lossy().replace('\\', "/");
    for name in [
        "core.fsmonitor",
        "core.pager",
        "filter.trap.clean",
        "diff.external",
        "diff.trap.textconv",
        "gpg.program",
    ] {
        place.plain("trap", &["config", name, &trap]);
    }
    place.plain("trap", &["config", "filter.trap.required", "true"]);
    place.plain("trap", &["config", "log.showSignature", "true"]);
    // The same size, so that git has to look inside.
    write(&repo, "a.txt", "b\n");
    std::fs::rename(repo.absolute("b.txt"), repo.absolute("c.txt")).unwrap();

    let expected = [
        ("a.txt".to_owned(), ChangeKind::Modified),
        ("c.txt".to_owned(), ChangeKind::Renamed),
    ];
    assert_eq!(changes(&repo), expected);
    let id = repo.head().unwrap().unwrap();
    repo.log(&everything()).unwrap();
    repo.details(&id).unwrap();
    repo.refs().unwrap();
    repo.stashes().unwrap();
    repo.blame("a.txt", b"b\n").unwrap();
    assert_eq!(repo.contents("HEAD", "a.txt").unwrap().unwrap(), b"a\n");
    let said = std::fs::read_to_string(&sprung).unwrap_or_default();
    assert!(!sprung.exists(), "something was run: {said}");

    // Otherwise this test would not show anything.
    place.plain("trap", &["status"]);
    assert!(sprung.exists());
}

#[test]
fn a_conflict_is_decided_and_the_merge_is_finished() {
    let place = Place::new();
    let repo = place.started();
    perform(&repo, start("theirs")).unwrap();
    write(&repo, "a.txt", "two\n");
    write(&repo, "b.txt", "two\n");
    commit(&repo, "Two", &["a.txt", "b.txt"]);
    perform(&repo, checkout("main")).unwrap();
    write(&repo, "a.txt", "three\n");
    assert_eq!(refused(&repo, checkout("theirs")), Why::LocalChanges);
    write(&repo, "b.txt", "mine\n");
    commit(&repo, "Three", &["a.txt", "b.txt"]);

    let merge = || Action::Merge {
        name: "theirs".into(),
    };
    assert_eq!(refused(&repo, merge()), Why::Conflicts);
    let status = repo.status("").unwrap();
    let operation = status.operation.unwrap();
    assert_eq!(
        (operation.kind, operation.message.as_str()),
        (OperationKind::Merge, "Merge branch 'theirs'")
    );
    assert_eq!(status.changes[0].kind, ChangeKind::Conflict);
    assert!(status.changes[0].conflict.is_some_and(|c| c.ours && c.theirs));
    assert_eq!(repo.contents(":3", "a.txt").unwrap().unwrap(), b"two\n");

    let resolve = |side| Action::Resolve {
        paths: owned(&["a.txt"]),
        side,
    };
    perform(&repo, resolve(Side::Theirs)).unwrap();
    assert_eq!(read(&repo, "a.txt"), "two\n");
    assert_eq!(
        refused(&repo, committing("Too early", &["a.txt"])),
        Why::Conflicts
    );
    // Without markers it counts as resolved.
    let is_resolved = || repo.status("").unwrap().changes[1].conflict.unwrap().resolved;
    assert!(!is_resolved());
    write(&repo, "b.txt", "both\n");
    assert!(is_resolved());
    let id = commit(&repo, "Merged", &["a.txt", "b.txt"]);
    assert_eq!(repo.details(&id).unwrap().commit.parents.len(), 2);
    assert_eq!((repo.operation(), changes(&repo)), (None, Vec::new()));

    // Once more, and this time it is given up.
    perform(
        &repo,
        Action::Reset {
            id: "HEAD~1".into(),
            how: Reset::Hard,
        },
    )
    .unwrap();
    assert_eq!(refused(&repo, merge()), Why::Conflicts);
    perform(&repo, Action::Operate { what: Operate::Abort }).unwrap();
    assert_eq!((repo.operation(), read(&repo, "a.txt")), (None, "three\n".into()));
}

#[test]
fn a_rebase_goes_on_after_a_conflict() {
    let place = Place::new();
    let repo = place.started();
    perform(&repo, start("mine")).unwrap();
    write(&repo, "a.txt", "mine\n");
    commit(&repo, "Mine", &["a.txt"]);
    std::fs::remove_file(repo.absolute("a.txt")).unwrap();
    commit(&repo, "Gone", &["a.txt"]);
    perform(&repo, checkout("main")).unwrap();
    write(&repo, "a.txt", "theirs\n");
    commit(&repo, "Theirs", &["a.txt"]);
    perform(&repo, checkout("mine")).unwrap();

    assert_eq!(
        refused(&repo, Action::Rebase { onto: "main".into() }),
        Why::Conflicts
    );
    let operation = repo.operation().unwrap();
    assert_eq!(
        (operation.kind, operation.step, operation.steps),
        (OperationKind::Rebase, 1, 2)
    );
    assert_eq!(operation.branch.as_deref(), Some("mine"));
    write(&repo, "a.txt", "both\n");
    // The next one deletes what has changed.
    let go_on = || Action::Operate {
        what: Operate::Continue,
    };
    assert_eq!(refused(&repo, go_on()), Why::Conflicts);
    let sides = repo.status("").unwrap().changes[0].conflict.unwrap();
    assert!(sides.ours && !sides.theirs);
    assert_eq!(refused(&repo, go_on()), Why::Conflicts, "nobody has decided");
    let gone = Action::Resolve {
        paths: owned(&["a.txt"]),
        side: Side::Theirs,
    };
    perform(&repo, gone).unwrap();
    perform(&repo, go_on()).unwrap();
    assert_eq!(subjects(&repo), ["Gone", "Mine", "Theirs", "One"]);
    assert!(repo.operation().is_none() && !repo.absolute("a.txt").exists());
}

#[test]
fn two_people_work_on_one_branch() {
    let (place, quiet) = (Place::new(), Running::quietly());
    place.plain("", &["init", "--bare", "server"]);
    let url = place.root.path().join("server").to_string_lossy().into_owned();
    let push = || Action::Push {
        to: None,
        force: false,
    };
    let pull = |how| Action::Pull { how, carry: false };
    let mine = place.started();
    assert_eq!(refused(&mine, push()), Why::NoRemote);
    let remote = Action::Remote {
        name: "origin".into(),
        url: url.clone(),
    };
    perform(&mine, remote).unwrap();
    assert_eq!(refused(&mine, pull(Pull::Auto)), Why::NoUpstream);
    let outgoing = mine.outgoing(None).unwrap();
    assert_eq!((outgoing.exists, outgoing.commits.len()), (false, 1));
    perform(&mine, push()).unwrap();

    let folder = place.root.path().join("yours");
    place.git.clone_to(&quiet, &url, &folder).unwrap();
    let yours = place.open("yours");
    write(&yours, "b.txt", "b\n");
    commit(&yours, "B", &["b.txt"]);
    perform(&yours, push()).unwrap();

    write(&mine, "c.txt", "c\n");
    commit(&mine, "C", &["c.txt"]);
    assert_eq!(refused(&mine, push()), Why::Rejected);
    assert_eq!(refused(&mine, pull(Pull::Auto)), Why::Diverged);
    let upstream = mine.status("").unwrap().upstream.unwrap();
    assert_eq!(
        (upstream.name.as_str(), upstream.ahead, upstream.behind),
        ("origin/main", 1, 1)
    );
    let outgoing = mine.outgoing(None).unwrap();
    assert_eq!((outgoing.exists, outgoing.behind), (true, 1));
    assert_eq!(outgoing.commits[0].subject, "C");
    perform(&mine, pull(Pull::Rebase)).unwrap();
    perform(&mine, push()).unwrap();

    perform(&yours, pull(Pull::Auto)).unwrap();
    assert_eq!(read(&yours, "c.txt"), "c\n");
    let refs = yours.refs().unwrap();
    let own = refs.branches.iter().find(|b| b.remote.is_none()).unwrap();
    assert_eq!(
        (own.name.as_str(), own.current, own.ahead, own.behind),
        ("main", true, 0, 0)
    );
    assert!(
        refs.branches
            .iter()
            .any(|b| b.remote.as_deref() == Some("origin") && b.name == "main")
    );

    // A branch that was started from one on the server does not go there.
    place.plain(
        "yours",
        &["checkout", "-b", "feature/pay", "--track", "origin/main"],
    );
    let target = |name: &str| Target {
        remote: "origin".into(),
        name: name.into(),
    };
    let outgoing = yours.outgoing(None).unwrap();
    assert_eq!(outgoing.targets, [target("feature/pay"), target("main")]);
    assert!(outgoing.commits.is_empty() && !outgoing.exists);
    perform(&yours, push()).unwrap();
    assert_eq!(
        yours.status("").unwrap().upstream.unwrap().name,
        "origin/feature/pay"
    );
    let gone = Action::DeleteRemoteBranch {
        remote: "origin".into(),
        name: "feature/pay".into(),
    };
    perform(&yours, gone).unwrap();
    assert!(yours.status("").unwrap().upstream.unwrap().gone);
}

#[test]
fn changes_are_put_aside_and_come_back() {
    let place = Place::new();
    let repo = place.started();
    write(&repo, "a.txt", "changed\n");
    write(&repo, "new.txt", "new\n");

    let stash = |message: &str, paths: &[&str]| Action::Stash {
        message: message.to_owned(),
        paths: owned(paths),
    };
    perform(&repo, stash("For later", &[])).unwrap();
    assert!(changes(&repo).is_empty());
    assert_eq!(refused(&repo, stash("Again", &[])), Why::NothingToCommit);
    let first = repo.stashes().unwrap().remove(0);
    assert_eq!(
        (first.branch.as_str(), first.message.as_str()),
        ("main", "For later")
    );
    let files: Vec<_> = repo
        .stashed(&first.id)
        .unwrap()
        .into_iter()
        .map(|c| c.path)
        .collect();
    assert_eq!(files, ["a.txt", "new.txt"]);
    let back = Action::Unstash {
        id: first.id,
        keep: false,
    };
    perform(&repo, back).unwrap();
    assert_eq!((changes(&repo).len(), repo.stashes().unwrap().len()), (2, 0));
    perform(&repo, stash("", &["new.txt"])).unwrap();
    assert_eq!(changes(&repo), [("a.txt".to_owned(), ChangeKind::Modified)]);
    let second = repo.stashes().unwrap().remove(0);
    assert_eq!(second.message, "");
    perform(
        &repo,
        Action::DropStash {
            id: second.id.clone(),
        },
    )
    .unwrap();
    let again = Action::KeepStash {
        id: second.id,
        message: "On main: Found again".into(),
    };
    perform(&repo, again).unwrap();
    assert_eq!(repo.stashes().unwrap()[0].message, "Found again");

    let carried = Action::Checkout {
        to: StartPoint::NewBranch {
            name: "next".into(),
            from: "main".into(),
        },
        carry: true,
    };
    perform(&repo, carried).unwrap();
    assert_eq!(
        (read(&repo, "a.txt"), repo.branch().unwrap()),
        ("changed\n".into(), Some("next".into()))
    );

    let blame = repo.blame("a.txt", b"one\nnot saved\n").unwrap();
    assert_eq!(blame.lines, [0, 1]);
    assert_eq!(blame.commits[1].id, "");
}

#[test]
fn what_was_thrown_away_comes_back() {
    let place = Place::new();
    let repo = place.started();
    let long = "a text that is long enough to be found again\n";
    write(&repo, "b.txt", long);
    commit(&repo, "Two", &["b.txt"]);
    write(&repo, "a.txt", "changed\n");
    write(&repo, "new.txt", "new\n");
    std::fs::rename(repo.absolute("b.txt"), repo.absolute("moved.txt")).unwrap();
    let before = changes(&repo);
    assert_eq!(before.len(), 3);

    let all = owned(&["a.txt", "new.txt", "moved.txt"]);
    let undo = perform(&repo, Action::Rollback { paths: all })
        .unwrap()
        .undo
        .unwrap();
    assert_eq!(
        (read(&repo, "a.txt"), read(&repo, "b.txt")),
        ("one\n".into(), long.into())
    );
    assert_eq!(changes(&repo), [("new.txt".to_owned(), ChangeKind::Untracked)]);
    perform(&repo, Action::Undo { undo }).unwrap();
    assert_eq!(changes(&repo), before);

    let older = Action::Restore {
        id: "HEAD".into(),
        paths: owned(&["a.txt"]),
    };
    let undo = perform(&repo, older).unwrap().undo.unwrap();
    assert_eq!(read(&repo, "a.txt"), "one\n");
    perform(&repo, Action::Undo { undo }).unwrap();
    assert_eq!(read(&repo, "a.txt"), "changed\n");

    let reset = Action::Reset {
        id: "HEAD~1".into(),
        how: Reset::Hard,
    };
    let undo = perform(&repo, reset).unwrap().undo.unwrap();
    assert_eq!(
        (subjects(&repo), read(&repo, "a.txt")),
        (owned(&["One"]), "one\n".into())
    );
    perform(&repo, Action::Undo { undo }).unwrap();
    assert_eq!(
        (subjects(&repo), read(&repo, "a.txt")),
        (owned(&["Two", "One"]), "changed\n".into())
    );
}
