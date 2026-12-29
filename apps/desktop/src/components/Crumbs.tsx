// Where the open file is and what the cursor is in, at the foot of the window.
// Each part opens what lies beside it, as in IDEA's navigation bar.

import { Fragment, type ReactNode, useLayoutEffect, useRef, useState } from "react";
import type { DirEntry } from "../bindings/DirEntry";
import type { OutlineItem } from "../bindings/OutlineItem";
import { consoleOf, sourceOf } from "../database";
import { open, reveal } from "../editor/documents";
import { call } from "../host/api";
import { folderOf } from "../host/platform";
import { enclosing, useOutline } from "../outline";
import { type MenuItem, projectId, report, type Tab, useStore } from "../state";
import { ChevronRight } from "../icons";
import { FileIcon, FolderIcon, KindBadge, Menu } from "./common";
import { EntryIcon, TypeSign } from "./EntryIcon";

interface Crumb {
  key: string;
  label: string;
  icon?: ReactNode;
  /** What can be chosen in its place. */
  beside?: () => Promise<MenuItem[]> | MenuItem[];
}

const SOURCE_ROOT = /(?:^|\/)src\/[^/]+\/(?:java|kotlin|groovy)$/;

/** The folders above a file, where the parts of a package stay together. */
export function foldersOf(root: string, path: string): { label: string; path: string }[] {
  const inside = folderOf(path).slice(root.length).replace(/\\/g, "/").replace(/^\//, "");
  const out: { label: string; path: string }[] = [];
  let here = "";
  let isPackage = false;
  for (const part of inside.split("/").filter(Boolean)) {
    const inPackage = SOURCE_ROOT.test(here);
    here = here ? `${here}/${part}` : part;
    const last = out.at(-1);
    const full = root + (root.includes("\\") ? "\\" : "/") + (root.includes("\\") ? here.replace(/\//g, "\\") : here);
    if (isPackage && last) {
      last.label += `.${part}`;
      last.path = full;
    } else out.push({ label: part, path: full });
    isPackage ||= inPackage;
  }
  return out;
}

async function list(folder: string, current: string): Promise<MenuItem[]> {
  const entries = await call("fs.list", { project: projectId(), path: folder });
  return entries.filter((entry) => !entry.excluded).map((entry) => ({
    label: entry.name, icon: <EntryIcon entry={entry} />, checked: entry.path === current || current.startsWith(`${entry.path}/`) || undefined,
    run: () => void openEntry(entry).catch(report),
  }));
}

/** A folder leads on to its first file, which shows where it is. */
async function openEntry(entry: DirEntry): Promise<void> {
  let at = entry;
  for (let depth = 0; at.isDir && depth < 12; depth++) {
    const inside = await call("fs.list", { project: projectId(), path: at.path });
    const next = inside.find((e) => !e.isDir) ?? inside.find((e) => !e.excluded);
    if (!next) return;
    at = next;
  }
  if (!at.isDir) await open({ path: at.path, libraryType: null });
}

const members = (items: readonly OutlineItem[], depth: number, within: OutlineItem | undefined, chosen: OutlineItem | undefined): MenuItem[] =>
  items
    .filter((item) => item.depth === depth && (!within || (item.span.line >= within.span.line && item.span.line <= within.lastLine)))
    .map((item) => ({ label: item.name, hint: item.detail, icon: <TypeSign kind={item.kind} nature={item.nature ?? null} />, checked: item === chosen || undefined, run: () => reveal(item.span) }));

function crumbsOf(tab: Tab, root: string, project: string, items: readonly OutlineItem[], line: number): Crumb[] {
  const of = tab.table ?? consoleOf(tab.path)?.target;
  if (of) {
    const last = tab.table ? { label: tab.table.name, icon: <KindBadge kind="table" /> } : { label: consoleOf(tab.path)?.name ?? tab.title, icon: <FileIcon name="console.sql" /> };
    return [
      { key: "source", label: sourceOf(of.source)?.name ?? "" }, { key: "schema", label: of.schema, icon: <KindBadge kind="schema" /> }, { key: "what", ...last },
    ].filter((crumb) => crumb.label);
  }
  const around = enclosing(items, line);
  const declared = around.map((item, i): Crumb => ({
    key: `d${i}`, label: item.name.replace(/\(.*/s, "()"), icon: <TypeSign kind={item.kind} nature={item.nature ?? null} />, beside: () => members(items, item.depth, around[i - 1], item),
  }));
  if (tab.libraryType) {
    const parts = tab.libraryType.split(".");
    return [{ key: "package", label: parts.slice(0, -1).join("."), icon: <FolderIcon open={false} isPackage /> }, ...(declared.length > 0 ? declared : [{ key: "type", label: parts.at(-1) ?? "", icon: <KindBadge kind="class" /> }])];
  }
  if (!tab.path.startsWith(root)) return [{ key: "file", label: tab.title, icon: <FileIcon name={tab.title} /> }];
  const folders = foldersOf(root, tab.path);
  // Each part shows what is beside it, which is what its folder holds.
  const places: Crumb[] = [
    { key: "project", label: project, beside: () => list(root, tab.path) },
    ...folders.map((folder, i) => ({ key: folder.path, label: folder.label, beside: () => list(folders[i - 1]?.path ?? root, tab.path) })),
  ];
  const isItsClass = around[0] && tab.title === `${around[0].name}.java`;
  // The same picture as in the project tree.
  const own = items.find((item) => item.depth === 0 && tab.title === `${item.name}.java`);
  const file: Crumb = { key: "file", label: tab.title, icon: own ? <TypeSign kind={own.kind} nature={own.nature ?? null} /> : <FileIcon name={tab.title} />, beside: () => list(folderOf(tab.path), tab.path) };
  return [...places, ...(isItsClass ? [] : [file]), ...declared];
}

export function Crumbs({ tab }: { tab: Tab }) {
  const root = useStore((s) => s.project?.root ?? "");
  const project = useStore((s) => s.project?.name ?? "");
  const line = useStore((s) => s.cursor.line);
  const items = useOutline();
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[]; key: string } | null>(null);
  const box = useRef<HTMLElement>(null);
  const crumbs = crumbsOf(tab, root, project, items, line - 1);
  // The end says most. If there is no room, the beginning goes.
  useLayoutEffect(() => {
    if (box.current) box.current.scrollLeft = box.current.scrollWidth;
  });
  const show = async (crumb: Crumb, button: HTMLElement) => {
    const { left, top } = button.getBoundingClientRect();
    const found = (await crumb.beside?.()) ?? [];
    if (found.length > 0) setMenu({ x: left - 6, y: top - 6, items: found, key: crumb.key });
  };
  return (
    <nav className="crumbs" ref={box} onScroll={(e) => e.currentTarget.toggleAttribute("data-scrolled", e.currentTarget.scrollLeft > 1)}>
      {crumbs.map((crumb, i) => (
        <Fragment key={crumb.key}>
          {i > 0 && <ChevronRight size={12} className="crumb-arrow" />}
          <button type="button" className={menu?.key === crumb.key ? "open" : ""} disabled={!crumb.beside} onClick={(e) => void show(crumb, e.currentTarget).catch(report)}>{crumb.icon}<span>{crumb.label}</span></button>
        </Fragment>
      ))}
      {menu && <Menu above x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </nav>
  );
}
