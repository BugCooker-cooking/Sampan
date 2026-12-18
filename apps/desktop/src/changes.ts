// How changed files are listed: by repository, by what is to be done with
// them, and by folder if someone wants that.

import type { GitChange } from "./bindings/GitChange";
import type { GitRepository } from "./bindings/GitRepository";

export type Group = "conflict" | "changed" | "untracked";

export type Line =
  | { kind: "repository"; key: string; repo: GitRepository; changes: GitChange[] }
  | { kind: "group"; key: string; repo: GitRepository; group: Group; changes: GitChange[]; open: boolean }
  | { kind: "folder"; key: string; repo: GitRepository; name: string; path: string; depth: number; changes: GitChange[]; open: boolean }
  | { kind: "file"; key: string; repo: GitRepository; change: GitChange; depth: number };

export interface Folder {
  /** `src/main/java` if the folders in between hold nothing else. */
  name: string;
  path: string;
  folders: Folder[];
  files: GitChange[];
}

/** The folders that files are in, as a tree. */
export function treeOf(changes: readonly GitChange[]): Folder {
  const root: Folder = { name: "", path: "", folders: [], files: [] };
  const known = new Map<string, Folder>([["", root]]);
  const folder = (path: string): Folder => {
    const found = known.get(path);
    if (found) return found;
    const cut = path.lastIndexOf("/");
    const made: Folder = { name: path.slice(cut + 1), path, folders: [], files: [] };
    known.set(path, made);
    folder(cut < 0 ? "" : path.slice(0, cut)).folders.push(made);
    return made;
  };
  for (const change of changes) {
    const cut = change.path.lastIndexOf("/");
    folder(cut < 0 ? "" : change.path.slice(0, cut)).files.push(change);
  }
  const join = (at: Folder): Folder => {
    let here = at;
    for (let only = here.folders[0]; only && here.folders.length === 1 && here.files.length === 0; only = here.folders[0]) {
      here = { ...only, name: here.name ? `${here.name}/${only.name}` : only.name };
    }
    return { ...here, folders: here.folders.map(join) };
  };
  return { ...root, folders: root.folders.map(join) };
}

export const filesIn = (folder: Folder): GitChange[] => [...folder.folders.flatMap(filesIn), ...folder.files];

const groupOf = ({ kind }: GitChange): Group => (kind === "conflict" || kind === "untracked" ? kind : "changed");

/** The lines of the list. `closed` holds the keys of what is folded. */
export function arrange(repositories: readonly GitRepository[], closed: ReadonlySet<string>, byFolder: boolean): Line[] {
  const lines: Line[] = [];
  const isOnly = repositories.length === 1;
  for (const repo of repositories) {
    const { changes } = repo.status;
    if (!isOnly) lines.push({ kind: "repository", key: repo.root, repo, changes });
    for (const group of ["conflict", "changed", "untracked"] as const) {
      const files = changes.filter((change) => groupOf(change) === group);
      if (files.length === 0) continue;
      const key = `${repo.root}\n${group}`;
      const open = !closed.has(key);
      lines.push({ kind: "group", key, repo, group, changes: files, open });
      if (!open) continue;
      const list = (all: readonly GitChange[], depth: number) => {
        for (const change of all) lines.push({ kind: "file", key: `${repo.root}\n${change.path}`, repo, change, depth });
      };
      if (!byFolder) {
        list(files, 0);
        continue;
      }
      const walk = (folder: Folder, depth: number) => {
        for (const inner of folder.folders) {
          const innerKey = `${key}\n${inner.path}`;
          const isOpen = !closed.has(innerKey);
          lines.push({ kind: "folder", key: innerKey, repo, name: inner.name, path: inner.path, depth, changes: filesIn(inner), open: isOpen });
          if (isOpen) walk(inner, depth + 1);
        }
        list(folder.files, depth);
      };
      walk(treeOf(files), 0);
    }
  }
  return lines;
}
