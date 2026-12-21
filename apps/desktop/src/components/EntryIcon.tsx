// The picture of a file or a class, with what the host knows of it.

import type { DirEntry } from "../bindings/DirEntry";
import type { HitKind } from "../bindings/HitKind";
import type { Nature } from "../bindings/Nature";
import { AbstractClassNode, ExceptionNode, type Icon, MainNode, TestNode } from "../icons";
import { FileIcon, FolderIcon, KindBadge } from "./common";

const natures: Record<Nature, Icon> = { runnable: MainNode, test: TestNode, exception: ExceptionNode, abstract: AbstractClassNode };

export function TypeSign({ kind, nature }: { kind: HitKind; nature: Nature | null }) {
  const Special = kind === "class" && nature ? natures[nature] : null;
  return Special ? <span className="sign"><Special /></span> : <KindBadge kind={kind} />;
}

export function EntryIcon({ entry, open = false, isPackage = false }: { entry: DirEntry; open?: boolean; isPackage?: boolean }) {
  if (entry.isDir) return <FolderIcon open={open} excluded={entry.excluded} role={entry.role} isPackage={isPackage} />;
  // A Java file is known by what it declares.
  return entry.kind && entry.name.endsWith(".java") ? <TypeSign kind={entry.kind} nature={entry.nature} /> : <FileIcon name={entry.name} />;
}
