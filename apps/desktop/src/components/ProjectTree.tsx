import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, CollapseAll, Locate, Refresh } from "../icons";
import type { DirEntry } from "../bindings/DirEntry";
import { newTerminal } from "../consoles";
import { compareActive } from "../editor/changes";
import { canSplit, open, renamed, saveAll, splitTab } from "../editor/documents";
import { markOf, repositoryOf, rollback, showHistory, useGit } from "../git";
import { call } from "../host/api";
import { baseName, folderOf, joinPath, relativePath } from "../host/platform";
import { useT } from "../i18n";
import { get, type MenuItem, projectId, report, set, useStore } from "../state";
import { renameAt, reviseAt } from "../refactoring";
import { runPath } from "../testing";
import { IconButton, Menu, Rows } from "./common";
import { EntryIcon } from "./EntryIcon";
import { Hide } from "./Hide";
import { newJavaFile, packageOf } from "./newFile";
import { PanelHeader } from "./PanelHeader";

interface Row {
  entry: DirEntry;
  depth: number;
}

/** A Java file has the name of its class, so they change together. */
async function refactorClass({ path, name, isDir, kind }: DirEntry, mode: "move" | "delete" | "rename"): Promise<boolean> {
  if (isDir || !kind || !name.endsWith(".java")) return false;
  await saveAll();
  const { text } = await call("fs.read", { project: projectId(), path });
  const found = (await call("java.outline", { text })).find((item) => item.depth === 0 && item.name === name.slice(0, -".java".length));
  if (!found) return false;
  const before = text.split("\n").slice(0, found.span.line);
  const offset = before.reduce((sum, line) => sum + line.length + 1, 0) + found.span.column;
  if (mode !== "rename") {
    await reviseAt(mode, path, text, offset);
    return true;
  }
  const row = document.querySelector(".tree .row.selected .name")?.getBoundingClientRect();
  await renameAt(path, null, text, offset, row ? { x: row.left, y: row.bottom } : null);
  return true;
}

