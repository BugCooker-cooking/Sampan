// A review beside the code. The terminal remains usable underneath both.
import { useState } from "react";
import {
  markReviewed, reviewNext, setFollowing, shareable, shareLocation, showLocation, startActivity, stopActivity, useActivity, useAgentPrograms,
} from "../activity";
import { type DesktopApp, chooseDesktop, chooseProjects, connectDesktop, desktopClients, layout, useCompanion, useCustomApp, windowsDesktop } from "../companion";
import { terminalCompanion } from "../consoles";
import { PanelRight, Plus, Prompt, SplitRight, Window } from "../icons";
import { build } from "../running";
import { showReviewImpact } from "../hierarchy";
import { call } from "../host/api";
import { reviewed } from "../activityModel";
import type { Activity } from "../bindings/Activity";
import type { ActivityFile } from "../bindings/ActivityFile";
import type { ActivityKind } from "../bindings/ActivityKind";
import { baseName, folderOf, relativePath } from "../host/platform";
import { t, useT } from "../i18n";
import {
  ArrowUpRight, Check, ChevronRight, Circle, CircleCheck, CircleDot, Console, DiffFile, EditFile, Eye, EyeOff, Filter, History,
  Copy, Hammer, type Icon, Info, Locate, Relations, Send, Sparkles, Spinner, Stop, Trash, X,
} from "../icons";
import { get, projectId, report, set, toast, useStore } from "../state";
import { Empty, FileIcon, IconButton, Rows } from "./common";
import { Hide } from "./Hide";
import { Segments } from "./Modal";
import { PanelHeader } from "./PanelHeader";
import { ReviewAll } from "./ReviewActions";
import { AgentLine } from "../waiting/AgentCard";
import { Harmless } from "../waiting/Harmless";
import "./Activity.css";

const starts: [ActivityKind, Icon, string][] = [["codex", Sparkles, "ic-blue"], ["claude", Sparkles, "ic-orange"], ["shell", Prompt, "ic-grey"], ["watch", Eye, "ic-teal"]];

async function accompany(app?: DesktopApp) {
  const project = projectId();
  const roots = app ? await chooseProjects() : [];
  if (!roots || !project || projectId() !== project) return;
  if (!useActivity.getState().current) await startActivity("watch");
  const state = useActivity.getState().current;
  if (!project || projectId() !== project || state?.kind !== "watch" || !state.running) return;
  const previous = useActivity.getState().following;
  setFollowing(false);
  const opened = app ? await connectDesktop(app, state.session, roots) : await layout("side");
  if (!opened && previous && useActivity.getState().current?.session === state.session) setFollowing(true);
}

async function pickAndConnect() {
  if (await chooseDesktop()) await accompany("custom");
}

