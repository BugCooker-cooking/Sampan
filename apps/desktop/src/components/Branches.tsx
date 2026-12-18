// The branch in the title bar, and what opens below it.

import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, CloudDownload, GitBranch, GitBranchPlus, GitCommitHorizontal, type LucideIcon, RefreshCw, Search, Server, Star, Tag, Upload } from "lucide-react";
import type { GitBranch as Branch } from "../bindings/GitBranch";
import type { GitRepository } from "../bindings/GitRepository";
import { shortcut } from "../actions";
import { act, currentRepository, newBranch, run, short, showCommit, showPush, startRepository, update, useGit } from "../git";
import { type Key, useT } from "../i18n";
import { type Answers, ask, type MenuItem, report, set, useStore } from "../state";
import { branchMenu, tagMenu } from "./branchMenu";
import { Menu, Rows } from "./common";
import { Distance, useRefs } from "./Log";

export function BranchWidget() {
  const t = useT();
  const atOpening = useStore((s) => s.project?.branch ?? null);
  const state = useGit((s) => s.state);
  // With several repositories, the one of the active file.
  useStore((s) => s.active);
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const repo = state ? currentRepository() : undefined;
  if (state && !repo) {
    const start = () => (state.version ? void startRepository().catch(report) : set({ left: "commit" }));
    return <button type="button" className="chooser branch" title={t(state.version ? "git.init" : "git.missing")} onClick={start}><GitBranch size={14} /> <span className="faint">{t("git.noneShort")}</span></button>;
  }
  if (!repo) return atOpening && <span className="chooser branch"><GitBranch size={14} /> <span>{atOpening}</span></span>;
  const { branch, commit, operation, upstream } = repo.status;
  const name = branch ?? operation?.branch ?? (commit ? short(commit) : "");
  return (
    <>
      <button
        type="button" className={`chooser branch ${at ? "open" : ""}`} title={operation ? t(`git.doing.${operation.kind}` as Key) : (upstream?.name ?? name)} aria-haspopup="dialog" aria-expanded={at !== null}
        onMouseDown={(e) => {
          // Otherwise it would be closed first, and opened again.
          if (at) e.stopPropagation();
        }}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setAt(at ? null : { x: box.left, y: box.bottom + 4 });
        }}
      >
        <GitBranch size={14} /> <span>{name}</span>
        {operation && <span className="doing">{t(`git.doing.${operation.kind}` as Key)}</span>}
        {upstream && !upstream.gone && <Distance branch={upstream} />} <ChevronDown size={13} />
      </button>
      {at && <BranchPopover x={at.x} y={at.y} repo={repo} onClose={() => setAt(null)} />}
    </>
  );
}

type Item =
  | { kind: "action"; icon: LucideIcon; label: string; hint?: string; run: () => void }
  | { kind: "repository"; repo: GitRepository }
  | { kind: "title"; label: string }
  | { kind: "branch"; branch: Branch }
  | { kind: "tag"; name: string };

const RECENT = 4;

