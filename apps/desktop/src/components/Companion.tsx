import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { markReviewed, reviewNext, setFollowing, startActivity, stopActivity, useActivity } from "../activity";
import { reviewed } from "../activityModel";
import type { RunTarget } from "../bindings/RunTarget";
import type { Activity } from "../bindings/Activity";
import type { ChatPhase } from "../bindings/ChatPhase";
import type { DirEntry } from "../bindings/DirEntry";
import { chooseDesktop, compactMode, connectDesktop, desktopClients, layout, projectTabName, togglePin, useCompanion, useCompanionProjects, useCustomApp, windowsDesktop } from "../companion";
import { focusTerminal } from "../consoles";
import { Bottom, Terminals } from "./Bottom";
import { RunWidget } from "./RunWidget";
import { open } from "../editor/documents";
import { call, inDesktopApp, type CompanionTab } from "../host/api";
import { baseName, folderOf, isMac, relativePath } from "../host/platform";
import { t, useT } from "../i18n";
import { pair, requests } from "../localChat";
import {
  ArrowLeft, ArrowUpRight, ChevronDown, ChevronRight, Circle, CircleCheck, DiffFile, Filter, Folder, Maximize, Pin, PinOff,
  Refresh, Spinner, Stop, Window, TerminalTool, RunTool, X,
} from "../icons";
import { projectId, report, set, toast, useStore } from "../state";
import { enabled } from "../tools";
import { Empty, FileIcon, IconButton, Menu, Monogram, Rows, useTabScroll } from "./common";
import "./Companion.css";

async function inspect(path: string, tab?: CompanionTab, revision?: number) {
  if (tab) return call("companion.show", { ...tab, destination: revision === undefined ? { kind: "file", path } : { kind: "diff", path, revision } });
  const id = projectId();
  const session = useActivity.getState().current?.session;
  const destination = useCompanion.getState().mode === "terminal" ? "normal" : "wide";
  if (!await layout(destination) || id !== projectId() || session !== useActivity.getState().current?.session) return;
  if (revision !== undefined) await reviewNext(path, 0);
  else await open({ path, libraryType: null });
}

function Apps({ session }: { session: number }) {
  const t = useT();
  const custom = useCustomApp();
  const [apps, show] = useState<string[]>([]);
  const [at, place] = useState<{ x: number; y: number }>();
  const [opening, sending] = useState(false);
  const project = projectId();
  useEffect(() => {
    if (!inDesktopApp) return;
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
      if (app === "choose") {
        if (await chooseDesktop() && useActivity.getState().current?.session === session) await connectDesktop("custom", session);
        return;
      }
      if (app === "custom" && custom) { await connectDesktop("custom", session); return; }
      const client = desktopClients.find(name => name === app);
      if (client) { await connectDesktop(client, session); return; }
      if (!await call("activity.openDesktop", { project, session, app })) toast(t("companion.unavailable", { app }), true);
    } catch (error) {
      report(error);
    } finally {
      sending(false);
    }
  }
  if (!apps.length && !windowsDesktop) return <strong data-tauri-drag-region>{t("companion.preview")}</strong>;
  return <>
    <button type="button" className="sc-apps" title={t("companion.switchHint")} aria-haspopup="menu" aria-expanded={!!at}
      disabled={opening} onClick={event => {
        const rect = event.currentTarget.getBoundingClientRect();
        place({ x: rect.left, y: rect.bottom + 4 });
      }}>
      {t("companion.switch")}<ChevronDown size={13} />
    </button>
    {at && <Menu x={at.x} y={at.y} onClose={() => place(undefined)} initialFocus="first"
      items={[
        ...apps.map(app => ({ label: app, icon: desktopClients.some(name => name === app) ? <Window /> : <ArrowUpRight />, run: () => void launch(app) })),
        ...(custom ? [{ label: custom, icon: <Window />, run: () => void launch("custom") }] : []),
        ...(windowsDesktop ? [{ label: t(custom ? "local.replace" : "local.choose"), icon: <Window />, run: () => void launch("choose") }] : []),
      ]} />}
  </>;
}

