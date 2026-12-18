// Git as it is shown: what has changed, what git is doing, and what the user
// has in mind. The host does the work.

import { create } from "zustand";
import type { GitAction } from "./bindings/GitAction";
import type { GitBranch } from "./bindings/GitBranch";
import type { GitChange } from "./bindings/GitChange";
import type { GitChangeKind } from "./bindings/GitChangeKind";
import type { GitCommit } from "./bindings/GitCommit";
import type { GitDone } from "./bindings/GitDone";
import type { GitQuestion } from "./bindings/GitQuestion";
import type { GitRepository } from "./bindings/GitRepository";
import type { GitStash } from "./bindings/GitStash";
import type { GitState } from "./bindings/GitState";
import { firstConflict } from "./editor/conflicts";
import { changedOnDisk, compare, editor, open, saveAll } from "./editor/documents";
import { call, HostFailure } from "./host/api";
import { folderOf, joinPath, relativePath } from "./host/platform";
import { explain, type Key, t } from "./i18n";
import { ask, type Choice, type Comparison, get, projectId, report, set, type Toast, toast, type Version } from "./state";

/** Something git does, which can take long. */
export interface Work {
  task: number;
  repo: string | null;
  kind: GitAction["kind"] | "init" | "clone";
  /** What git has written last. */
  said: string;
}

/** A list of commits in the Git panel. */
export interface LogView {
  id: number;
  repo: string;
  /** Set for the history of a file or a folder. */
  path: string | null;
  /** A branch or a range of commits. Empty for everything. */
  revision: string;
  text: string;
  author: string;
  /** The commit to look at. */
  selected: string | null;
}

export interface GitStore {
  /** `null` until the host has looked for the first time. */
  state: GitState | null;
  works: Work[];
  questions: GitQuestion[];
  output: string[];
  /** Files that are ticked although their kind usually is not, or the other way around. */
  ticks: Record<string, boolean>;
  /** The files that are selected in the list, as `keyOf` names them. */
  selected: ReadonlySet<string>;
  message: string;
  amend: boolean;
  signOff: boolean;
  skipHooks: boolean;
  views: LogView[];
  /** The view that is shown, or the console. */
  view: number | "console" | null;
}

const MAX_OUTPUT = 4000;

const fresh = {
  state: null, works: [], questions: [], output: [], ticks: {}, selected: new Set<string>(), message: "", amend: false, signOff: false, skipHooks: false, views: [], view: null,
} satisfies GitStore;

export const useGit = create<GitStore>()(() => fresh);
export const git = useGit.getState;
export const changeGit = useGit.setState;

const messageKey = () => `git.message:${get().project?.root}`;

export function resetGit(): void {
  changeGit({ ...fresh, message: localStorage.getItem(messageKey()) ?? "" });
}

/** What was written is there again after the next start. */
export function writeMessage(message: string): void {
  changeGit({ message });
  if (message) localStorage.setItem(messageKey(), message);
  else localStorage.removeItem(messageKey());
}

export async function refreshGit(): Promise<void> {
  const project = projectId();
  const state = await call("git.refresh", { project });
  if (project === projectId()) changeGit({ state });
}

// ---- files -------------------------------------------------------------------

const isInside = (folder: string, path: string) => path.startsWith(folder) && (path.length === folder.length || /[\\/]/.test(path[folder.length] ?? ""));

/** The repository of a file: the innermost one around it. */
export function repositoryOf(path: string, state: GitState | null = git().state): GitRepository | undefined {
  const around = state?.repositories.filter((repo) => isInside(repo.root, path)) ?? [];
  return around.reduce<GitRepository | undefined>((best, repo) => (best && best.root.length >= repo.root.length ? best : repo), undefined);
}

export const repositoryAt = (root: string): GitRepository | undefined => git().state?.repositories.find((repo) => repo.root === root);

/** What a file or a folder looks like. `inside`: something in this folder has changed. */
export type Mark = GitChangeKind | "ignored" | "inside";

interface Marks {
  files: Map<string, GitChangeKind>;
  folders: Set<string>;
  ignored: Set<string>;
}

const marks = new WeakMap<GitState, Marks>();