function BranchPopover({ x, y, repo: initial, onClose }: { x: number; y: number; repo: GitRepository; onClose: () => void }) {
  const t = useT();
  const all = useGit((s) => s.state?.repositories ?? null);
  const [root, setRoot] = useState(initial.root);
  const repo = all?.find((r) => r.root === root) ?? initial;
  const refs = useRefs(repo);
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const leave = (e: MouseEvent | FocusEvent) => {
      const target = e.target as Element;
      if (!box.current?.contains(target) && !target.closest(".menu")) onClose();
    };
    window.addEventListener("mousedown", leave);
    window.addEventListener("focusin", leave);
    return () => {
      window.removeEventListener("mousedown", leave);
      window.removeEventListener("focusin", leave);
    };
  }, [onClose]);

  const checkoutRevision = async () => {
    const answers = await ask<Answers>((done) => ({
      kind: "form", title: t("git.checkoutRevision"), accept: t("git.checkout"), done, fields: [{ name: "id", label: t("git.revision"), value: "", hint: "v1.0, 3f2a91c" }],
    }));
    if (answers) await act(root, { kind: "checkout", to: { kind: "revision", id: String(answers.id).trim() }, carry: false });
  };

  const items = useMemo(() => {
    const wanted = query.trim().toLowerCase();
    const fits = (text: string) => text.toLowerCase().includes(wanted);
    const actions: Item[] = [
      { kind: "action", icon: RefreshCw, label: t("git.updateProject"), hint: shortcut("update"), run: () => void update().catch(report) },
      { kind: "action", icon: GitCommitHorizontal, label: t("git.commitDots"), hint: shortcut("commit"), run: showCommit },
      { kind: "action", icon: Upload, label: t("git.pushDots"), hint: shortcut("push"), run: () => showPush(root) },
      { kind: "action", icon: CloudDownload, label: t("git.fetch"), run: () => run(root, { kind: "fetch" }) },
      { kind: "action", icon: GitBranchPlus, label: t("git.newBranchDots"), run: () => void newBranch(root).catch(report) },
      { kind: "action", icon: Tag, label: t("git.checkoutRevision"), run: () => void checkoutRevision().catch(report) },
    ];
    const out: Item[] = actions.filter((item) => item.kind === "action" && fits(item.label));
    if (!wanted && all && all.length > 1) out.push({ kind: "title", label: t("git.repositories") }, ...all.map((r) => ({ kind: "repository" as const, repo: r })));
    const section = (label: string, list: Item[]) => {
      if (list.length > 0) out.push({ kind: "title", label }, ...list);
    };
    const branches = refs?.branches ?? [];
    const own = branches.filter((branch) => branch.remote === null && fits(branch.name));
    const byName = (list: Branch[]) => [...list].sort((a, b) => a.name.localeCompare(b.name)).map((branch) => ({ kind: "branch" as const, branch }));
    // They come with the newest first.
    const recent = wanted || own.length <= RECENT + 2 ? [] : own.filter((branch) => branch.current || own.indexOf(branch) < RECENT).slice(0, RECENT + 1);
    section(t("git.recent"), recent.map((branch) => ({ kind: "branch", branch })));
    section(t("git.local"), byName(own));
    section(t("git.remote"), byName(branches.filter((branch) => branch.remote !== null && fits(`${branch.remote}/${branch.name}`))));
    if (wanted) section(t("git.tags"), (refs?.tags ?? []).filter((tag) => fits(tag.name)).map(({ name }) => ({ kind: "tag", name })));
    return out;
  }, [refs, query, all, root, t]);

  useEffect(() => setCursor(0), [query]);

  const go = (item: Item | undefined, row?: Element | null) => {
    if (!item || item.kind === "title") return;
    if (item.kind === "action") {
      onClose();
      item.run();
    } else if (item.kind === "repository") {
      setRoot(item.repo.root);
      setCursor(0);
    } else {
      const place = row?.getBoundingClientRect() ?? box.current?.getBoundingClientRect();
      if (!place) return;
      const list = item.kind === "branch" ? branchMenu(repo, item.branch, t) : tagMenu(repo, refs, item.name, t);
      setMenu({ x: place.right - 2, y: place.top - 4, items: list.map((entry) => ({ ...entry, run: () => { onClose(); entry.run(); } })) });
    }
  };
  const move = (direction: 1 | -1) => {
    let next = cursor;
    do next += direction;
    while (items[next]?.kind === "title");
    if (items[next]) setCursor(next);
  };
  const keyDown = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") move(1);
    else if (e.key === "ArrowUp") move(-1);
    else if (e.key === "Escape") {
      // The first one is for the menu.
      if (!menu) onClose();
    }
    else if (e.key === "Enter" && !e.nativeEvent.isComposing) go(items[cursor], box.current?.querySelector(".row.selected"));
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <div ref={box} className="popover branches" role="dialog" aria-label={t("git.branches")} style={{ left: Math.min(x, innerWidth - 400), top: y }} onKeyDown={keyDown}
      onMouseDown={(e) => {
        // One can go on typing after a click.
        if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
      }}
    >
      <div className="picker-input small"><Search size={14} /><input autoFocus value={query} placeholder={t("git.searchBranches")} spellCheck={false} onChange={(e) => setQuery(e.target.value)} /></div>
      <Rows
        items={items} selected={cursor} height={27} style={{ height: Math.min(items.length * 27 + 8, innerHeight * 0.66) }} empty={<p className="empty">{t("search.nothing")}</p>}
        render={(item, i, style) => {
          if (item.kind === "title") return <div key={i} className="row title" style={{ ...style, paddingLeft: 12 }}>{item.label}</div>;
          const isSelected = i === cursor;
          const props = { className: `row ${isSelected ? "selected" : ""}`, style: { ...style, paddingLeft: 12 }, onMouseMove: () => i !== cursor && setCursor(i) };
          if (item.kind === "action") {
            const Icon = item.icon;
            return <div key={i} {...props} onClick={() => go(item)}><Icon className="icon tone-plain" size={14} /> <span className="name">{item.label}</span>{item.hint && <kbd>{item.hint}</kbd>}</div>;
          }
          if (item.kind === "repository") return <div key={i} {...props} onClick={() => go(item)}><span className={`radio ${item.repo.root === root ? "on" : ""}`} /> <span className="name">{item.repo.name}</span><span className="detail">{item.repo.status.branch}</span></div>;
          if (item.kind === "tag") return <div key={i} {...props} onClick={(e) => go(item, e.currentTarget)}><Tag className="icon tone-plain" size={13} /> <span className="name">{item.name}</span><ChevronRight className="more-here" size={13} /></div>;
          const { branch } = item;
          const Icon = branch.current ? Star : branch.remote ? Server : GitBranch;
          return (
            <div
              key={i} {...props} title={branch.subject} onClick={(e) => go(item, e.currentTarget)}
              onDoubleClick={() => {
                if (branch.current) return;
                onClose();
                run(root, { kind: "checkout", to: branch.remote ? { kind: "remoteBranch", remote: branch.remote, name: branch.name } : { kind: "branch", name: branch.name }, carry: false });
              }}
            >
              <Icon className={`icon ${branch.current ? "tone-yellow" : "tone-plain"}`} size={13} fill={branch.current ? "currentColor" : "none"} />
              <span className="name">{branch.remote ? `${branch.remote}/${branch.name}` : branch.name}</span>
              <Distance branch={branch} />
              {branch.gone ? <span className="detail bad">{t("git.gone")}</span> : branch.upstream && <span className="detail faint">{branch.upstream}</span>}
              <ChevronRight className="more-here" size={13} />
            </div>
          );
        }}
      />
      {menu && <Menu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </div>
  );
}
