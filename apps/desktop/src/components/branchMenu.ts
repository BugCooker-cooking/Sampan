// What can be done with a branch or a tag, wherever it is listed.

import type { GitBranch } from "../bindings/GitBranch";
import type { GitRefs } from "../bindings/GitRefs";
import type { GitRepository } from "../bindings/GitRepository";
import { shortcut } from "../shortcuts";
import { act, checkName, choose, deleteBranch, newBranch, run, showLog, showPush } from "../git";
import type { useT } from "../i18n";
import { ask, type Answers, type MenuItem, report } from "../state";

type T = ReturnType<typeof useT>;

async function rename(repo: string, name: string, t: T): Promise<void> {
  const answers = await ask<Answers>((done) => ({
    kind: "form", title: t("git.renameBranch"), accept: t("git.rename"), done,
    fields: [{ name: "name", label: t("git.branchName"), value: name, check: checkName }],
  }));
  if (answers && answers.name !== name) await act(repo, { kind: "renameBranch", name, to: String(answers.name) });
}

async function deleteRemote(repo: string, branch: GitBranch, t: T): Promise<void> {
  const answer = await choose(t("git.deleteRemoteTitle", { name: `${branch.remote}/${branch.name}` }), t("git.deleteRemoteHint"), [{ id: "delete", label: t("git.delete"), look: "danger" }]);
  if (answer) await deleteBranch(repo, branch);
}

export function branchMenu(repo: GitRepository, branch: GitBranch, t: T): MenuItem[] {
  const { root } = repo;
  const { name, remote } = branch;
  const full = remote ? `${remote}/${name}` : name;
  const current = repo.status.branch;
  const create = { label: t("git.newBranchFromThis", { name: full }), run: () => void newBranch(root, full, full).catch(report) };
  if (branch.current) {
    return [
      { label: t("git.update"), hint: shortcut("update"), run: () => run(root, { kind: "pull", how: "auto", carry: false }) },
      { label: t("git.pushDots"), hint: shortcut("push"), run: () => showPush(root) },
      { ...create, separated: true },
      { label: t("git.renameDots"), run: () => void rename(root, name, t).catch(report) },
    ];
  }
  const items: MenuItem[] = [
    { label: t("git.checkout"), disabled: branch.worktree !== null, run: () => run(root, { kind: "checkout", to: remote ? { kind: "remoteBranch", remote, name } : { kind: "branch", name }, carry: false }) },
    create,
  ];
  if (current) {
    items.push(
      { label: t("git.mergeInto", { name: full, branch: current }), separated: true, run: () => run(root, { kind: "merge", name: full }) },
      { label: t("git.rebaseOnto", { name: full, branch: current }), run: () => run(root, { kind: "rebase", onto: full }) },
      { label: t("git.onlyIn", { name: full }), separated: true, run: () => showLog(root, { revision: `${current}..${full}` }) },
    );
  }
  if (remote) items.push({ label: t("git.deleteRemote"), separated: true, run: () => void deleteRemote(root, branch, t).catch(report) });
  else {
    items.push(
      { label: t("git.renameDots"), separated: true, run: () => void rename(root, name, t).catch(report) },
      { label: t("git.deleteBranch"), disabled: branch.worktree !== null, run: () => void deleteBranch(root, branch).catch(report) },
    );
  }
  return items;
}

export function tagMenu(repo: GitRepository, refs: GitRefs | null, name: string, t: T): MenuItem[] {
  const { root } = repo;
  const drop = async () => {
    if (await choose(t("git.deleteTagTitle", { name }), undefined, [{ id: "delete", label: t("git.deleteTag"), look: "danger" }])) await act(root, { kind: "deleteTag", name });
  };
  return [
    { label: t("git.checkout"), run: () => run(root, { kind: "checkout", to: { kind: "revision", id: `refs/tags/${name}` }, carry: false }) },
    { label: t("git.newBranchFromThis", { name }), run: () => void newBranch(root, `refs/tags/${name}`, name).catch(report) },
    ...(refs?.remotes ?? []).map((remote, i) => ({ label: t("git.pushTo", { name: remote.name }), separated: i === 0, run: () => run(root, { kind: "pushTag", remote: remote.name, name }) })),
    { label: t("git.deleteTag"), separated: true, run: () => void drop().catch(report) },
  ];
}