function marksIn(state: GitState): Marks {
  let known = marks.get(state);
  if (!known) {
    known = { files: new Map(), folders: new Set(), ignored: new Set() };
    for (const { root, status } of state.repositories) {
      for (const { path, kind } of status.changes) {
        const full = joinPath(root, path);
        known.files.set(full, kind);
        for (let folder = folderOf(full); folder.length > root.length && !known.folders.has(folder); folder = folderOf(folder)) known.folders.add(folder);
      }
      for (const path of status.ignored) known.ignored.add(joinPath(root, path));
    }
    marks.set(state, known);
  }
  return known;
}

export function markOf(state: GitState | null, path: string, isDir = false): Mark | null {
  if (!state) return null;
  const { files, folders, ignored } = marksIn(state);
  const own = files.get(path);
  if (own) return own;
  if (isDir && folders.has(path)) return "inside";
  if (ignored.size > 0) {
    for (let at = path; at; ) {
      if (ignored.has(at)) return "ignored";
      const above = folderOf(at);
      if (above === at) break;
      at = above;
    }
  }
  return null;
}

/** New files are not committed unless someone wants that. */
const isUsual = (kind: GitChangeKind) => kind !== "untracked";
export const keyOf = (repo: string, path: string) => `${repo}\n${path}`;

export const isTicked = (ticks: GitStore["ticks"], repo: string, change: GitChange): boolean => ticks[keyOf(repo, change.path)] ?? isUsual(change.kind);

export function tick(repo: string, changes: readonly GitChange[], wanted: boolean): void {
  changeGit((s) => {
    const ticks = { ...s.ticks };
    for (const { path, kind } of changes) {
      if (wanted === isUsual(kind)) delete ticks[keyOf(repo, path)];
      else ticks[keyOf(repo, path)] = wanted;
    }
    return { ticks };
  });
}

export const selectedIn = ({ root, status }: GitRepository, selected = git().selected): GitChange[] => status.changes.filter((change) => selected.has(keyOf(root, change.path)));

export const tickedIn = ({ root, status }: GitRepository, ticks = git().ticks): GitChange[] => status.changes.filter((change) => isTicked(ticks, root, change));

// ---- comparing ---------------------------------------------------------------

/** Shortens ids, also in something like `<id>^`. */
export const short = (id: string) => id.replace(/[0-9a-f]{40,64}/g, (full) => full.slice(0, 8));

/** The two times at which files are compared. */
export type Span = { now: true } | { from: string; to: string; stash?: boolean };

export function comparisonOf(repo: string, change: GitChange, span: Span): Comparison {
  const { path, kind } = change;
  const before = change.from ?? path;
  const isNew = kind === "added" || kind === "untracked";
  const at = (id: string, file: string): Version => ({ kind: "revision", at: id, path: file, label: short(id) });
  if ("now" in span) {
    return {
      repo,
      left: isNew ? { kind: "nothing", label: t("diff.noFile") } : { ...at("HEAD", before), label: t("diff.committed") },
      right: kind === "deleted" ? { kind: "nothing", label: t("diff.deleted") } : { kind: "file", label: t("diff.file") },
    };
  }
  // New files of a stash are in a commit of their own.
  const later = span.stash && kind === "untracked" ? `${span.to}^3` : span.to;
  return {
    repo,
    left: isNew ? { kind: "nothing", label: t("diff.noFile") } : { ...at(span.from, before), label: span.stash ? t("diff.before") : span.from === `${span.to}^` ? t("diff.beforeCommit", { id: short(span.to) }) : short(span.from) },
    right: kind === "deleted" ? { kind: "nothing", label: t("diff.deleted") } : { ...at(later, path), label: span.stash ? t("git.stash") : short(span.to) },
  };
}

interface Walk {
  repo: string;
  changes: readonly GitChange[];
  span: Span;
}

/** The files one goes through, in the order in which they were listed. */
let walk: Walk | null = null;

export async function showChange(repo: string, change: GitChange, span: Span, among: readonly GitChange[], { calm = true, keep = false } = {}): Promise<void> {
  walk = { repo, changes: among, span };
  const path = joinPath(repo, change.path);
  // There the decision is made in the file itself.
  if (change.kind === "conflict" && "now" in span && (change.conflict?.ours || change.conflict?.theirs)) {
    await open({ path, libraryType: null }, { calm });
    return firstConflict(editor());
  }
  await compare(comparisonOf(repo, change, span), path, { calm, keep });
}