function LocalApp({ project, session }: { project: number; session: number }) {
  const label = useT();
  const app = useCompanion(s => s.app);
  const custom = useCustomApp();
  const name = app === "custom" ? custom ?? label("local.custom") : app;
  const overlay = useStore(s => !!s.dialog);
  const [phase, show] = useState<ChatPhase>("starting");
  const link = useRef<ReturnType<typeof pair> | null>(null);
  useLayoutEffect(() => {
    const active = pair({
      send: requests(project, session, app),
      listen: async focus => {
        if (!isMac || useCompanion.getState().group) return () => {};
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        return getCurrentWindow().onFocusChanged(event => focus(event.payload));
      },
      show,
      expand: () => { if (useCompanion.getState().mode === "local") void layout("wide"); },
      failedRestore: () => toast(t("local.restoreFailed"), true),
    });
    link.current = active;
    if (!isMac) window.addEventListener("resize", active.resize);
    const frame = requestAnimationFrame(() => void active.start());
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", active.resize);
      link.current = null;
      active.close();
    };
  }, [project, session, app]);
  // Dialogs only affect stacking. Never tear down and reattach the client.
  useLayoutEffect(() => link.current?.overlay(overlay), [overlay, project, session, app]);
  const loading = phase === "starting" || phase === "detached" || phase === "moved";
  return <div className="sc-client" data-phase={phase} role="status">
    {loading ? <Spinner className="spin" size={24} /> : <Window size={32} />}
    <strong>{name}</strong>
    <p>{label(phase === "permission" && !isMac ? "local.windowsPermission" : `local.${phase}`, { app: name })}</p>
    {!loading && phase !== "linked" && <div className="sc-client-actions">
      {phase === "permission" && isMac && <button type="button" className="button primary" onClick={() => void link.current?.authorize()}>
        {label("local.authorize")}
      </button>}
      <button type="button" className={phase === "permission" && isMac ? "button" : "button primary"}
        onClick={() => void link.current?.start()}><Refresh size={14} />{label("local.retry")}</button>
      <button type="button" className="button" onClick={() => void layout("side")}>{label("local.side")}</button>
    </div>}
  </div>;
}

