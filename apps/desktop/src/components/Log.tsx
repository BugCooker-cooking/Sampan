// The history of a repository: branches, commits with the lines between them,
// and what a commit has changed.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, Cloud, CloudDownload, Copy, GitBranch, GitCommitHorizontal, Search, Server, Tag, X } from "lucide-react";
import type { GitBranch as Branch } from "../bindings/GitBranch";
import type { GitChange } from "../bindings/GitChange";
import type { GitCommit } from "../bindings/GitCommit";
import type { GitDetails } from "../bindings/GitDetails";
import type { GitLabel } from "../bindings/GitLabel";
import type { GitRefs } from "../bindings/GitRefs";
import type { GitRepository } from "../bindings/GitRepository";
import { exactly, when } from "../dates";
import { open } from "../editor/documents";
import { act, changeView, compareWith, type LogView, newBranch, newTag, resetTo, run, short, showChange, showHistory, useGit } from "../git";
import { type GraphRow, layOut } from "../graph";
import { call } from "../host/api";
import { joinPath } from "../host/platform";
import { useT } from "../i18n";
import { type MenuItem, projectId, report } from "../state";
import { branchMenu, tagMenu } from "./branchMenu";
import { ChangeList } from "./Changes";
import { Empty, IconButton, Menu, Rows, Splitter, useSize } from "./common";

const PAGE = 300;
const LANE = 11;
const HEIGHT = 24;
const MAX_LANES = 16;
const COLOURS = 8;

type OpenMenu = { x: number; y: number; items: MenuItem[] };

/** Branches, tags and servers. They are read again whenever one has changed. */
export function useRefs(repo: GitRepository | undefined): GitRefs | null {
  const [refs, setRefs] = useState<GitRefs | null>(null);
  const root = repo?.root;
  useEffect(() => {
    if (!root) return;
    let current = true;
    call("git.refs", { project: projectId(), repo: root }).then((found) => current && setRefs(found), report);
    return () => void (current = false);
  }, [root, repo?.refs, repo?.status.branch, repo?.status.upstream?.ahead, repo?.status.upstream?.behind]);
  return refs;
}

// ---- the graph ----------------------------------------------------------------

const x = (column: number) => 9 + Math.min(column, MAX_LANES) * LANE;
const widthOf = (row: GraphRow) => x(Math.min(row.width, MAX_LANES) - 1) + 10;
const colour = (n: number) => `var(--lane-${n % COLOURS})`;

function Graph({ row, isHead }: { row: GraphRow; isHead: boolean }) {
  const middle = HEIGHT / 2;
  const [at, down] = [x(row.column), middle * 0.9];
  return (
    <svg className="graph" width={widthOf(row)} height={HEIGHT} aria-hidden="true">
      {row.past.map(({ column, colour: c }) => <path key={`p${column}`} d={`M${x(column)} 0V${HEIGHT}`} stroke={colour(c)} />)}
      {row.from.map(({ column, colour: c }) => <path key={`f${column}`} d={column === row.column ? `M${at} 0V${middle}` : `M${x(column)} 0C${x(column)} ${down} ${at} ${middle - down} ${at} ${middle}`} stroke={colour(c)} />)}
      {row.to.map(({ column, colour: c }) => <path key={`t${column}`} d={column === row.column ? `M${at} ${middle}V${HEIGHT}` : `M${at} ${middle}C${at} ${middle + down} ${x(column)} ${HEIGHT - down} ${x(column)} ${HEIGHT}`} stroke={colour(c)} />)}
      <circle cx={at} cy={middle} r={isHead ? 4.5 : 3.6} fill={isHead ? "var(--editor)" : colour(row.colour)} stroke={colour(row.colour)} strokeWidth={isHead ? 2.4 : 0} />
    </svg>
  );
}

const order = { current: 0, local: 1, remote: 2, tag: 3 };

