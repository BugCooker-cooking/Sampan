import { useEffect, useRef, useState } from "react";
import { Archive, ArchiveRestore, Check, ChevronDown, CircleCheck, ChevronRight, ChevronsDownUp, Ellipsis, FolderTree, GitBranch, History, RefreshCw, TriangleAlert, Undo2 } from "lucide-react";
import type { GitChange } from "../bindings/GitChange";
import type { GitRepository } from "../bindings/GitRepository";
import type { GitStash } from "../bindings/GitStash";
import { shortcut } from "../actions";
import { arrange, type Line } from "../changes";
import { when } from "../dates";
import { open } from "../editor/documents";
import {
  act, changeGit, commit, deleteFiles, dropStash, git, introduce, isTicked, mine, others, proceed, refreshGit, rollback, run, selectedIn, showChange, showHistory, showPush,
  startRepository, stash, tick, tickedIn, useGit, writeMessage,
} from "../git";
import { call } from "../host/api";
import { isMac, joinPath } from "../host/platform";
import { type Key, useT } from "../i18n";
import { type MenuItem, projectId, report, set, toast } from "../state";
import { ChangedFile, ChangeList } from "./Changes";
import { Empty, FolderIcon, IconButton, Menu, Rows, Splitter, useFlag, useSize } from "./common";
import { PanelHeader } from "./PanelHeader";

/** Says what is missing before there is anything to list. */
export function NoRepository() {
  const t = useT();
  const state = useGit((s) => s.state);
  if (!state) return <p className="empty">{t("git.looking")}</p>;
  if (!state.version) {
    return (
      <div className="empty">
        <p>{t("git.missing")}</p>
        <p className="hint">{t(isMac ? "git.installMac" : "git.installOther")}</p>
        <button type="button" className="button" onClick={() => void refreshGit().catch(report)}>{t("git.lookAgain")}</button>
      </div>
    );
  }
  if (state.outdated) return <p className="empty">{t("git.outdated", { version: state.version })}</p>;
  return (
    <div className="empty">
      <p>{t("git.none")}</p>
      <button type="button" className="button primary" onClick={() => void startRepository().catch(report)}><GitBranch size={14} /> {t("git.init")}</button>
    </div>
  );
}

function Tick({ ticked, of, label, onChange }: { ticked: number; of: number; label: string; onChange: (wanted: boolean) => void }) {
  return (
    <input
      type="checkbox" aria-label={label} checked={of > 0 && ticked === of} tabIndex={-1}
      ref={(box) => void (box && (box.indeterminate = ticked > 0 && ticked < of))}
      onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onChange={() => onChange(ticked < of)}
    />
  );
}

const conflictsIn = ({ status }: GitRepository) => status.changes.filter((change) => change.kind === "conflict" && !change.conflict?.resolved).length;

/** What git is in the middle of, and how to go on. */
function Unfinished({ repo }: { repo: GitRepository }) {
  const t = useT();
  const { operation } = repo.status;
  if (!operation) return null;
  const left = conflictsIn(repo);
  const isRebase = operation.kind === "rebase";
  const title = t(`git.doing.${operation.kind}` as Key) + (operation.steps > 0 ? ` ${operation.step}/${operation.steps}` : "");
  return (
    <div className="notice">
      <strong><TriangleAlert size={14} /> {title}</strong>
      <p>{left > 0 ? t("git.conflictsLeft", { count: left }) : t("git.noConflictsLeft")}{isRebase && operation.branch ? ` · ${operation.branch}` : ""}</p>
      <div className="inline">
        <button type="button" className="button primary" disabled={left > 0} onClick={() => void proceed(repo).catch(report)}>{t("git.continue")}</button>
        {operation.kind !== "merge" && <button type="button" className="button" onClick={() => run(repo.root, { kind: "operate", what: "skip" })}>{t("git.skip")}</button>}
        <button type="button" className="button" onClick={() => run(repo.root, { kind: "operate", what: "abort" })}>{t("git.abort")}</button>
      </div>
    </div>
  );
}