/** Goes on with the next file of the list, or the one before. */
export async function showNextChange(direction: 1 | -1): Promise<void> {
  const tab = get().tabs.find((x) => x.id === get().active);
  if (!walk || !tab) return;
  const path = relativePath(walk.repo, tab.path);
  const at = walk.changes.findIndex((change) => change.path === path);
  const next = walk.changes[at < 0 ? 0 : at + direction];
  if (next) await showChange(walk.repo, next, walk.span, walk.changes, { calm: false });
}

/** Compares the active file with what it was at some time. */
export async function compareWith(path: string, at: string, label: string): Promise<void> {
  const repo = repositoryOf(path);
  if (!repo) return;
  await compare({ repo: repo.root, left: { kind: "revision", at, path: relativePath(repo.root, path), label }, right: { kind: "file", label: t("diff.file") } }, path, { keep: true });
}

// ---- asking git --------------------------------------------------------------

// Another window of the same host must not use the same numbers.
let lastTask = Math.floor(Math.random() * 1_000_000) * 1000;

async function work<T>(kind: Work["kind"], repo: string | null, job: (task: number) => Promise<T>): Promise<T> {
  const task = ++lastTask;
  changeGit((s) => ({ works: [...s.works, { task, repo, kind, said: "" }] }));
  try {
    return await job(task);
  } finally {
    changeGit((s) => ({ works: s.works.filter((w) => w.task !== task), questions: s.questions.filter((q) => q.task !== task) }));
  }
}

export const cancelWork = (task: number) => void call("git.cancel", { task }).catch(report);

export function answer(question: GitQuestion, text: string | null): void {
  changeGit((s) => ({ questions: s.questions.filter((q) => q.id !== question.id) }));
  void call("git.answer", { question: question.id, answer: text }).catch(report);
}

export function gitHasSaid(task: number, text: string): void {
  changeGit((s) => ({
    output: [...s.output.slice(-MAX_OUTPUT), text],
    works: s.works.map((w) => (w.task === task && text && !text.startsWith("$ ") ? { ...w, said: text } : w)),
  }));
}

interface Manner {
  /** Says nothing when it is done. */
  quiet?: boolean;
}

/** Has git do something. `null` if it was not done, which the user knows then. */
export async function act(repo: string, action: GitAction, manner: Manner = {}): Promise<GitDone | null> {
  await saveAll();
  const underway = repositoryAt(repo)?.status.operation?.kind;
  try {
    const project = projectId();
    // Whoever reads that it is done also sees it in the open files.
    const done = await work(action.kind, repo, (task) => call("git.act", { project, repo, task, action }).finally(() => changedOnDisk([repo]).catch(report)));
    if (action.kind === "operate" && action.what !== "abort" && underway) notify(t(`git.finished.${underway}`));
    else if (!manner.quiet) tell(repo, action, done);
    return done;
  } catch (e) {
    if (!(e instanceof HostFailure) || e.code !== "git") throw e;
    return remedy(repo, action, e, manner);
  }
}

const notify = (text: string, bad = false, offer: Toast["offer"] = null) => toast(text, bad, offer, "git");

/** For buttons and menus. */
export const run = (repo: string, action: GitAction, manner?: Manner) => void act(repo, action, manner).catch(report);

export const choose = (title: string, text: string | undefined, choices: Choice[], details?: string) =>
  ask<string>((done) => ({ kind: "choice", title, text, details, choices, done }));

const offerUndo = (repo: string, action: GitAction) => ({ label: t("git.undo"), run: () => run(repo, action, { quiet: true }) });