/** The names of a commit. A branch that is the same on the server is only named once. */
function Labels({ labels, max = Infinity }: { labels: GitLabel[]; max?: number }) {
  const t = useT();
  if (labels.length === 0) return null;
  const own = labels.filter(({ kind }) => kind === "current" || kind === "local").map(({ name }) => name);
  const twinOf = (remote: string) => own.find((name) => remote.endsWith(`/${name}`) && !remote.slice(0, -name.length - 1).includes("/"));
  const twins = new Map(labels.flatMap(({ kind, name }) => (kind === "remote" && twinOf(name) ? [[twinOf(name), name]] : [])));
  const all = labels.filter(({ kind, name }) => kind !== "remote" || !twinOf(name)).sort((a, b) => order[a.kind] - order[b.kind]);
  const [shown, more] = [all.slice(0, max), all.slice(max)];
  return (
    <>
      {shown.map(({ kind, name }) => {
        const twin = twins.get(name);
        return <span key={kind + name} className={`label label-${kind} ${name.length < 12 ? "short" : ""}`} title={twin ? `${name}\n${t("git.inStep", { name: twin })}` : name}>{twin && <Cloud size={10} />}{name}</span>;
      })}
      {more.length > 0 && <span className="label label-remote short" title={more.map(({ name }) => name).join("\n")}>+{more.length}</span>}
    </>
  );
}

// ---- commits ------------------------------------------------------------------

/** The commits of a view, as many as were looked at so far. */
function useCommits(view: LogView, repo: GitRepository | undefined) {
  const [commits, setCommits] = useState<GitCommit[] | null>(null);
  const [isAll, setIsAll] = useState(false);
  const latest = useRef(0);
  const loading = useRef(false);
  const { repo: root, revision, path, text, author } = view;
  const ask = useCallback((skip: number, count: number) => call("git.log", { project: projectId(), repo: root, query: { revision, path, text, author, skip, count } }), [root, revision, path, text, author]);
  const stamp = `${repo?.refs} ${repo?.status.commit}`;
  useEffect(() => {
    const request = ++latest.current;
    // Someone is still typing.
    const timer = setTimeout(() => {
      const count = Math.max(PAGE, commits?.length ?? 0);
      ask(0, count).then((found) => {
        if (request !== latest.current) return;
        setCommits(found);
        setIsAll(found.length < count);
      }, (e) => {
        if (request !== latest.current) return;
        setCommits([]);
        setIsAll(true);
        report(e);
      });
    }, text || author ? 180 : 0);
    return () => clearTimeout(timer);
  }, [ask, stamp]);
  const more = useCallback(() => {
    if (isAll || loading.current || !commits) return;
    const request = latest.current;
    loading.current = true;
    ask(commits.length, PAGE).then((found) => {
      if (request !== latest.current) return;
      setCommits([...commits, ...found]);
      setIsAll(found.length < PAGE);
    }, report).finally(() => (loading.current = false));
  }, [ask, commits, isAll]);
  return { commits, more };
}

function commitMenu(view: LogView, repo: GitRepository, commit: GitCommit, t: ReturnType<typeof useT>): MenuItem[] {
  const root = view.repo;
  const { id } = commit;
  const isHead = repo.status.commit === id;
  const branch = repo.status.branch ?? "HEAD";
  const file = view.path !== null ? joinPath(root, view.path) : null;
  const items: MenuItem[] = [];
  if (file && view.path) {
    const paths = [view.path];
    items.push(
      { label: t("diff.withCurrent"), run: () => void compareWith(file, id, short(id)).catch(report) },
      { label: t("git.restoreFile"), run: () => run(root, { kind: "restore", id, paths }) },
    );
  }
  items.push({ label: t("git.copyId"), separated: file !== null, run: () => void navigator.clipboard.writeText(id) });
  items.push(
    { label: t("git.checkoutCommit"), separated: true, run: () => run(root, { kind: "checkout", to: { kind: "revision", id }, carry: false }) },
    { label: t("git.newBranchHere"), run: () => void newBranch(root, id, short(id)).catch(report) },
    { label: t("git.newTagHere"), run: () => void newTag(root, commit).catch(report) },
  );
  if (!isHead) items.push({ label: t("git.cherryPick", { branch }), separated: true, run: () => run(root, { kind: "cherryPick", id }) });
  items.push({ label: t("git.revertCommit"), separated: isHead, run: () => run(root, { kind: "revert", id }) });
  const [parent] = commit.parents;
  if (isHead && parent) items.push({ label: t("git.undoCommit"), run: () => run(root, { kind: "reset", id: parent, how: "soft" }) });
  if (!isHead) items.push({ label: t("git.resetHere", { branch }), run: () => void resetTo(root, commit).catch(report) });
  return items;
}

