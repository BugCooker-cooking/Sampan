import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { markReviewed, reviewNext, stopActivity, useActivity } from "../activity";
import { reviewed } from "../activityModel";
import type { Activity } from "../bindings/Activity";
import type { ChatPhase } from "../bindings/ChatPhase";
import type { DirEntry } from "../bindings/DirEntry";
import { layout, togglePin, useCompanion } from "../companion";
import { open } from "../editor/documents";
import { call, inDesktopApp } from "../host/api";
import { baseName, folderOf, isMac, relativePath } from "../host/platform";
import { t, useT } from "../i18n";
import { pair, requests } from "../localChat";
import {
  ArrowLeft, ArrowUpRight, ChevronDown, ChevronRight, Circle, CircleCheck, DiffFile, Filter, Folder, Maximize, Pin, PinOff,
  Refresh, Spinner, Stop, Window,
} from "../icons";
import { projectId, report, toast, useStore } from "../state";
import { Empty, FileIcon, IconButton, Menu, Rows } from "./common";
import "./Companion.css";

async function inspect(path: string, diff: boolean) {
  const id = projectId();
  const session = useActivity.getState().current?.session;
  if (!await layout("wide") || id !== projectId() || session !== useActivity.getState().current?.session) return;
  if (diff) await reviewNext(path, 0);
  else await open({ path, libraryType: null });
}

function Apps({ session }: { session: number }) {
  const t = useT();
  const [apps, show] = useState<string[]>([]);
  const [at, place] = useState<{ x: number; y: number }>();
  const [opening, sending] = useState(false);
  const project = projectId();
  useEffect(() => {
    if (!inDesktopApp || !isMac) return;
    let active = true;
    void call("activity.desktopApps", { project, session }).then(items => {
      if (active) show(items);
    }).catch(e => { if (active) report(e); });
    return () => { active = false; };
  }, [project, session]);

  async function launch(app: string) {
    if (opening || project !== projectId() || useActivity.getState().current?.session !== session) return;
    sending(true);
    try {
      if (app === "ChatGPT") { await layout("local"); return; }
      if (!await call("activity.openDesktop", { project, session, app })) toast(t("companion.unavailable", { app }), true);
    } catch (error) {
      report(error);
    } finally {
      sending(false);
    }
  }
  if (!apps.length) return <strong data-tauri-drag-region>{t("companion.preview")}</strong>;
  return <>
    <button type="button" className="sc-apps" title={t("companion.switchHint")} aria-haspopup="menu" aria-expanded={!!at}
      disabled={opening} onClick={event => {
        const rect = event.currentTarget.getBoundingClientRect();
        place({ x: rect.left, y: rect.bottom + 4 });
      }}>
      {t("companion.switch")}<ChevronDown size={13} />
    </button>
    {at && <Menu x={at.x} y={at.y} onClose={() => place(undefined)} initialFocus="first"
      items={apps.map(app => ({ label: app, icon: app === "ChatGPT" ? <Window /> : <ArrowUpRight />, run: () => void launch(app) }))} />}
  </>;
}

function LocalApp({ project, session }: { project: number; session: number }) {
  const label = useT();
  const [phase, show] = useState<ChatPhase>("starting");
  const link = useRef<ReturnType<typeof pair> | null>(null);
  useLayoutEffect(() => {
    const active = pair({
      send: requests(project, session),
      listen: async focus => {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        return getCurrentWindow().onFocusChanged(event => focus(event.payload));
      },
      show,
      expand: () => { if (useCompanion.getState().mode === "local") void layout("wide"); },
      failedRestore: () => toast(t("local.restoreFailed"), true),
    });
    link.current = active;
    const frame = requestAnimationFrame(() => void active.start());
    return () => {
      cancelAnimationFrame(frame);
      link.current = null;
      active.close();
    };
  }, [project, session]);
  const loading = phase === "starting" || phase === "detached" || phase === "moved";
  return <div className="sc-client" data-phase={phase} role="status">
    {loading ? <Spinner className="spin" size={24} /> : <Window size={32} />}
    <strong>{label("local.native")}</strong>
    <p>{label(`local.${phase}`)}</p>
    {!loading && phase !== "linked" && <div className="sc-client-actions">
      {phase === "permission" && <button type="button" className="button primary" onClick={() => void link.current?.authorize()}>
        {label("local.authorize")}
      </button>}
      <button type="button" className={phase === "permission" ? "button" : "button primary"}
        onClick={() => void link.current?.start()}><Refresh size={14} />{label("local.retry")}</button>
      <button type="button" className="button" onClick={() => void layout("side")}>{label("local.side")}</button>
    </div>}
  </div>;
}