function tell(repo: string, action: GitAction, done: GitDone): void {
  const { undo, before, after } = done;
  const isSame = before === after;
  const say = (key: Key, values?: Record<string, string | number>, offer: Toast["offer"] = null) => notify(t(key, values), false, offer);
  const whatIsNew = before && after ? { label: t("git.showNew"), run: () => showLog(repo, { revision: `${before}..${after}` }) } : null;
  switch (action.kind) {
    case "rollback":
    case "restore":
      return say("git.done.rollback", { count: action.paths.length }, undo?.changes ? offerUndo(repo, { kind: "undo", undo }) : null);
    case "reset":
      return say("git.done.reset", { id: short(action.id) }, undo?.head && action.how === "hard" ? offerUndo(repo, { kind: "undo", undo }) : null);
    case "checkout": {
      const { to } = action;
      return say("git.done.checkout", { name: to.kind === "revision" ? short(to.id) : to.name });
    }
    case "newBranch":
      return say("git.done.newBranch", { name: action.name });
    case "renameBranch":
      return say("git.done.renameBranch", { name: action.to });
    case "deleteRemoteBranch":
      return say("git.done.deleteBranch", { name: `${action.remote}/${action.name}` });
    case "merge":
      return isSame ? say("git.done.nothingNew") : say("git.done.merge", { name: action.name }, whatIsNew);
    case "rebase":
      return isSame ? say("git.done.nothingNew") : say("git.done.rebase", { name: action.onto });
    case "pull":
      return isSame ? say("git.done.nothingNew") : say("git.done.pull", undefined, whatIsNew);
    case "fetch":
      return say("git.done.fetch");
    case "push":
      return say("git.done.push");
    case "pushTag":
      return say("git.done.pushTag", { name: action.name });
    case "cherryPick":
      return say("git.done.cherryPick", { id: short(action.id) });
    case "revert":
      return say("git.done.revert", { id: short(action.id) });
    case "tag":
      return say("git.done.tag", { name: action.name });
    case "stash":
      return say("git.done.stash");
    case "operate":
      return say("git.done.abort");
  }
}

export const showConsole = () => {
  changeGit({ view: "console" });
  set({ bottom: "git" });
};

const refuse = (e: HostFailure) => notify(explain(e), true, { label: t("git.details"), run: showConsole });

/** Asks who makes the commits. */
export async function introduce(repo: string): Promise<boolean> {
  const draft = await call("git.draft", { project: projectId(), repo });
  const who = await ask<Record<string, string | boolean>>((done) => ({
    kind: "form", title: t("git.identity"), text: t("git.identityHint"), accept: t("prompt.ok"), done,
    fields: [
      { name: "name", label: t("git.name"), value: draft.name },
      { name: "email", label: t("git.email"), value: draft.email, check: (value) => (/^\S+@\S+$/.test(value.trim()) ? null : t("git.emailWrong")) },
      { name: "everywhere", label: t("git.everywhere"), value: true },
    ],
  }));
  return who !== null && (await act(repo, { kind: "identify", name: String(who.name), email: String(who.email), everywhere: who.everywhere === true }, { quiet: true })) !== null;
}

/** Asks for the address of a server. */
export async function addRemote(repo: string, name = "origin", url = ""): Promise<boolean> {
  const answers = await ask<Record<string, string | boolean>>((done) => ({
    kind: "form", title: t("git.remoteTitle"), text: url ? undefined : t("git.remoteHint"), accept: t("prompt.ok"), done,
    fields: [
      { name: "name", label: t("git.remoteName"), value: name },
      { name: "url", label: t("git.remoteUrl"), value: url, hint: "https://github.com/…/….git" },
    ],
  }));
  return answers !== null && (await act(repo, { kind: "remote", name: String(answers.name).trim(), url: String(answers.url) }, { quiet: true })) !== null;
}

/** Puts changes aside that are in the way, and takes them back afterwards. */
async function around(repo: string, action: GitAction, manner: Manner): Promise<GitDone | null> {
  if (!(await act(repo, { kind: "stash", message: "", paths: [] }, { quiet: true }))) return null;
  const [stash] = await call("git.stashes", { project: projectId(), repo });
  const done = await act(repo, action, manner);
  if (!done) notify(t("git.stillAside"), true);
  else if (stash) await act(repo, { kind: "unstash", id: stash.id, keep: false }, { quiet: true });
  return done;
}