function Browse({ root, revision, stack, change, tab }: {
  tab?: CompanionTab;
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
      const result = tab ? call("companion.list", { ...tab, path: current }) : call("fs.list", { project: id, path: current });
      void result.then(items => {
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
        onClick={() => entry.isDir ? change([...stack, entry.path]) : void inspect(entry.path, tab).catch(report)}>
        {entry.isDir ? <Folder /> : <FileIcon name={entry.name} kind={entry.kind} />}
        <span className="name" dir="auto">{entry.name}</span>
        {entry.isDir && <ChevronRight size={13} />}
      </button>} />
  </>;
}

function Edits({ current, root, filter, select, tab, terminal }: {
  tab?: CompanionTab; terminal: boolean;
  current: Pick<Activity, "files" | "running" | "skipped">; root: string; filter: boolean; select: (value: boolean) => void;
}) {
  const t = useT();
  const seen = useActivity(s => s.seen);
  const { files } = current;
  const isSeen = (file: Activity["files"][number]) => tab ? !!file.reviewed : reviewed(seen, file);
  const todo = files.filter(file => !isSeen(file));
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
        {!files.length && current.running && <p>{t(terminal ? "activity.scope" : "companion.tip")}</p>}
      </div>}
      render={(file, _, style) => {
        const checked = isSeen(file);
        const { path, kind } = file;
        const title = t(`activity.${kind}`) + " · " + relativePath(root, path);
        return <div key={path} className={"row sc-file" + (checked ? " seen" : "")} style={style}>
          <button type="button" className="sc-diff" title={title}
            onClick={() => void inspect(path, tab, file.revision).catch(report)}>
            <FileIcon name={path} kind={path.endsWith(".java") ? "class" : null} />
            <span className="sc-file-name"><strong className={`mark-${kind}`}>{baseName(path)}</strong>
              <small><bdi dir="ltr">{relativePath(root, folderOf(path)) || "."}</bdi></small>
            </span>
            <span className="sc-count"><span>+{file.added}</span><span>−{file.removed}</span></span>
          </button>
          <IconButton icon={checked ? CircleCheck : Circle} active={checked}
            label={t(checked ? "activity.unseen" : "activity.seen")} onClick={() => {
              if (tab) void call("companion.reviewed", { ...tab, path, revision: file.revision, reviewed: !checked }).catch(report);
              else markReviewed(file);
            }} />
        </div>;
      }} />
    {!!current.skipped && <div className="sc-warning" title={t("activity.limits")}>
      {t("activity.skipped", { count: current.skipped })}
    </div>}
  </>;
}

function MiniTools({ terminal }: { terminal: boolean }) {
  const t = useT();
  const bottom = useStore(s => s.bottom);
  const project = projectId();
  const version = useStore(s => s.filesVersion);
  const [targets, update] = useState<RunTarget[]>([]);
  useEffect(() => {
    let live = true;
    void call("run.targets", { project }).then(items => { if (live) update(items); })
      .catch(error => { if (live) report(error); });
    return () => { live = false; };
  }, [project, version]);
  return <>
    <div className="sc-tools">
      <RunWidget projectTargets={targets} />
      <IconButton icon={RunTool} label={t("panel.run")} active={bottom === "run"}
        onClick={() => set({ bottom: bottom === "run" ? null : "run" })} />
      {!terminal && <IconButton icon={TerminalTool} label={t("panel.terminal")} active={bottom === "terminal"}
        onClick={() => void focusTerminal("button").catch(report)} />}
    </div>
    {((!terminal && bottom === "terminal") || bottom === "run") && <div className="sc-console"><Bottom /></div>}
  </>;
}

type ProjectTab = { id: number; name: string; root: string; unread: number };
function ProjectTabs({ projects, active, switchTo }: {
  projects: ProjectTab[]; active: number; switchTo: (id: number) => void;
}) {
  const t = useT();
  const box = useTabScroll(active, projects.length);
  return <div className="sc-tabs" ref={box} role="tablist" aria-label={t("companion.projects")}>
    {projects.map(({ id, name, root, unread }, i) => {
      return <button type="button" key={id} className={id === active ? "active" : ""} role="tab"
        title={root} aria-selected={id === active} tabIndex={id === active ? 0 : -1} onClick={() => switchTo(id)}
        onKeyDown={e => {
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          const next = (i + (e.key === "ArrowLeft" ? -1 : 1) + projects.length) % projects.length;
          switchTo(projects[next]!.id);
          box.current?.querySelectorAll("button")[next]?.focus();
        }}>
        <Monogram name={name} small />
        <bdi>{projectTabName({ name, root }, projects)}</bdi>
        {unread > 0 && <small title={t("companion.toReview", { count: unread })}>{unread}</small>}
      </button>;
    })}
  </div>;
}

function OwnerTools({ tab, name }: { tab: CompanionTab; name: string }) {
  const t = useT();
  const show = (kind: "run" | "terminal" | "ide") => void call("companion.show", { ...tab, destination: { kind } }).catch(report);
  return <>
    <div className="sc-tools sc-owner" title={t("companion.owner", { name })}>
      <button type="button" onClick={() => show("run")}><RunTool />{t("panel.run")}<ArrowUpRight size={13} /></button>
      <button type="button" onClick={() => show("terminal")}><TerminalTool />{t("panel.terminal")}<ArrowUpRight size={13} /></button>
    </div>
    <footer>
      <button type="button" className="sc-expand" title={t("companion.owner", { name })} onClick={() => show("ide")}>
        <ArrowUpRight size={14} />{t("companion.full")}
      </button>
    </footer>
  </>;
}

function StartTracking() {
  const t = useT();
  const pending = useActivity(s => s.pending);
  const canTrack = enabled("activity");
  return <div className="sc-empty">
    <DiffFile size={25} />
    <strong>{t("companion.noWatch")}</strong>
    <p>{t(canTrack ? "companion.terminalTip" : "companion.disabled")}</p>
    {canTrack && <button type="button" className="button" disabled={pending} onClick={() => {
      void startActivity("watch").then(() => {
        if (useActivity.getState().current?.kind === "watch") setFollowing(false);
      });
    }}>{t("activity.watch")}</button>}
  </div>;
}

type PanelState = { browse: boolean; filter: boolean; stack: string[] };

export default function Companion() {
  const t = useT();
  const { mode, busy, pin, app, group } = useCompanion();
  const custom = useCustomApp();
  const primary = useStore(s => s.project);
  const hasTerminal = useStore(s => s.terminals.length > 0);
  const filesVersion = useStore(s => s.filesVersion);
  const watch = useActivity(s => s.current);
  const pending = useActivity(s => s.pending);
  const seen = useActivity(s => s.seen);
  const members = useCompanionProjects(group);
  const [selected, switchTo] = useState(primary?.id);
  const [panels, savePanels] = useState<Record<number, PanelState>>({});
  const original = useRef({ id: primary?.id, session: watch?.session });
  const terminal = mode === "terminal";
  const local = mode === "local";
  const compact = compactMode(mode);
  const valid = !!primary && original.current.id === primary.id && (terminal ? hasTerminal : !!watch && original.current.session === watch.session);
  useLayoutEffect(() => {
    if (busy) return;
    if (!valid) void layout("normal");
    else if (local && !watch?.running) void layout("wide");
  }, [busy, valid, local, watch?.running]);
  useLayoutEffect(() => {
    if (!compact || !valid) return;
    const root = document.documentElement;
    root.dataset.companion = mode;
    if (!terminal) document.querySelector<HTMLButtonElement>(".sc-expand")?.focus({ preventScroll: true });
    return () => { delete root.dataset.companion; };
  }, [valid, compact, mode, terminal]);
  if (!primary || !valid || !compact) return null;
  const member = local && group ? members.find(p => p.id === selected) : undefined;
  const tab = member && group ? { ...group, target: member.id } : undefined;
  const project = member ?? primary;
  const current = member ? { ...member, running: true, files: member.files ?? [] } : watch;
  const panel = panels[project.id] ?? { browse: !current, stack: [project.root], filter: false };
  const patch = (values: Partial<PanelState>) => savePanels(prev => ({ ...prev, [project.id]: { ...panel, ...values } }));
  const title = terminal ? t("companion.terminal") : app === "custom" ? custom ?? t("local.custom") : app;
  return <aside className="companion" data-mirrored={tab ? "true" : undefined} aria-label={t(terminal ? "companion.terminal" : "companion.launch")}>
    <header data-tauri-drag-region>
      {local || terminal ? <>
        <button type="button" className="sc-apps" disabled={busy} onClick={() => void layout(terminal ? "normal" : "wide")}>
          <ArrowLeft size={15} />{t("local.back")}
        </button>
        <strong data-tauri-drag-region>{terminal ? <TerminalTool size={15} /> : <Window size={15} />}<b data-tauri-drag-region>{title}</b></strong>
        {local && members.length > 0 && watch ? <ProjectTabs active={project.id} switchTo={switchTo} projects={[
          { ...primary, unread: watch.files.filter(file => !reviewed(seen, file)).length },
          ...members.map(p => ({ ...p, unread: p.files?.filter(file => !file.reviewed).length ?? 0 })),
        ]} /> : <span data-tauri-drag-region>{terminal ? primary.name : t("local.hint")}</span>}
      </> : watch && <>
        <Apps key={watch.session} session={watch.session} />
        <IconButton icon={pin ? Pin : PinOff} active={pin} disabled={busy}
          label={t(pin ? "companion.unpin" : "companion.pin")} onClick={() => void togglePin()} />
      </>}
      {!terminal && <IconButton icon={local ? X : Window} disabled={busy} label={t(local ? "companion.close" : "companion.restore")} onClick={() => void layout("normal")} />}
    </header>
    {/* The native client belongs to the initial watch, never to the selected tab. */}
    {local && !busy && watch?.running && <LocalApp project={primary.id} session={watch.session} />}
    {terminal && <div className="sc-terminal" data-part="terminal"><Terminals expanded /></div>}
    <div className="sc-panel" key={project.id}>
      <div className="sc-project">
        <Monogram name={project.name} small />
        <strong title={project.root}>{project.name}</strong>
        {current && <span className={current.running ? "live" : ""} title={t("activity.scope")} role="status">
          {t(current.running ? "companion.watch" : "companion.stopped")}
        </span>}
      </div>
      <div className="sc-root" title={project.root}><bdi dir="ltr">{project.root}</bdi></div>
      <nav>
        <button type="button" aria-pressed={!panel.browse} onClick={() => patch({ browse: false })}>
          <DiffFile />{t("companion.changes")}<span>{current?.files.length ?? 0}</span>
        </button>
        <button type="button" aria-pressed={panel.browse} onClick={() => patch({ browse: true })}>
          <Folder />{t("companion.files")}
        </button>
      </nav>
      {panel.browse ? <Browse root={project.root} tab={tab} revision={member?.revision ?? filesVersion} stack={panel.stack} change={stack => patch({ stack })} />
        : current ? <Edits current={current} tab={tab} terminal={terminal} root={project.root} filter={panel.filter} select={filter => patch({ filter })} />
        : <StartTracking />}
      {tab ? <OwnerTools tab={tab} name={project.name} /> : <>
        <MiniTools terminal={terminal} />
        <footer>
          {watch?.running && watch.kind === "watch" && <button type="button" disabled={busy || pending} className="sc-stop"
            onClick={() => void stopActivity().then(() => {
              if (!terminal && !useActivity.getState().current?.running) void layout("normal");
            })}>
            <Stop size={13} />{t("companion.stop")}
          </button>}
          <button type="button" className="sc-expand" disabled={busy} onClick={() => void layout(terminal ? "normal" : "wide")}>
            <Maximize size={14} />{t("companion.full")}
          </button>
        </footer>
      </>}
    </div>
  </aside>;
}