/** Git does not want to look at a repository. */
function Distrusted({ repo }: { repo: GitRepository }) {
  const t = useT();
  if (!repo.trouble) return null;
  return (
    <div className="notice">
      <strong><TriangleAlert size={14} /> {repo.name}</strong>
      <p>{repo.trouble.why === "distrusted" ? t("git.trustHint") : repo.trouble.message}</p>
      {repo.trouble.why === "distrusted" && <button type="button" className="button" onClick={() => void act(repo.root, { kind: "trust" }, { quiet: true }).then(refreshGit).catch(report)}>{t("git.trust")}</button>}
    </div>
  );
}

export function Commit() {
  const t = useT();
  const state = useGit((s) => s.state);
  const ticks = useGit((s) => s.ticks);
  const selected = useGit((s) => s.selected);
  const [byFolder, setByFolder] = useFlag("commit.byFolder", false);
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [cursor, setCursor] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [size, setSize] = useSize("message", 168);
  const repositories = state?.repositories ?? [];
  const lines = arrange(repositories, closed, byFolder);
  const at = lines.findIndex((line) => line.key === cursor);

  if (!state?.version || state.outdated || repositories.length === 0) {
    return <section className="panel commit"><PanelHeader title={t("panel.commit")} /><NoRepository /></section>;
  }

  const listed = (repo: string) => lines.flatMap((line) => (line.kind === "file" && line.repo.root === repo ? [line.change] : []));
  const show = (line: Line, keep = false) => {
    if (line.kind !== "file") return;
    void showChange(line.repo.root, line.change, { now: true }, listed(line.repo.root), { calm: !keep, keep }).catch(report);
  };
  const openFile = (line: Line) => {
    if (line.kind !== "file") return;
    if (line.change.kind === "deleted") show(line, true);
    else void open({ path: joinPath(line.repo.root, line.change.path), libraryType: null }).catch(report);
  };
  const fold = (key: string, wanted?: boolean) => setClosed((all) => {
    const next = new Set(all);
    if (wanted ?? all.has(key)) next.delete(key);
    else next.add(key);
    return next;
  });
  const select = (line: Line, e?: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }) => {
    setCursor(line.key);
    if (line.kind !== "file") return changeGit({ selected: new Set() });
    const key = line.key;
    if (e?.shiftKey && at >= 0) {
      const to = lines.indexOf(line);
      const range = lines.slice(Math.min(at, to), Math.max(at, to) + 1).filter((x) => x.kind === "file").map((x) => x.key);
      return changeGit({ selected: new Set(range) });
    }
    if (e && (isMac ? e.metaKey : e.ctrlKey)) {
      const next = new Set(selected);
      if (!next.delete(key)) next.add(key);
      return changeGit({ selected: next });
    }
    changeGit({ selected: new Set([key]) });
  };

  const keyDown = (e: React.KeyboardEvent) => {
    const line = lines[at];
    const move = (to: number) => {
      const next = lines[Math.min(lines.length - 1, Math.max(0, to))];
      if (!next) return;
      select(next, e.shiftKey ? { shiftKey: true, metaKey: false, ctrlKey: false } : undefined);
      if (!e.shiftKey) show(next);
    };
    const isFoldable = line?.kind === "group" || line?.kind === "folder";
    if (e.key === "ArrowDown") move(at + 1);
    else if (e.key === "ArrowUp") move(at - 1);
    else if (e.key === "ArrowRight" && isFoldable) line.open ? move(at + 1) : fold(line.key, true);
    else if (e.key === "ArrowLeft" && isFoldable && line.open) fold(line.key, false);
    else if (e.key === " " && line) {
      const chosen = line.kind === "file" ? selectedIn(line.repo, selected) : line.changes;
      const changes = chosen.length > 0 ? chosen : line.kind === "file" ? [line.change] : [];
      tick(line.repo.root, changes, changes.some((change) => !isTicked(ticks, line.repo.root, change)));
    } else if ((e.key === "Enter" || (e.code === "KeyD" && (isMac ? e.metaKey : e.ctrlKey))) && line) show(line, true);
    else if (e.key === "F4" && line) openFile(line);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const menuFor = (line: Line): MenuItem[] => {
    const { repo } = line;
    const root = repo.root;
    const chosen = line.kind !== "file" ? line.changes : selected.has(line.key) ? selectedIn(repo, selected) : [line.change];
    const [first] = chosen;
    const all = (...kinds: GitChange["kind"][]) => chosen.length > 0 && chosen.every((change) => kinds.includes(change.kind));
    const paths = chosen.map((change) => change.path);
    const items: MenuItem[] = [];
    if (line.kind === "file") {
      items.push({ label: t("diff.show"), hint: isMac ? "⌘D" : "Ctrl+D", run: () => show(line, true) });
      if (line.change.kind !== "deleted") items.push({ label: t("git.openFile"), hint: "F4", run: () => openFile(line) });
    }
    if (all("conflict")) {
      items.push(
        { label: t("git.useMine"), separated: true, run: () => run(root, { kind: "resolve", paths, side: mine(repo) }) },
        { label: t("git.useTheirs"), run: () => run(root, { kind: "resolve", paths, side: others(repo) }) },
        { label: t("git.markResolved"), run: () => run(root, { kind: "resolve", paths, side: "file" }) },
      );
    }
    if (chosen.some((change) => change.kind !== "untracked" && change.kind !== "conflict")) items.push({ label: t("git.rollback"), hint: shortcut("rollback"), separated: true, run: () => void rollback(root, chosen).catch(report) });
    if (chosen.length > 0 && !chosen.some((change) => change.kind === "conflict")) items.push({ label: t("git.stashThese"), run: () => void stash(root, chosen).catch(report) });
    if (first && all("untracked")) {
      items.push({ label: t("git.ignore"), separated: true, run: () => void ignore(root, paths).catch(report) });
      items.push({ label: t("tree.delete"), run: () => set({ dialog: { kind: "confirm", title: chosen.length === 1 ? t("tree.deleteConfirm", { name: first.path }) : t("git.deleteConfirm", { count: chosen.length }), done: () => void deleteFiles(root, chosen).catch(report) } }) });
    }
    if (line.kind === "file") {
      if (line.change.kind !== "untracked" && line.change.kind !== "added") items.push({ label: t("git.history"), separated: true, run: () => showHistory(joinPath(root, line.change.from ?? line.change.path)) });
      items.push({ label: t("tree.copyPath"), run: () => void navigator.clipboard.writeText(joinPath(root, line.change.path)) });
    }
    return items;
  };
  const ignore = async (repo: string, paths: string[]) => {
    for (const path of paths) await call("git.ignore", { project: projectId(), repo, path });
  };

  const hasChanges = repositories.some((repo) => repo.status.changes.length > 0);
  const chosen = repositories.filter((repo) => selectedIn(repo, selected).some((change) => change.kind !== "untracked"));
  const toStash = repositories.filter((repo) => repo.status.changes.length > 0 && !repo.status.operation);

  return (
    <section className="panel commit">
      <PanelHeader title={t("panel.commit")}>
        <IconButton icon={Undo2} label={`${t("git.rollback")} ${shortcut("rollback")}`} disabled={chosen.length === 0} onClick={() => chosen.forEach((repo) => void rollback(repo.root, selectedIn(repo, selected)).catch(report))} />
        <IconButton icon={Archive} label={t("git.stashAllChanges")} disabled={toStash.length === 0} onClick={() => toStash[0] && void stash(toStash[0].root, []).catch(report)} />
        <IconButton icon={FolderTree} label={t("git.byFolder")} active={byFolder} onClick={() => setByFolder(!byFolder)} />
        <IconButton icon={ChevronsDownUp} label={t("git.foldAll")} disabled={!hasChanges} onClick={() => setClosed(new Set(lines.filter((line) => line.kind === "group" || line.kind === "folder").map((line) => line.key)))} />
        <IconButton icon={RefreshCw} label={t("tree.refresh")} onClick={() => void refreshGit().catch(report)} />
      </PanelHeader>
      {repositories.map((repo) => <Distrusted key={repo.root} repo={repo} />)}
      {repositories.map((repo) => <Unfinished key={repo.root} repo={repo} />)}
      <Rows
        items={lines} selected={at} tabIndex={0} onKeyDown={keyDown} role="tree" empty={<Empty icon={CircleCheck}>{t("git.clean")}</Empty>}
        render={(line, _, style) => {
          const isSelected = line.kind === "file" ? selected.has(line.key) : line.key === cursor;
          const changes = line.kind === "file" ? [line.change] : line.changes;
          const ticked = changes.filter((change) => isTicked(ticks, line.repo.root, change)).length;
          const pad = line.kind === "repository" ? 8 : line.kind === "group" ? 8 : 24 + line.depth * 15;
          return (
            <div
              key={line.key} role="treeitem" aria-selected={isSelected} className={`row ${line.kind === "file" ? "change" : line.kind} ${isSelected ? "selected" : ""}`} style={{ ...style, paddingLeft: pad }}
              title={line.kind === "file" ? line.change.path : undefined}
              onClick={(e) => {
                select(line, e);
                if (line.kind === "file") {
                  if (!e.shiftKey && !e.metaKey && !e.ctrlKey) show(line);
                } else if (line.kind !== "repository") fold(line.key);
              }}
              onDoubleClick={() => openFile(line)}
              onContextMenu={(e) => {
                e.preventDefault();
                if (!selected.has(line.key)) select(line);
                setMenu({ x: e.clientX, y: e.clientY, items: menuFor(line) });
              }}
            >
              {line.kind !== "file" && line.kind !== "repository" && <span className="chevron">{line.open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}</span>}
              {line.kind !== "repository" && <Tick ticked={ticked} of={changes.length} label={line.kind === "file" ? line.change.path : t("git.tickAll")} onChange={(wanted) => tick(line.repo.root, changes, wanted)} />}
              {line.kind === "repository" && <><GitBranch className="icon tone-plain" size={14} /><span className="name">{line.repo.name}</span><span className="detail">{line.repo.status.branch}</span><span className="count">{line.changes.length}</span></>}
              {line.kind === "group" && <><span className="name">{t(`git.group.${line.group}`)}</span><span className="count">{line.changes.length}</span></>}
              {line.kind === "folder" && <><FolderIcon open={line.open} /><span className="name">{line.name}</span><span className="count">{line.changes.length}</span></>}
              {line.kind === "file" && (
                <ChangedFile change={line.change} withFolder={!byFolder}>
                  {line.change.kind === "conflict" && (line.change.conflict?.resolved ? <span className="settled"><Check size={12} /> {t("git.resolved")}</span> : (
                    <span className="sides">
                      <button type="button" className="link" onClick={(e) => { e.stopPropagation(); run(line.repo.root, { kind: "resolve", paths: [line.change.path], side: mine(line.repo) }); }}>{t("git.mine")}</button>
                      <button type="button" className="link" onClick={(e) => { e.stopPropagation(); run(line.repo.root, { kind: "resolve", paths: [line.change.path], side: others(line.repo) }); }}>{t("git.theirs")}</button>
                    </span>
                  ))}
                </ChangedFile>
              )}
            </div>
          );
        }}
      />
      {repositories.filter((repo) => repo.status.stashes > 0).map((repo) => <Stashes key={repo.root} repo={repo} withName={repositories.length > 1} />)}
      <Splitter vertical reversed size={size} min={120} max={460} onChange={setSize} />
      <Message height={size} repositories={repositories} />
      {menu && menu.items.length > 0 && <Menu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </section>
  );
}

/** Changes that were put aside. */
function Stashes({ repo, withName }: { repo: GitRepository; withName: boolean }) {
  const t = useT();
  const { root, refs, status } = repo;
  const [open, setOpen] = useFlag("commit.stashes", false);
  const [list, setList] = useState<GitStash[]>([]);
  const [chosen, setChosen] = useState<{ stash: GitStash; files: GitChange[]; path: string | null } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  useEffect(() => {
    if (open) void call("git.stashes", { project: projectId(), repo: root }).then(setList, report);
  }, [open, root, refs, status.stashes]);
  const toggle = async (stash: GitStash) => {
    if (chosen?.stash.id === stash.id) return setChosen(null);
    setChosen({ stash, files: await call("git.stashed", { project: projectId(), repo: root, id: stash.id }), path: null });
  };
  const items = (stash: GitStash): MenuItem[] => [
    { label: t("git.unstash"), run: () => run(root, { kind: "unstash", id: stash.id, keep: false }) },
    { label: t("git.unstashKeep"), run: () => run(root, { kind: "unstash", id: stash.id, keep: true }) },
    { label: t("git.dropStash"), separated: true, run: () => void dropStash(root, stash).catch(report) },
  ];
  return (
    <div className="stashes">
      <button type="button" className="row group" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="chevron">{open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}</span>
        <Archive className="icon tone-plain" size={14} /> <span className="name">{t("git.stashes")}{withName ? ` · ${repo.name}` : ""}</span> <span className="count">{status.stashes}</span>
      </button>
      {open && (
        <div className="stash-list">
          {list.map((stash) => (
            <div key={stash.id}>
              <div
                className={`row ${chosen?.stash.id === stash.id ? "selected" : ""}`} title={stash.message}
                onClick={() => void toggle(stash).catch(report)}
                onContextMenu={(e) => { e.preventDefault(); setMenu({ x: e.clientX, y: e.clientY, items: items(stash) }); }}
              >
                <span className="name">{stash.message || t("git.unnamedStash", { branch: stash.branch })}</span><span className="detail faint">{when(stash.time, t)}</span>
                <button type="button" className="row-action" title={t("git.unstash")} aria-label={t("git.unstash")} onClick={(e) => { e.stopPropagation(); run(root, { kind: "unstash", id: stash.id, keep: false }); }}><ArchiveRestore size={14} /></button>
              </div>
              {chosen?.stash.id === stash.id && (
                <div style={{ height: Math.min(8, chosen.files.length) * 24 + 6, display: "flex" }}>
                  <ChangeList
                    changes={chosen.files} selected={chosen.path}
                    onShow={(change) => {
                      setChosen({ ...chosen, path: change.path });
                      void showChange(root, change, { from: `${stash.id}^1`, to: stash.id, stash: true }, chosen.files).catch(report);
                    }}
                  />
                </div>
              )}
            </div>
          ))}
        </div>
      )}
      {menu && <Menu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </div>
  );
}

/** Where the message is written, and the buttons below. */
function Message({ height, repositories }: { height: number; repositories: GitRepository[] }) {
  const t = useT();
  const message = useGit((s) => s.message);
  const amend = useGit((s) => s.amend);
  const signOff = useGit((s) => s.signOff);
  const skipHooks = useGit((s) => s.skipHooks);
  const ticks = useGit((s) => s.ticks);
  const isBusy = useGit((s) => s.works.some((w) => w.kind === "commit"));
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  /** What git has proposed last, for a merge for example. */
  const proposed = useRef("");
  /** What was written before the last message took its place. */
  const before = useRef("");
  const count = repositories.reduce((sum, repo) => sum + tickedIn(repo, ticks).length, 0);
  const first = repositories[0];
  const prepared = repositories.find((repo) => repo.status.operation?.message)?.status.operation?.message ?? "";

  useEffect(() => {
    const { message } = git();
    if (message === proposed.current) writeMessage(prepared);
    proposed.current = prepared;
  }, [prepared]);
  useEffect(() => {
    if (first && !git().message && !prepared) {
      call("git.draft", { project: projectId(), repo: first.root }).then((draft) => {
        if (draft.template && !git().message) writeMessage(draft.template);
      }, () => {});
    }
  }, [first?.root]);

  const changeAmend = async (wanted: boolean) => {
    changeGit({ amend: wanted });
    if (!first) return;
    const { last } = await call("git.draft", { project: projectId(), repo: (repositories.find((repo) => tickedIn(repo).length > 0) ?? first).root });
    if (wanted) {
      before.current = git().message;
      if (!before.current.trim()) writeMessage(last);
    } else if (git().message === last) writeMessage(before.current);
  };
  const showMenu = ({ currentTarget }: React.MouseEvent, items: MenuItem[]) => {
    const box = currentTarget.getBoundingClientRect();
    setMenu({ x: box.left, y: box.top - 4, items });
  };
  const showRecent = async ({ currentTarget }: React.MouseEvent) => {
    if (!first) return;
    const box = currentTarget.getBoundingClientRect();
    const commits = await call("git.log", { project: projectId(), repo: first.root, query: { revision: "HEAD", count: 12 } });
    const use = async (id: string) => writeMessage((await call("git.details", { project: projectId(), repo: first.root, id })).message);
    const seen = new Set<string>();
    const items = commits.filter(({ subject }) => subject && !seen.has(subject) && seen.add(subject)).map(({ id, subject }) => ({ label: subject, run: () => void use(id).catch(report) }));
    setMenu({ x: box.left, y: box.top - 4, items });
  };
  const go = async (push: boolean) => {
    if (!message.trim()) {
      document.querySelector<HTMLTextAreaElement>(".commit-message textarea")?.focus();
      return toast(t("git.noMessage"), true);
    }
    const done = await commit();
    if (done && push) showPush(done[0]);
  };
  const canCommit = !isBusy && !repositories.some((repo) => conflictsIn(repo) > 0) && (count > 0 || amend || repositories.some((repo) => repo.status.operation?.kind === "merge"));
  const isAmendable = repositories.some((repo) => repo.status.commit);
  const mark = (wanted: boolean, label: string) => (wanted ? `✓ ${label}` : label);

  return (
    <div className="commit-message" style={{ height }}>
      <textarea
        value={message} placeholder={t("git.message", { keys: isMac ? "⌘↵" : "Ctrl+Enter" })} aria-label={t("git.messageLabel")}
        onChange={(e) => writeMessage(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || !(isMac ? e.metaKey : e.ctrlKey) || e.nativeEvent.isComposing) return;
          e.preventDefault();
          if (canCommit) void go(false).catch(report);
        }}
      />
      <div className="commit-options">
        <label className="check"><input type="checkbox" checked={amend} disabled={!isAmendable} onChange={(e) => void changeAmend(e.target.checked).catch(report)} /> {t("git.amend")}</label>
        <IconButton icon={History} label={t("git.recentMessages")} disabled={!isAmendable} onClick={(e) => void showRecent(e).catch(report)} />
        <IconButton
          icon={Ellipsis} label={t("git.options")} active={signOff || skipHooks}
          onClick={(e) => showMenu(e, [
            { label: mark(signOff, t("git.signOff")), run: () => changeGit({ signOff: !signOff }) },
            { label: mark(skipHooks, t("git.skipHooks")), run: () => changeGit({ skipHooks: !skipHooks }) },
            { label: t("git.identity"), separated: true, run: () => first && void introduce(first.root).catch(report) },
          ])}
        />
      </div>
      <div className="commit-buttons">
        <button type="button" className="button primary" disabled={!canCommit} onClick={() => void go(false).catch(report)}>{t(amend ? "git.amendButton" : "git.commit")}{count > 0 ? ` (${count})` : ""}</button>
        <button type="button" className="button" disabled={!canCommit} onClick={() => void go(true).catch(report)}>{t("git.commitAndPush")}</button>
      </div>
      {menu && <Menu above x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </div>
  );
}