function Launcher() {
  const t = useT();
  const pending = useActivity((s) => s.pending);
  const projectEdits = useActivity((s) => s.projectEdits);
  const loading = useStore((s) => s.project?.loading);
  const programs = useAgentPrograms();
  const pins = useStore(s => s.settings.agents.programs);
  const custom = useCustomApp();
  const settings = () => set({ dialog: { kind: "settings", section: "plugins" } });
  if (pending || loading) return <Empty icon={Spinner} spin>{t(pending ? "activity.starting" : "status.loading")}</Empty>;
  return (
    <div className="activity-launch">
      <p>{t("activity.intro")}</p>
      {desktopClients.map(app => <button key={app} type="button" className="sc-local-launch" onClick={() => void accompany(app).catch(report)}>
        <Window size={18} className="tone-accent" />
        <span>{t("local.launch", { app })}<small>{t("local.guide")}</small></span>
        <ChevronRight />
      </button>)}
      {custom && <button type="button" className="sc-local-launch" onClick={() => void accompany("custom").catch(report)}>
        <Window size={18} /><span>{t("local.launch", { app: custom })}<small>{t("local.custom")}</small></span><ChevronRight />
      </button>}
      {windowsDesktop && <button type="button" className="sc-choose" onClick={() => void pickAndConnect().catch(report)}>
        <Plus /><span>{t(custom ? "local.replace" : "local.choose")}</span><ChevronRight />
      </button>}
      <Segments label={t("activity.permissions")} value={projectEdits ? "edit" : "inherit"}
        choices={[["edit", t("activity.editProject")], ["inherit", t("activity.inherit")]]}
        onChange={(mode) => useActivity.setState({ projectEdits: mode === "edit" })} />
      {starts.map(([kind, Icon, tone]) => {
        const path = kind === "codex" || kind === "claude" ? programs?.[kind] : undefined;
        const source = kind === "codex" || kind === "claude" ? t(pins[kind] ? "activity.pinned" : "activity.path") : "";
        const hint = projectEdits && (kind === "codex" || kind === "claude") ? t(`activity.edit.${kind}`) : t(`activity.hint.${kind}`);
        return <button key={kind} type="button" data-launch={kind} title={path ? `${source} · ${path}` : undefined}
          onClick={() => path === null ? settings() : void startActivity(kind)}>
          <Icon className={tone} />
          <span>{t(`activity.${kind}`)}<small>{path === null ? t("activity.chooseProgram") : hint}</small>{path && <small className="program-source">{source}</small>}</span>
          <ChevronRight />
        </button>;
      })}
      <button type="button" onClick={() => void terminalCompanion().catch(report)}>
        <SplitRight className="ic-purple" />
        <span>{t("companion.terminal")}<small>{t("companion.terminalHelp")}</small></span>
        <ChevronRight />
      </button>
      <button type="button" className="sc-launch" onClick={() => void accompany().catch(report)}>
        <PanelRight size={18} className="tone-accent" />
        <span>{t("companion.launch")}<small>{t("companion.guide")}</small></span>
        <ChevronRight />
      </button>
      <p>{t("activity.privacy")} <button type="button" className="link" onClick={settings}>{t("activity.programs")}</button></p>
    </div>
  );
}

function Agent({ state }: { state: Activity }) {
  const t = useT();
  const { terminal, location, progress, shared } = state;
  const available = useStore((s) => s.terminals.some((x) => x.id === terminal));
  const [expanded, expand] = useState(false);
  const latest = progress[0];
  const hasLocation = useStore((s) => !s.tool && shareable(s.tabs.find((x) => x.id === s.active), s.project?.root));
  const root = useStore((s) => s.project?.root ?? "");
  return (
    <div className="activity-agent">
      <div className="activity-source">
        <strong>{t(`activity.${state.kind}`)}</strong>
        {terminal !== null && state.running && <IconButton icon={Info} label={t("activity.prompt")} onClick={() =>
          set({ dialog: { kind: "text", title: t("activity.promptTitle"), text: t("activity.promptText") } })
        } />}
        <span className={state.running ? "live" : ""} title={t("activity.scope")}>
          {state.running ? <CircleDot size={13} /> : <CircleCheck size={13} />}
          {t(state.running ? state.connected ? "activity.connected" : "activity.running" : "activity.ended")}
        </span>
        {available && <IconButton icon={Console} label={t("activity.showTerminal")} onClick={() => set({ activeTerminal: terminal, bottom: "terminal", focused: "terminal" })} />}
      </div>
      {latest && <div className="activity-progress" aria-live="polite">
        <div>
          <span>{latest.message}</span>
          {latest.total !== null && <small>{latest.step} / {latest.total}</small>}
          {progress.length > 1 && <IconButton icon={History} active={expanded} label={t("activity.steps")} onClick={() => expand(!expanded)} />}
        </div>
        {latest.total !== null && <progress aria-label={t("activity.steps")} value={latest.step ?? 0} max={latest.total} />}
        {expanded && progress.length > 1 && <ol>{progress.slice(1).map((item, i) => (
          <li key={i}>{item.total !== null && <small>{item.step} / {item.total} </small>}{item.message}</li>
        ))}</ol>}
      </div>}
      {location && <button type="button" className="activity-location" title={location.path} onClick={() => void showLocation(location).catch(report)}>
        <Locate /><span>{baseName(location.path)}:{location.line}:{location.column}</span><ArrowUpRight size={13} />
      </button>}
      {terminal !== null && state.running && <div className="activity-share">
        {shared && <div className="activity-shared">
          <Check size={13} /><span title={relativePath(root, shared.path)}>{t("activity.shared", { name: baseName(shared.path), range: shared.startLine === shared.endLine ? String(shared.startLine) : `${shared.startLine}–${shared.endLine}` })}</span>
          <IconButton icon={X} label={t("activity.unshare")} onClick={() => void shareLocation(true).catch(report)} />
        </div>}
        <button type="button" className="link" disabled={!hasLocation} title={t("activity.shareHint")} onClick={() => void shareLocation().catch(report)}>
          <Send size={13} />{t("activity.share")}
        </button>
      </div>}
    </div>
  );
}