export function Log({ view }: { view: LogView }) {
  const t = useT();
  const repo = useGit((s) => s.state?.repositories.find((r) => r.root === view.repo));
  const repositories = useGit((s) => s.state?.repositories.length ?? 0);
  const refs = useRefs(repo);
  const { commits, more } = useCommits(view, repo);
  const [side, setSide] = useSize("git.branches", 190);
  const [detail, setDetail] = useSize("git.details", 380);
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const isFiltered = view.text !== "" || view.author !== "" || view.path !== null;
  const graph = useMemo(() => (commits && !isFiltered ? layOut(commits) : null), [commits, isFiltered]);
  const at = commits?.findIndex((commit) => commit.id === view.selected) ?? -1;
  const commit = commits?.[at];
  const change = (part: Partial<LogView>) => changeView(view.id, part);

  const select = (next: GitCommit | undefined) => {
    if (!next) return;
    change({ selected: next.id });
    // In the history of a file there is only one thing to see.
    if (view.path && next.path) void showFile(view.repo, next, next.path).catch(report);
  };
  const keyDown = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") select(commits?.[at + 1]);
    else if (e.key === "ArrowUp") select(commits?.[at - 1]);
    else return;
    e.preventDefault();
  };

  if (!repo) return <p className="empty">{t("git.looking")}</p>;
  return (
    <div className="log">
      {view.path === null && (
        <>
          <div className="log-branches" style={{ width: side }}><Refs view={view} repo={repo} refs={refs} onMenu={setMenu} /></div>
          <Splitter size={side} min={110} max={420} onChange={setSide} />
        </>
      )}
      <div className="log-commits">
        <div className="log-filters">
          <div className="field"><Search size={13} className="tone-plain" /><input value={view.text} placeholder={t("git.searchText")} spellCheck={false} onChange={(e) => change({ text: e.target.value })} /></div>
          <div className="field narrow"><input value={view.author} placeholder={t("git.searchAuthor")} spellCheck={false} onChange={(e) => change({ author: e.target.value })} /></div>
          {view.revision && <button type="button" className="chip" onClick={() => change({ revision: "" })}><span>{view.revision.split("..").map(short).join("..")}</span> <X size={12} /></button>}
          {repositories > 1 && <span className="faint">{repo.name}</span>}
          {view.path === null && <div className="tools"><IconButton icon={CloudDownload} label={t("git.fetch")} onClick={() => run(view.repo, { kind: "fetch" })} /></div>}
        </div>
        <Rows
          items={commits ?? []} selected={at} tabIndex={0} onKeyDown={keyDown} onEnd={more} className="commits" empty={commits && <p className="empty">{t(isFiltered || view.revision ? "git.noCommitFound" : "git.noCommits")}</p>}
          render={(item, i, style) => (
            <div
              key={item.id} className={`row ${i === at ? "selected" : ""} ${item.parents.length > 1 ? "merge" : ""}`} style={{ ...style, paddingLeft: graph ? 0 : 12 }}
              onClick={() => select(item)}
              onContextMenu={(e) => {
                e.preventDefault();
                change({ selected: item.id });
                setMenu({ x: e.clientX, y: e.clientY, items: commitMenu(view, repo, item, t) });
              }}
            >
              {graph?.[i] && <Graph row={graph[i]} isHead={item.id === repo.status.commit} />}
              <span className="subject"><Labels labels={item.labels} max={2} /><span className="name">{item.subject}</span></span>
              <span className="author">{item.author}</span>
              <span className="time" title={exactly(item.time)}>{when(item.time, t)}</span>
            </div>
          )}
        />
      </div>
      <Splitter reversed size={detail} min={200} max={760} onChange={setDetail} />
      <div className="log-details" style={{ width: detail }}>
        {view.selected ? <Details key={view.selected} view={view} id={view.selected} known={commit} onMenu={setMenu} /> : <Empty icon={GitCommitHorizontal}>{t("git.noneSelected")}</Empty>}
      </div>
      {menu && <Menu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </div>
  );
}