/** What can be done after git has refused. */
async function remedy(repo: string, action: GitAction, e: HostFailure, manner: Manner): Promise<GitDone | null> {
  const again = (change: Partial<GitAction> = {}) => act(repo, { ...action, ...change } as GitAction, manner);
  switch (e.why) {
    case "cancelled":
      return null;
    case "identity":
      return (await introduce(repo)) ? again() : null;
    case "noRemote":
      return (await addRemote(repo)) ? again() : null;
    case "distrusted": {
      const answer = await choose(t("git.trustTitle"), t("git.trustHint"), [{ id: "trust", label: t("git.trust"), look: "primary" }], repo);
      return answer && (await act(repo, { kind: "trust" }, { quiet: true })) ? again() : null;
    }
    case "localChanges":
    case "untrackedFiles": {
      const canCarry = (action.kind === "checkout" || (action.kind === "pull" && e.why === "localChanges")) && !action.carry;
      if (!canCarry && !["merge", "cherryPick", "revert", "pull", "unstash"].includes(action.kind)) break;
      const answer = await choose(t("git.inTheWay"), t("git.inTheWayHint"), [{ id: "carry", label: t("git.carry"), look: "primary" }], e.message);
      if (!answer) return null;
      return canCarry ? again({ carry: true }) : around(repo, action, manner);
    }
    case "diverged": {
      if (action.kind !== "pull") break;
      const answer = await choose(t("git.diverged"), t("git.divergedHint"), [{ id: "rebase", label: t("git.rebase") }, { id: "merge", label: t("git.merge"), look: "primary" }]);
      return answer ? again({ how: answer as "merge" | "rebase" }) : null;
    }
    case "rejected": {
      if (action.kind !== "push" || action.force) break;
      return rejected(repo, action, e, manner);
    }
    case "conflicts":
      set({ left: "commit" });
      notify(t("git.why.conflicts"), true);
      return null;
    case "noUpstream": {
      if (action.kind !== "pull") break;
      const { branches } = await call("git.refs", { project: projectId(), repo });
      const branch = repositoryAt(repo)?.status.branch;
      const twin = branches.find((b) => b.remote !== null && b.name === branch);
      if (!branch || !twin) break;
      return (await act(repo, { kind: "follow", branch, to: `${twin.remote}/${twin.name}` }, { quiet: true })) ? again() : null;
    }
    case "notMerged": {
      if (action.kind !== "deleteBranch") break;
      const answer = await choose(t("git.notMerged", { name: action.name }), t("git.notMergedHint"), [{ id: "force", label: t("git.deleteAnyway"), look: "danger" }]);
      return answer ? again({ force: true }) : null;
    }
  }
  refuse(e);
  return null;
}

/** The server has commits that are not here. */
async function rejected(repo: string, action: GitAction & { kind: "push" }, e: HostFailure, manner: Manner): Promise<GitDone | null> {
  const upstream = repositoryAt(repo)?.status.upstream?.name;
  const isUsual = !action.to || upstream === `${action.to.remote}/${action.to.name}`;
  const choices: Choice[] = [{ id: "force", label: t("git.forcePush"), look: "danger" }];
  if (isUsual) choices.push({ id: "rebase", label: t("git.rebaseAndPush") }, { id: "merge", label: t("git.mergeAndPush"), look: "primary" });
  const answer = await choose(t("git.rejected"), t("git.rejectedHint"), choices, isUsual ? undefined : e.message);
  if (!answer) return null;
  if (answer === "force") return act(repo, { ...action, force: true }, manner);
  const pulled = await act(repo, { kind: "pull", how: answer as "merge" | "rebase", carry: true }, { quiet: true });
  return pulled && act(repo, action, manner);
}

// ---- what the user wants -----------------------------------------------------

/** The repository that a command without any other hint is about. */
export function currentRepository(): GitRepository | undefined {
  const path = get().tabs.find((tab) => tab.id === get().active && !tab.libraryType)?.path;
  return (path && repositoryOf(path)) || git().state?.repositories[0];
}

export function showCommit(): void {
  set({ left: "commit" });
  requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(".commit-message textarea")?.focus());
}

export function showPush(root?: string): void {
  const repo = root ?? currentRepository()?.root;
  if (repo) set({ dialog: { kind: "push", repo } });
}

/** Gets what others have done, in all repositories. */
export async function update(): Promise<void> {
  await Promise.all((git().state?.repositories ?? []).map((repo) => act(repo.root, { kind: "pull", how: "auto", carry: false })));
}