function Counts({ added, removed }: { added: number; removed: number }) {
  return <span className="activity-counts"><span>+{added}</span><span>−{removed}</span></span>;
}

function WriteHelp({ kind, root }: { kind: ActivityKind; root: string }) {
  const t = useT();
  return (
    <details className="activity-write-help">
      <summary className="link">{t("activity.writeHelp")}</summary>
      <p>{t("activity.writeRoot")}</p>
      <code>{root}</code>
      <p>{t(kind === "codex" || kind === "claude" ? "activity.writePreset" : "activity.writeExternal")}</p>
      <p>{t("activity.writeAccess")}</p>
    </details>
  );
}

async function previewFailures() {
  const { failureDraft } = await import("../editor/diagnostics");
  const project = projectId();
  const run = get().runs.filter((r) => r.tests && r.state === "exited").at(-1);
  const tree = run && await call("tests.tree", { project, run: run.id });
  if (project !== projectId()) return;
  const draft = failureDraft(get().project?.root ?? "", get().problems, tree?.nodes ?? []);
  if (draft) set({ dialog: { kind: "failures", text: draft } });
  else toast(t("review.noDiagnostics"));
}

function Files({ state }: { state: Activity }) {
  const t = useT();
  const [unseen, filter] = useState(false);
  const building = useStore((s) => s.building);
  const hasReport = useStore((s) => s.problems.some((p) => p.severity === "error") || s.runs.some((r) => r.tests && r.state === "exited"));
  const active = useStore((s) => s.tabs.find((x) => x.id === s.active)?.path);
  const root = useStore((s) => s.project?.root ?? "");
  const seen = useActivity((s) => s.seen);
  const { files } = state;
  const todo = files.filter((file) => !reviewed(seen, file));
  const list = unseen ? todo : files;
  const sum = (key: "added" | "removed") => files.reduce((n, file) => n + file[key], 0);
  return (
    <>
      <div className="activity-summary" title={t("activity.scope")}>
        <strong>{t("activity.files", { count: files.length })}</strong>
        {files.length > 0 && <Counts added={sum("added")} removed={sum("removed")} />}
        <div className="tools">
          {files.length > 0 && <IconButton icon={Hammer} label={t("actions.build")} disabled={building} onClick={() => void build().catch(report)} />}
          {files.some((f) => f.path.endsWith(".java") && f.kind !== "deleted") && <IconButton icon={Relations} label={t("review.analyze")} onClick={() => void showReviewImpact().catch(report)} />}
          {hasReport && <IconButton icon={Copy} label={t("review.diagnostics")} onClick={() => void previewFailures().catch(report)} />}
          <IconButton icon={Filter} active={unseen} label={t("activity.onlyUnseen", { count: todo.length })} onClick={() => filter(!unseen)} />
        </div>
      </div>
      {files.length > 0 && <ReviewAll state={state} />}
      <Rows<ActivityFile> items={list} className="activity-files" height={48}
        selected={list.findIndex((file) => file.path === active)}
        empty={<Empty icon={files.length ? CircleCheck : DiffFile}>{t(files.length ? "activity.allSeen" : state.running ? "activity.waiting" : "activity.empty")}</Empty>}
        render={(file, _, style) => {
          const { path, kind } = file;
          const checked = reviewed(seen, file);
          const name = baseName(path);
          return (
            <div key={path} className={`row activity-file ${active === path ? "selected" : ""} ${checked ? "seen" : ""}`} style={style}>
              <button type="button" className="activity-review" title={`${t(`activity.${kind}`)} · ${relativePath(root, path)}`}
                onClick={() => void reviewNext(path, 0).catch(report)}>
                <FileIcon name={path} kind={path.endsWith(".java") ? "class" : null} />
                <span className="activity-filename">
                  <span className={`mark-${kind}`}>{name}</span>
                  <small>{relativePath(root, folderOf(path)) || "."}</small>
                </span>
                <Counts added={file.added} removed={file.removed} />
              </button>
              {kind !== "deleted" && <IconButton icon={EditFile} label={t("git.openFile")} onClick={() => void showLocation(file).catch(report)} />}
              <IconButton icon={checked ? CircleCheck : Circle} active={checked} label={t(checked ? "activity.unseen" : "activity.seen")} onClick={() => markReviewed(file)} />
            </div>
          );
        }}
      />
      <WriteHelp kind={state.kind} root={root} />
      {state.skipped > 0 && <p className="activity-skipped" title={t("activity.limits")}>{t("activity.skipped", { count: state.skipped })}</p>}
    </>
  );
}