/** What one commit has done to one file. */
async function showFile(repo: string, commit: GitCommit, path: string): Promise<void> {
  const { files } = await call("git.details", { project: projectId(), repo, id: commit.id });
  const change = files.find((file) => file.path === path);
  if (change) await showChange(repo, change, { from: `${commit.id}^`, to: commit.id }, [change]);
}

// ---- one commit ----------------------------------------------------------------

function Details({ view, id, known, onMenu }: { view: LogView; id: string; known: GitCommit | undefined; onMenu: (menu: OpenMenu) => void }) {
  const t = useT();
  const [details, setDetails] = useState<GitDetails | null>(null);
  const [path, setPath] = useState<string | null>(view.path);
  const { repo } = view;
  useEffect(() => {
    let current = true;
    call("git.details", { project: projectId(), repo, id }).then((found) => current && setDetails(found), report);
    return () => void (current = false);
  }, [repo, id]);
  if (!details) return null;
  const { commit, message, committer, committed, files } = details;
  const [subject, ...rest] = message.split("\n");
  const body = rest.join("\n").trim();
  const labels = known?.labels ?? commit.labels;
  const span = { from: `${id}^`, to: id };
  const show = (change: GitChange) => {
    setPath(change.path);
    void showChange(repo, change, span, files).catch(report);
  };
  const menuOf = (change: GitChange): MenuItem[] => {
    const full = joinPath(repo, change.path);
    const isThere = change.kind !== "deleted";
    return [
      { label: t("diff.show"), run: () => void showChange(repo, change, span, files, { calm: false, keep: true }).catch(report) },
      ...(isThere ? [
        { label: t("diff.withCurrent"), run: () => void compareWith(full, id, short(id)).catch(report) },
        { label: t("git.openFile"), run: () => void open({ path: full, libraryType: null }).catch(report) },
        { label: t("git.restoreFile"), separated: true, run: () => run(repo, { kind: "restore", id, paths: [change.path] }) },
      ] : [{ label: t("git.restoreDeleted"), separated: true, run: () => run(repo, { kind: "restore", id: `${id}^`, paths: [change.path] }) }]),
      { label: t("git.history"), run: () => showHistory(full) },
    ];
  };
  return (
    <>
      <div className="commit-facts">
        <p className="commit-subject">{subject}</p>
        {body && <pre>{body}</pre>}
        {labels.length > 0 && <p className="commit-labels"><Labels labels={labels} /></p>}
        <p className="commit-who"><b>{commit.author}</b> <span className="faint">{commit.email}</span> · {exactly(commit.time)}</p>
        {(committer !== commit.author || Math.abs(committed - commit.time) > 60) && <p className="commit-who faint">{t("git.committedBy", { name: committer, time: exactly(committed) })}</p>}
        <p className="commit-who">
          <button type="button" className="link mono" title={t("git.copyId")} onClick={() => void navigator.clipboard.writeText(id)}>{short(id)} <Copy size={11} /></button>
          {commit.parents.length > 0 && <span className="faint">{t("git.parents")}</span>}
          {commit.parents.map((parent) => <button key={parent} type="button" className="link mono" onClick={() => changeView(view.id, { selected: parent })}>{short(parent)}</button>)}
        </p>
      </div>
      <div className="commit-files">{t("git.files", { count: files.length })}{commit.parents.length > 1 ? ` · ${t("git.againstFirst")}` : ""}</div>
      <div className="commit-file-list" style={{ minHeight: Math.min(files.length, 400) * 24 + 4 }}>
        <ChangeList changes={files} selected={path} onShow={show} onOpen={(change) => void showChange(repo, change, span, files, { calm: false, keep: true }).catch(report)} onMenu={(change, e) => onMenu({ x: e.clientX, y: e.clientY, items: menuOf(change) })} />
      </div>
    </>
  );
}

// ---- branches and tags -----------------------------------------------------------

type RefRow =
  | { kind: "title"; key: string; label: string; icon: "local" | "remote" | "tag"; count: number; open: boolean }
  | { kind: "branch"; key: string; branch: Branch; revision: string }
  | { kind: "tag"; key: string; name: string; commit: string };