function Browse({ root, revision, stack, change }: {
  root: string; revision: number; stack: string[]; change: (next: string[]) => void;
}) {
  const t = useT();
  // Breadcrumbs retain the real parents of compressed Java packages.
  const [entries, list] = useState<DirEntry[]>();
  const [version, refresh] = useState(0);
  const current = stack.at(-1)!;
  const previous = useRef("");
  useEffect(() => {
    const initial = previous.current !== current;
    if (initial) list(undefined);
    const id = projectId();
    let live = true;
    const timer = setTimeout(() => {
      void call("fs.list", { project: id, path: current }).then(items => {
        if (live && id === projectId()) {
          previous.current = current;
          list(items);
        }
      }).catch(error => {
        if (!live || id !== projectId()) return;
        if (current !== root) change([root]);
        list([]);
        report(error);
      });
    }, initial ? 0 : 160);
    return () => { live = false; clearTimeout(timer); };
  }, [current, root, revision, version]);
  return <>
    <div className="sc-path">
      <IconButton icon={ArrowLeft} label={t("companion.back")} disabled={stack.length <= 1}
        onClick={() => change(stack.slice(0, -1))} />
      <span title={current}><bdi dir="ltr">{relativePath(root, current) || baseName(root)}</bdi></span>
      <IconButton icon={Refresh} label={t("tree.refresh")} onClick={() => refresh(n => n+1)} />
    </div>
    <Rows key={current} className="sc-browse" height={32} items={entries ?? []}
      empty={<Empty icon={Folder}>{t(entries ? "companion.folderEmpty" : "companion.loading")}</Empty>}
      render={(entry, _, style) => <button type="button" key={entry.path} style={style}
        title={relativePath(root, entry.path)} className="row"
        onClick={() => entry.isDir ? change([...stack, entry.path]) : void inspect(entry.path, false).catch(report)}>
        {entry.isDir ? <Folder /> : <FileIcon name={entry.name} kind={entry.kind} />}
        <span className="name" dir="auto">{entry.name}</span>
        {entry.isDir && <ChevronRight size={13} />}
      </button>} />
  </>;
}

function Edits({ current, root, filter, select }: {
  current: Activity; root: string; filter: boolean; select: (value: boolean) => void;
}) {
  const t = useT();
  const seen = useActivity(s => s.seen);
  const { files } = current;
  const todo = files.filter(file => !reviewed(seen, file));
  return <>
    <div className="sc-summary">
      <strong>{t("companion.toReview", { count: todo.length })}</strong>
      {files.length > 0 && <span className="sc-count">
        <span>+{files.reduce((n, file) => n + file.added, 0)}</span>
        <span>−{files.reduce((n, file) => n + file.removed, 0)}</span>
      </span>}
      <IconButton icon={Filter} label={t("activity.onlyUnseen", { count: todo.length })} active={filter} onClick={() => select(!filter)} />
    </div>
    <Rows items={filter ? todo : files} height={54} className="sc-edits"
      empty={<div className="sc-empty">
        {files.length ? <CircleCheck size={25} /> : <DiffFile size={25} />}
        <strong>{t(files.length ? "activity.allSeen" : current.running ? "companion.empty" : "activity.empty")}</strong>
        {!files.length && current.running && <p>{t("companion.tip")}</p>}
      </div>}
      render={(file, _, style) => {
        const checked = reviewed(seen, file);
        const { path, kind } = file;
        const title = t(`activity.${kind}`) + " · " + relativePath(root, path);
        return <div key={path} className={"row sc-file" + (checked ? " seen" : "")} style={style}>
          <button type="button" className="sc-diff" title={title}
            onClick={() => void inspect(path, true).catch(report)}>
            <FileIcon name={path} />
            <span className="sc-file-name"><strong className={`mark-${kind}`}>{baseName(path)}</strong>
              <small><bdi dir="ltr">{relativePath(root, folderOf(path)) || "."}</bdi></small>
            </span>
            <span className="sc-count"><span>+{file.added}</span><span>−{file.removed}</span></span>
          </button>
          <IconButton icon={checked ? CircleCheck : Circle} active={checked}
            label={t(checked ? "activity.unseen" : "activity.seen")} onClick={() => markReviewed(file)} />
        </div>;
      }} />
    {!!current.skipped && <div className="sc-warning" title={t("activity.limits")}>
      {t("activity.skipped", { count: current.skipped })}
    </div>}
  </>;
}