export function ProjectTree() {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const filesVersion = useStore((s) => s.filesVersion);
  const loading = useStore((s) => s.project?.loading);
  const active = useStore((s) => {
    const tab = s.tabs.find((t) => t.id === s.active);
    return tab && !tab.libraryType && !tab.table && tab.comparison?.right.kind !== "nothing" ? tab.path : null;
  });
  const state = useGit((s) => s.state);
  const [folders, setFolders] = useState<Record<string, DirEntry[]>>({});
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [selected, setSelected] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; entry: DirEntry | null } | null>(null);
  const shown = useRef(expanded);
  shown.current = expanded;

  const list = useCallback(async (path: string) => {
    const entries = await call("fs.list", { project: projectId(), path }).catch(() => null);
    setFolders((all) => {
      if (entries) return { ...all, [path]: entries };
      const { [path]: _gone, ...rest } = all;
      return rest;
    });
    return entries;
  }, []);

  useEffect(() => {
    void list(root);
    shown.current.forEach((path) => void list(path));
  }, [root, filesVersion, loading, list]);

  const rows = useMemo(() => {
    const out: Row[] = [];
    const add = (path: string, depth: number) => {
      for (const entry of folders[path] ?? []) {
        out.push({ entry, depth });
        if (entry.isDir && expanded.has(entry.path)) add(entry.path, depth + 1);
      }
    };
    add(root, 0);
    return out;
  }, [folders, expanded, root]);

  const toggle = useCallback(
    (path: string, wanted?: boolean) => {
      const opening = wanted ?? !shown.current.has(path);
      setExpanded((all) => {
        const next = new Set(all);
        if (opening) next.add(path);
        else next.delete(path);
        return next;
      });
      if (opening) void list(path);
    },
    [list],
  );

  const revealFile = useCallback(
    async (file: string) => {
      if (!file.startsWith(root)) return;
      // Folders in between may be joined, so the way is found level by level.
      let at = root;
      const opened: string[] = [];
      for (;;) {
        const entries: DirEntry[] = (await list(at)) ?? [];
        const next = entries.find((e) => e.isDir && (file.startsWith(`${e.path}/`) || file.startsWith(`${e.path}\\`)));
        if (!next) break;
        opened.push(next.path);
        at = next.path;
      }
      setExpanded((all) => new Set([...all, ...opened]));
      setSelected(file);
    },
    [list, root],
  );

  // Open the sources of a project that is opened for the first time.
  useEffect(() => {
    setExpanded(new Set());
    setSelected(null);
  }, [root]);

  const openEntry = (entry: DirEntry) => {
    setSelected(entry.path);
    if (entry.isDir) toggle(entry.path);
    else void open({ path: entry.path, libraryType: null }).catch(report);
  };

  const keyDown = (e: React.KeyboardEvent) => {
    const index = rows.findIndex((r) => r.entry.path === selected);
    const row = rows[index];
    const move = (to: number) => setSelected(rows[Math.min(rows.length - 1, Math.max(0, to))]?.entry.path ?? null);
    if (e.key === "ArrowDown") move(index + 1);
    else if (e.key === "ArrowUp") move(index - 1);
    else if (e.key === "ArrowRight" && row?.entry.isDir) expanded.has(row.entry.path) ? move(index + 1) : toggle(row.entry.path, true);
    else if (e.key === "ArrowLeft" && row) {
      if (row.entry.isDir && expanded.has(row.entry.path)) toggle(row.entry.path, false);
      else move(rows.slice(0, index).findLastIndex((r) => r.depth < row.depth));
    } else if (e.key === "Enter" && row) openEntry(row.entry);
    else if (e.key === "F6" && e.shiftKey && row) void rename(row.entry).catch(report);
    else if (e.key === "F6" && !e.altKey && !e.metaKey && !e.ctrlKey && row?.entry.kind && row.entry.name.endsWith(".java")) void refactorClass(row.entry, "move").catch(report);
    else return;
    e.preventDefault();
  };

  const create = (folder: string, what: "file" | "folder" | "class") => {
    const title = t(what === "file" ? "prompt.fileName" : what === "folder" ? "prompt.folderName" : "prompt.className");
    const done = async (typed: string) => {
      const java = what === "class" ? newJavaFile(typed, folder) : null;
      const path = joinPath(folder, java?.name ?? typed.trim());
      await call("fs.create", { project: projectId(), path, what: what === "folder" ? "folder" : "file", text: java?.text ?? "" });
      if (folder !== root) toggle(folder, true);
      await list(folder);
      if (what !== "folder") await open({ path, libraryType: null, span: java ? { line: java.text.split("\n").length - 3, column: 0, endColumn: 0 } : undefined });
    };
    set({ dialog: { kind: "prompt", title, value: "", done: (typed) => void done(typed).catch(report) } });
  };

  const rename = async (entry: DirEntry) => {
    const old = baseName(entry.path);
    if (await refactorClass(entry, "rename")) return;
    const dot = entry.isDir ? -1 : old.lastIndexOf(".");
    const done = async (name: string) => {
      const to = joinPath(folderOf(entry.path), name.trim());
      if (to === entry.path) return;
      await saveAll();
      await call("fs.rename", { project: projectId(), path: entry.path, to });
      await renamed(entry.path, to);
    };
    set({ dialog: { kind: "prompt", title: t("tree.rename"), value: old, select: dot > 0 ? dot : old.length, done: (name) => void done(name).catch(report) } });
  };

  const gitItems = (entry: DirEntry): MenuItem[] => {
    const repo = repositoryOf(entry.path);
    const mark = markOf(state, entry.path, entry.isDir);
    if (!repo || entry.path === repo.root || mark === "ignored") return [];
    const inside = relativePath(repo.root, entry.path);
    const changes = repo.status.changes.filter(({ path }) => path === inside || path.startsWith(`${inside}/`));
    const items: MenuItem[] = [];
    if (mark === "untracked") {
      items.push({ label: t("git.ignore"), run: () => void call("git.ignore", { project: projectId(), repo: repo.root, path: inside }).catch(report) });
    } else {
      if (changes.length > 0 && !entry.isDir) items.push({ label: t("diff.withCommitted"), run: () => void compareActive(entry.path).catch(report) });
      if (changes.some((change) => change.kind !== "untracked")) items.push({ label: t("git.rollback"), run: () => void rollback(repo.root, changes).catch(report) });
      items.push({ label: t("git.history"), run: () => showHistory(entry.path) });
    }
    return items.map((item, i) => ({ ...item, separated: i === 0 }));
  };

  const testItems = (entry: DirEntry): MenuItem[] => {
    if (!entry.hasTests) return [];
    const name = entry.isDir ? (packageOf(entry.path) || baseName(entry.path)) : entry.name.replace(/\.java$/, "");
    const go = (debug: boolean) => () => void runPath(entry.path, entry.isDir, debug).catch(report);
    return [{ label: t(entry.isDir ? "tests.runIn" : "tests.runNamed", { name }), run: go(false) }, { label: t(entry.isDir ? "tests.debugIn" : "tests.debugNamed", { name }), run: go(true) }];
  };

  const menuItems = (entry: DirEntry | null): MenuItem[] => {
    const folder = !entry ? root : entry.isDir ? entry.path : folderOf(entry.path);
    const tests = entry ? testItems(entry) : [{ label: t("tests.runAll"), run: () => void runPath(root, true, false).catch(report) }];
    const isPackage = packageOf(folder) !== null;
    const items: MenuItem[] = [
      ...tests,
      ...(isPackage ? [{ label: t("tree.newClass"), separated: tests.length > 0, run: () => create(folder, "class") }] : []),
      { label: t("tree.newFile"), separated: tests.length > 0 && !isPackage, run: () => create(folder, "file") },
      { label: t("tree.newFolder"), run: () => create(folder, "folder") },
      { label: t("find.here"), separated: true, run: () => {
        set((s) => ({ bottom: "find", find: { ...s.find, usagesOf: null, query: { ...s.find.query, directory: relativePath(root, folder) } } }));
        requestAnimationFrame(() => document.querySelector<HTMLInputElement>(".find-header input")?.focus());
      } },
      { label: t("history.name"), run: () => set({ dialog: { kind: "history", path: entry?.path } }) },
      { label: t("tree.terminalHere"), run: () => void newTerminal(folder).catch(report) },
    ];
    if (!entry) return items;
    const remove = () => void call("fs.delete", { project: projectId(), path: entry.path }).catch(report);
    return [
      ...items,
      ...(!entry.isDir && !/\.sql$/i.test(entry.path) && get().tabs.some((tab) => tab.path !== entry.path && canSplit(tab))
        ? [{ label: t("split.right"), run: () => void open({ path: entry.path, libraryType: null }).then(() => splitTab(entry.path, "right")).catch(report) }] : []),
      { label: t("tree.copyPath"), run: () => void navigator.clipboard.writeText(entry.path) },
      ...gitItems(entry),
      { label: t("tree.rename"), hint: "⇧F6", separated: true, run: () => void rename(entry).catch(report) },
      ...(!entry.isDir && entry.kind && entry.name.endsWith(".java") ? [
        { label: t("actions.moveClass"), hint: "F6", run: () => void refactorClass(entry, "move").catch(report) },
        { label: t("actions.safeDelete"), run: () => void refactorClass(entry, "delete").catch(report) },
      ] : []),
      { label: t("tree.delete"), run: () => set({ dialog: { kind: "confirm", title: t("tree.deleteConfirm", { name: entry.name }), done: remove } }) },
    ];
  };

  return (
    <section className="panel">
      <PanelHeader title={t("panel.project")}>
        <IconButton icon={Locate} label={t("tree.reveal")} disabled={!active?.startsWith(root)} onClick={() => active && void revealFile(active)} />
        <IconButton icon={CollapseAll} label={t("tree.collapse")} disabled={expanded.size === 0} onClick={() => setExpanded(new Set())} />
        <IconButton icon={Refresh} label={t("tree.refresh")} onClick={() => [root, ...expanded].forEach((path) => void list(path))} />
        <Hide side="left" />
      </PanelHeader>
      <div className="tree" onContextMenu={(e) => {
        e.preventDefault();
        if (e.target === e.currentTarget || !(e.target as Element).closest(".row")) setMenu({ x: e.clientX, y: e.clientY, entry: null });
      }}>
        <Rows
          items={rows} selected={rows.findIndex((r) => r.entry.path === selected)} tabIndex={0} onKeyDown={keyDown} role="tree"
          render={({ entry, depth }, _, style) => {
            const isOpen = expanded.has(entry.path);
            const mark = entry.excluded ? null : markOf(state, entry.path, entry.isDir);
            const isPackage = entry.isDir && packageOf(entry.path.slice(0, -entry.name.length - 1)) !== null;
            return (
              <div
                key={entry.path} role="treeitem" aria-selected={entry.path === selected} aria-expanded={entry.isDir ? isOpen : undefined}
                className={`row ${entry.path === selected ? "selected" : ""} ${entry.excluded ? "excluded" : ""} ${entry.path === active ? "current" : ""}`}
                style={{ ...style, paddingLeft: 8 + depth * 15 }}
                onClick={() => (entry.isDir ? openEntry(entry) : setSelected(entry.path))}
                onDoubleClick={() => !entry.isDir && openEntry(entry)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setSelected(entry.path);
                  setMenu({ x: e.clientX, y: e.clientY, entry });
                }}
              >
                {depth > 0 && <span className="tree-guides" aria-hidden="true" style={{ width: depth * 15 }} />}
                <span className="chevron">{entry.isDir && (isOpen ? <ChevronDown /> : <ChevronRight />)}</span>
                <EntryIcon entry={entry} open={isOpen} isPackage={isPackage} />
                <span className={`name mark-${mark ?? "none"}`}>{isPackage ? entry.name.replace(/\//g, ".") : entry.name}</span>
              </div>
            );
          }}
        />
      </div>
      {menu && <Menu x={menu.x} y={menu.y} items={menuItems(menu.entry)} onClose={() => setMenu(null)} />}
    </section>
  );
}
