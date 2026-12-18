// What a changed file looks like, wherever it is listed.

import type { CSSProperties, ReactNode } from "react";
import type { GitChange } from "../bindings/GitChange";
import type { GitChangeKind } from "../bindings/GitChangeKind";
import { baseName } from "../host/platform";
import { type Key, useT } from "../i18n";
import { FileIcon, Rows } from "./common";

const letters: Record<GitChangeKind, string> = { added: "A", modified: "M", deleted: "D", renamed: "R", untracked: "U", conflict: "!" };

const folderIn = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));

/** Where there is little room, the end says more than the start. */
const Folder = ({ path }: { path: string }) => <span className="detail faint from-end"><bdi dir="ltr">{path}</bdi></span>;

/** The contents of a row: icon, name, folder and a letter for what was done. */
export function ChangedFile({ change, withFolder = true, children }: { change: GitChange; withFolder?: boolean; children?: ReactNode }) {
  const t = useT();
  const name = baseName(change.path);
  return (
    <>
      <FileIcon name={name} kind={name.endsWith(".java") ? "class" : null} />
      <span className={`name mark-${change.kind}`}>{name}</span>
      {withFolder && folderIn(change.path) && <Folder path={folderIn(change.path)} />}
      {change.from && <Folder path={`← ${withFolder || folderIn(change.from) !== folderIn(change.path) ? change.from : baseName(change.from)}`} />}
      {children}
      <span className={`letter mark-${change.kind}`} title={t(`change.${change.kind}` as Key)}>{letters[change.kind]}</span>
    </>
  );
}

/** A simple list of files. */
export function ChangeList({ changes, selected, onShow, onOpen, onMenu }: {
  changes: readonly GitChange[];
  selected?: string | null;
  onShow: (change: GitChange) => void;
  onOpen?: (change: GitChange) => void;
  onMenu?: (change: GitChange, e: React.MouseEvent) => void;
}) {
  const at = changes.findIndex((change) => change.path === selected);
  const keyDown = (e: React.KeyboardEvent) => {
    const next = e.key === "ArrowDown" ? at + 1 : e.key === "ArrowUp" ? at - 1 : e.key === "Enter" ? at : -1;
    const change = changes[next];
    if (!change) return;
    e.preventDefault();
    if (e.key === "Enter") onOpen?.(change);
    else onShow(change);
  };
  const row = (change: GitChange, _: number, style: CSSProperties) => (
    <div
      key={change.path} className={`row change ${change.path === selected ? "selected" : ""}`} style={{ ...style, paddingLeft: 12 }} title={change.path}
      onClick={() => onShow(change)} onDoubleClick={() => onOpen?.(change)}
      onContextMenu={(e) => {
        if (!onMenu) return;
        e.preventDefault();
        onMenu(change, e);
      }}
    >
      <ChangedFile change={change} />
    </div>
  );
  return <Rows items={changes} selected={at} tabIndex={0} onKeyDown={keyDown} render={row} />;
}