export default function ChangeTracker() {
  const t = useT();
  const { current, pending, following } = useActivity();
  const custom = useCustomApp();
  const { mode, busy } = useCompanion();
  return (
    <section className="panel activity">
      <PanelHeader title={t("tools.activity")}>
        {current?.running && <>
          <IconButton icon={following ? Eye : EyeOff} label={t(following ? "activity.pause" : "activity.follow")} active={following} onClick={() => setFollowing(!following)} />
          <IconButton icon={Stop} label={t("activity.stop")} disabled={pending} onClick={() => void stopActivity()} />
        </>}
        {current && !current.running && <IconButton icon={Trash} label={t("activity.clear")} disabled={pending} onClick={() => void stopActivity(true)} />}
        <Hide side="right" />
      </PanelHeader>
      {!current ? <Launcher /> : <>
        {current.running && current.terminal !== null && <Harmless><AgentLine terminal={current.terminal} /></Harmless>}
        <Agent key={current.session} state={current} />
        {current.kind === "watch" && current.running && mode === "normal" && <div className="sc-modes">
          {desktopClients.map(app => <button type="button" key={app} className="sc-dock" disabled={busy || pending}
            onClick={() => void accompany(app).catch(report)}><Window />{app}</button>)}
          {custom && <button type="button" className="sc-dock" disabled={busy || pending} onClick={() => void accompany("custom").catch(report)}><Window /><span>{custom}</span></button>}
          {windowsDesktop && <button type="button" className="sc-dock" disabled={busy || pending} onClick={() => void pickAndConnect().catch(report)}><Plus />{t(custom ? "local.replace" : "local.choose")}</button>}
          <button type="button" className="sc-dock" disabled={busy || pending}
            onClick={() => void accompany().catch(report)}><PanelRight />{t("companion.compact")}</button>
        </div>}
        {current.running && !following && <button type="button" className="activity-resume" onClick={() => setFollowing(true)}><EyeOff size={14} />{t("activity.paused")}<span>{t("activity.resume")}</span></button>}
        <Files key={`files-${current.session}`} state={current} />
        {!current.running && <div className="activity-restart"><button type="button" className="button small" disabled={pending} onClick={() => void stopActivity(true)}>{t("activity.new")}</button></div>}
      </>}
    </section>
  );
}