/** Goes on after the conflicts are resolved. A merge ends with a commit, and that can have a message of one's own. */
export async function proceed(repo: GitRepository): Promise<void> {
  if (repo.status.operation?.kind === "merge" && git().message.trim()) await commit([repo]);
  else await act(repo.root, { kind: "operate", what: "continue" });
}

/** Commits what is ticked. Returns the repositories that have a new commit, or `null` if something has failed. */
export async function commit(all: readonly GitRepository[] = git().state?.repositories ?? []): Promise<string[] | null> {
  const { message, amend, signOff, skipHooks, ticks } = git();
  await saveAll();
  const chosen = all.filter((repo) => tickedIn(repo, ticks).length > 0 || repo.status.operation?.kind === "merge");
  // Only the message of the last commit can be changed, too.
  const repositories = chosen.length === 0 && amend ? all.slice(0, 1) : chosen;
  let files = 0;
  for (const repo of repositories) {
    const changes = tickedIn(repo, ticks);
    const request = { paths: changes.map((change) => change.path), message, amend, signOff, skipHooks };
    if (!(await act(repo.root, { kind: "commit", request }))) return null;
    files += changes.length;
  }
  if (repositories.length === 0) {
    notify(t("git.why.nothingToCommit"), true);
    return null;
  }
  writeMessage("");
  changeGit({ amend: false, ticks: {} });
  const isMerge = repositories.some((repo) => repo.status.operation?.kind === "merge");
  notify(isMerge ? t("git.finished.merge") : t("git.done.commit", { count: files }), false, { label: t("git.push"), run: () => showPush(repositories[0]?.root) });
  return repositories.map((repo) => repo.root);
}

export async function startRepository(): Promise<void> {
  changeGit({ state: await work("init", null, (task) => call("git.init", { project: projectId(), task })) });
  set({ left: "commit" });
}

/** Returns the folder, or `null` if git has refused. */
export async function clone(url: string, folder: string): Promise<string | null> {
  try {
    return await work("clone", null, (task) => call("git.clone", { task, url, folder }));
  } catch (e) {
    if (e instanceof HostFailure && e.why === "cancelled") return null;
    throw e;
  }
}

/** Makes files what they were. New files stay, git only forgets them. */
export async function rollback(repo: string, changes: readonly GitChange[]): Promise<void> {
  const paths = changes.filter((change) => change.kind !== "untracked").map((change) => change.path);
  if (paths.length > 0) await act(repo, { kind: "rollback", paths });
}

export async function rollbackSelected(): Promise<void> {
  for (const repo of git().state?.repositories ?? []) await rollback(repo.root, selectedIn(repo));
}

/** Which side of a conflict is the user's own. Rebasing does their commits again on top of the others'. */
export const mine = (repo: GitRepository): "ours" | "theirs" => (repo.status.operation?.kind === "rebase" ? "theirs" : "ours");
export const others = (repo: GitRepository): "ours" | "theirs" => (mine(repo) === "ours" ? "theirs" : "ours");

/** Files that git does not know go to the trash. */
export async function deleteFiles(repo: string, changes: readonly GitChange[]): Promise<void> {
  for (const { path } of changes) await call("fs.delete", { project: projectId(), path: joinPath(repo, path) });
}

export async function deleteBranch(repo: string, branch: GitBranch): Promise<void> {
  if (branch.remote) return void (await act(repo, { kind: "deleteRemoteBranch", remote: branch.remote, name: branch.name }));
  if (!(await act(repo, { kind: "deleteBranch", name: branch.name, force: false }, { quiet: true }))) return;
  notify(t("git.done.deleteBranch", { name: branch.name }), false, offerUndo(repo, { kind: "newBranch", name: branch.name, from: branch.commit }));
}

export async function dropStash(repo: string, stash: GitStash): Promise<void> {
  if (!(await act(repo, { kind: "dropStash", id: stash.id }, { quiet: true }))) return;
  notify(t("git.done.dropStash"), false, offerUndo(repo, { kind: "keepStash", id: stash.id, message: stash.message || stash.branch }));
}