export default function Companion() {
  const t = useT();
  const { mode, busy, pin } = useCompanion();
  const project = useStore(s => s.project);
  const dialog = useStore(s => s.dialog);
  const current = useActivity(s => s.current);
  const pending = useActivity(s => s.pending);
  const [browse, showFiles] = useState(false);
  const [stack, change] = useState([project?.root ?? ""]);
  const [filter, select] = useState(false);
  const original = useRef({ id: project?.id, session: current?.session });
  const valid = !!project && original.current.id === project.id && current && original.current.session === current.session;
  const side = mode === "side";
  const local = mode === "local";
  const compact = local || side;
  useLayoutEffect(() => {
    if (busy) return;
    if (!valid) void layout("normal");
    else if ((compact && dialog) || (local && !current?.running)) void layout("wide");
  }, [busy, valid, dialog, compact, local, current?.running]);
  useLayoutEffect(() => {
    if (!compact || !valid) return;
    const root = document.documentElement;
    root.dataset.companion = mode;
    document.querySelector<HTMLButtonElement>(".sc-expand")?.focus({ preventScroll: true });
    return () => { delete root.dataset.companion; };
  }, [valid, compact, mode]);
  if (!project || !current || !valid || !compact) return null;
  return <aside className="companion" aria-label={t("companion.launch")}>
    <header data-tauri-drag-region>
      {local ? <>
        <button type="button" className="sc-apps" disabled={busy} onClick={() => void layout("wide")}>
          <ArrowLeft size={15} />{t("local.back")}
        </button>
        <strong data-tauri-drag-region><Window size={15} />{t("local.native")}</strong>
        <span data-tauri-drag-region>{t("local.hint")}</span>
      </> : <>
        <Apps key={current.session} session={current.session} />
        <IconButton icon={pin ? Pin : PinOff} active={pin} disabled={busy}
          label={t(pin ? "companion.unpin" : "companion.pin")} onClick={() => void togglePin()} />
      </>}
      <IconButton icon={Window} disabled={busy} label={t("companion.restore")} onClick={() => void layout("normal")} />
    </header>
    {/* Cancel before the first asynchronous window resize on the way out. */}
    {local && !busy && current.running && <LocalApp project={project.id} session={current.session} />}
    <div className="sc-panel">
      <div className="sc-project">
        <strong title={project.root}>{project.name}</strong>
        <span className={current.running ? "live" : ""} title={t("activity.scope")} role="status">
          {t(current.running ? "companion.watch" : "companion.stopped")}
        </span>
      </div>
      <div className="sc-root" title={project.root}><bdi dir="ltr">{project.root}</bdi></div>
      <nav>
        <button type="button" aria-pressed={!browse} onClick={() => showFiles(false)}>
          <DiffFile />{t("companion.changes")}<span>{current.files.length}</span>
        </button>
        <button type="button" aria-pressed={browse} onClick={() => showFiles(true)}>
          <Folder />{t("companion.files")}
        </button>
      </nav>
      {browse ? <Browse root={project.root} revision={current.revision} stack={stack} change={change} />
        : <Edits current={current} root={project.root} filter={filter} select={select} />}
      <footer>
        {current.running && <button type="button" disabled={busy || pending} className="sc-stop"
          onClick={() => void stopActivity().then(() => {
            if (!useActivity.getState().current?.running) void layout("normal");
          })}>
          <Stop size={13} />{t("companion.stop")}
        </button>}
        <button type="button" className="sc-expand" disabled={busy} onClick={() => void layout("wide")}>
          <Maximize size={14} />{t("companion.full")}
        </button>
      </footer>
    </div>
  </aside>;
}