function Refs({ view, repo, refs, onMenu }: { view: LogView; repo: GitRepository; refs: GitRefs | null; onMenu: (menu: OpenMenu) => void }) {
  const t = useT();
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set(["tags"]));
  const rows = useMemo(() => {
    const out: RefRow[] = [];
    if (!refs) return out;
    const title = (key: string, label: string, icon: "local" | "remote" | "tag", count: number) => {
      out.push({ kind: "title", key, label, icon, count, open: !closed.has(key) });
      return !closed.has(key);
    };
    const branches = (remote: string | null) => refs.branches.filter((branch) => branch.remote === remote).sort((a, b) => Number(b.current) - Number(a.current) || a.name.localeCompare(b.name));
    const list = (remote: string | null) => {
      for (const branch of branches(remote)) {
        const revision = remote ? `${remote}/${branch.name}` : branch.name;
        out.push({ kind: "branch", key: `${remote}\n${branch.name}`, branch, revision });
      }
    };
    if (title("local", t("git.local"), "local", branches(null).length)) list(null);
    const remotes = new Set([...refs.remotes.map((remote) => remote.name), ...refs.branches.flatMap((branch) => branch.remote ?? [])]);
    for (const remote of remotes) if (title(`remote ${remote}`, remote, "remote", branches(remote).length)) list(remote);
    if (refs.tags.length > 0 && title("tags", t("git.tags"), "tag", refs.tags.length)) {
      for (const { name, commit } of refs.tags) out.push({ kind: "tag", key: `tag ${name}`, name, commit });
    }
    return out;
  }, [refs, closed, t]);
  const toggle = (key: string) => setClosed((all) => {
    const next = new Set(all);
    if (!next.delete(key)) next.add(key);
    return next;
  });
  const icons = { local: GitBranch, remote: Server, tag: Tag };
  return (
    <>
      <div className={`row all ${view.revision === "" ? "selected" : ""}`} onClick={() => changeView(view.id, { revision: "" })}><span className="name">{t("git.allBranches")}</span></div>
      <Rows
        items={rows}
        render={(row, _, style) => {
          if (row.kind === "title") {
            const Icon = icons[row.icon];
            return (
              <div key={row.key} className="row group" style={{ ...style, paddingLeft: 6 }} onClick={() => toggle(row.key)}>
                <span className="chevron">{row.open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}</span>
                <Icon className="icon tone-plain" size={13} /> <span className="name">{row.label}</span> <span className="count">{row.count}</span>
              </div>
            );
          }
          const revision = row.kind === "branch" ? row.revision : `refs/tags/${row.name}`;
          const isCurrent = row.kind === "branch" && row.branch.current;
          return (
            <div
              key={row.key} className={`row ${view.revision === revision ? "selected" : ""} ${isCurrent ? "current" : ""}`} style={{ ...style, paddingLeft: 26 }}
              title={row.kind === "branch" ? `${row.revision}\n${row.branch.subject}` : row.name}
              onClick={() => changeView(view.id, { revision: view.revision === revision ? "" : revision })}
              onDoubleClick={() => {
                if (row.kind !== "branch" || isCurrent) return;
                const { remote, name } = row.branch;
                void act(view.repo, { kind: "checkout", to: remote ? { kind: "remoteBranch", remote, name } : { kind: "branch", name }, carry: false }).catch(report);
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                onMenu({ x: e.clientX, y: e.clientY, items: row.kind === "branch" ? branchMenu(repo, row.branch, t) : tagMenu(repo, refs, row.name, t) });
              }}
            >
              <span className="name">{row.kind === "branch" ? row.branch.name : row.name}</span>
              {row.kind === "branch" && <Distance branch={row.branch} />}
            </div>
          );
        }}
      />
    </>
  );
}

/** How many commits a branch is ahead of the one on the server, and behind. */
export function Distance({ branch: { ahead, behind } }: { branch: { ahead: number; behind: number } }) {
  const t = useT();
  if (ahead === 0 && behind === 0) return null;
  return <span className="distance" title={t("git.distance", { ahead, behind })}>{behind > 0 && `↓${behind}`}{behind > 0 && ahead > 0 && " "}{ahead > 0 && `↑${ahead}`}</span>;
}