/** What is wrong with the name of a branch or a tag. */
export function checkName(name: string): string | null {
  const isOdd = !name || /[\s~^:?*[\\\x00-\x1f\x7f]|\.\.|@\{|\/\/|^[-/.]|[/.]$|\.lock(\/|$)|\/\.|^@$/.test(name);
  return isOdd ? t("git.nameWrong") : null;
}

export async function newBranch(repo: string, from = "", label = ""): Promise<void> {
  const answers = await ask<Record<string, string | boolean>>((done) => ({
    kind: "form", title: t("git.newBranch"), text: label ? t("git.newBranchFrom", { name: label }) : undefined, accept: t("git.create"), done,
    fields: [{ name: "name", label: t("git.branchName"), value: "", check: checkName }, { name: "checkout", label: t("git.checkoutNew"), value: true }],
  }));
  if (!answers) return;
  const name = String(answers.name);
  await act(repo, answers.checkout ? { kind: "checkout", to: { kind: "newBranch", name, from }, carry: false } : { kind: "newBranch", name, from: from || "HEAD" });
}

export async function newTag(repo: string, commit: GitCommit): Promise<void> {
  const answers = await ask<Record<string, string | boolean>>((done) => ({
    kind: "form", title: t("git.newTag"), text: `${short(commit.id)}  ${commit.subject}`, accept: t("git.create"), done,
    fields: [{ name: "name", label: t("git.tagName"), value: "", check: checkName }, { name: "message", label: t("git.tagMessage"), value: "", optional: true }],
  }));
  if (answers) await act(repo, { kind: "tag", name: String(answers.name), id: commit.id, message: String(answers.message) });
}

export async function stash(repo: string, changes: readonly GitChange[]): Promise<void> {
  const answers = await ask<Record<string, string | boolean>>((done) => ({
    kind: "form", title: t("git.stashTitle"), text: changes.length > 0 ? t("git.stashSome", { count: changes.length }) : t("git.stashAll"), accept: t("git.stash"), done,
    fields: [{ name: "message", label: t("git.stashMessage"), value: "", optional: true }],
  }));
  if (answers) await act(repo, { kind: "stash", message: String(answers.message), paths: changes.map((change) => change.path) });
}

export async function resetTo(repo: string, commit: GitCommit): Promise<void> {
  const branch = repositoryAt(repo)?.status.branch ?? "HEAD";
  const how = await choose(t("git.resetTitle", { branch, id: short(commit.id) }), t("git.resetHint"), [
    { id: "hard", label: t("git.resetHard"), look: "danger" },
    { id: "soft", label: t("git.resetSoft") },
    { id: "mixed", label: t("git.resetMixed"), look: "primary" },
  ], commit.subject);
  if (how) await act(repo, { kind: "reset", id: commit.id, how: how as "soft" | "mixed" | "hard" });
}

// ---- the panel ---------------------------------------------------------------

let nextView = 0;

/** Opens a list of commits, or shows the one that is there already. */
export function showLog(repo: string, wanted: Partial<Omit<LogView, "id" | "repo">> = {}): void {
  const { path = null, revision = "", selected = null } = wanted;
  const known = git().views.find((view) => view.repo === repo && view.path === path && (path !== null || !view.path));
  if (known) changeGit((s) => ({ view: known.id, views: s.views.map((view) => (view === known ? { ...view, text: "", author: "", ...wanted, revision, selected } : view)) }));
  else {
    const view: LogView = { id: ++nextView, repo, path, revision, text: "", author: "", selected };
    changeGit((s) => ({ views: [...s.views, view], view: view.id }));
  }
  set({ bottom: "git" });
}

export const changeView = (id: number, part: Partial<LogView>) => changeGit((s) => ({ views: s.views.map((view) => (view.id === id ? { ...view, ...part } : view)) }));

export function closeView(id: number): void {
  changeGit((s) => {
    const views = s.views.filter((view) => view.id !== id);
    return { views, view: s.view === id ? (views.at(-1)?.id ?? null) : s.view };
  });
}

/** Everything that was done to a file or a folder. */
export function showHistory(path: string): void {
  const repo = repositoryOf(path);
  if (repo) showLog(repo.root, { path: relativePath(repo.root, path) });
}
