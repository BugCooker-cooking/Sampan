// The bars around the editor: title, tool strip and status.

import { useEffect, useState } from "react";
import {
  Bug, ChevronDown, CircleAlert, Coffee, FolderTree, GitBranch, GitCommitHorizontal, ListTree, LoaderCircle, type LucideIcon, Package, Play, Search, SquareTerminal, TextSearch, TriangleAlert, X,
} from "lucide-react";
import { shortcut, showTerminal, toggleBottom } from "../actions";
import type { ProjectStatus } from "../bindings/ProjectStatus";
import { useDebug } from "../debugging";
import { convert } from "../editor/documents";
import { cancelWork, showConsole, useGit } from "../git";
import { call } from "../host/api";
import { type Key, useT } from "../i18n";
import { type MenuItem, report, set, type Tab, useStore } from "../state";
import { closeProject } from "../sync";
import { chooseProject } from "./Welcome";
import { BranchWidget } from "./Branches";
import { Logo, Menu } from "./common";
import { RunWidget } from "./RunWidget";

export function TitleBar() {
  const t = useT();
  const project = useStore((s) => s.project);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  return (
    <header className="title-bar" data-tauri-drag-region>
      <button
        type="button" className="chooser"
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom + 4 });
        }}
      >
        <Logo size={18} /> <strong>{project?.name}</strong> <ChevronDown size={13} />
      </button>
      <BranchWidget />
      <button type="button" className="search-box" onClick={() => set({ dialog: { kind: "search", scope: "all" } })}>
        <Search size={14} /> <span>{t("title.search")}</span> <kbd>{shortcut("search")}</kbd>
      </button>
      <RunWidget />
      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)} items={[
          { label: t("app.open"), run: () => void chooseProject(t("app.choose")).catch(report) },
          { label: t("git.cloneDots"), run: () => set({ dialog: { kind: "clone" } }) },
          { label: t("app.closeProject"), separated: true, run: () => void closeProject().catch(report) },
        ]} />
      )}
    </header>
  );
}

/** The build panel is named after the builds that the project has. */
function buildPanelTitle(t: ReturnType<typeof useT>, project: ProjectStatus | null): string {
  const gradle = project?.gradleModules ?? 0;
  if (gradle === 0) return t("panel.maven");
  return t(gradle === project?.modules ? "panel.gradle" : "panel.build");
}

export function Strip() {
  const t = useT();
  const { left, bottom, maven, problems, runs, project } = useStore();
  const errors = problems.filter((p) => p.severity === "error").length;
  const debugged = runs.filter((r) => r.debug && r.state !== "exited").map((r) => r.id);
  const changes = useGit((s) => s.state?.repositories.reduce((sum, repo) => sum + repo.status.changes.length, 0) ?? 0);
  const isUnfinished = useGit((s) => s.state?.repositories.some((repo) => repo.status.operation !== null) ?? false);
  const hasStopped = useDebug((s) => debugged.some((id) => s.sessions[id]?.state.status.stop));
  const item = (icon: LucideIcon, label: string, id: string, active: boolean, onClick: () => void, mark?: string | number | false, tone = "") => {
    const Icon = icon;
    return (
      <button type="button" className={active ? "active" : ""} title={`${label} ${shortcut(id)}`.trim()} aria-label={label} aria-pressed={active} onClick={onClick}>
        <Icon size={18} strokeWidth={1.7} />
        {mark && <i className={`mark ${typeof mark === "string" ? mark : tone}`}>{typeof mark !== "number" ? "" : mark > 99 ? "99+" : mark}</i>}
      </button>
    );
  };
  return (
    <nav className="strip">
      {item(FolderTree, t("panel.project"), "project", left === "project", () => set({ left: left === "project" ? null : "project" }))}
      {item(GitCommitHorizontal, t("panel.commit"), "commitPanel", left === "commit", () => set({ left: left === "commit" ? null : "commit" }), isUnfinished ? "warn" : changes > 0 && changes, "calm")}
      {item(ListTree, t("panel.structure"), "outline", left === "structure", () => set({ left: left === "structure" ? null : "structure" }))}
      {item(Package, buildPanelTitle(t, project), "maven", maven, () => set({ maven: !maven }), (project?.missing.length ?? 0) > 0 && "warn")}
      <span className="space" />
      {item(Play, t("panel.run"), "runPanel", bottom === "run", toggleBottom("run"), runs.some((r) => !r.debug && r.state !== "exited") && "on")}
      {item(Bug, t("panel.debug"), "debugPanel", bottom === "debug", toggleBottom("debug"), debugged.length > 0 && (hasStopped ? "warn" : "on"))}
      {item(CircleAlert, t("panel.problems"), "problems", bottom === "problems", toggleBottom("problems"), errors > 0 && errors)}
      {item(TextSearch, t("panel.find"), "find", bottom === "find", toggleBottom("find"))}
      {item(SquareTerminal, t("panel.terminal"), "terminal", bottom === "terminal", () => void showTerminal().catch(report))}
      {item(GitBranch, t("panel.git"), "gitPanel", bottom === "git", toggleBottom("git"))}
    </nav>
  );
}

/** What git is doing for the user, as long as it takes. */
function Working() {
  const t = useT();
  // It is over before one could read it.
  const work = useGit((s) => s.works.find((w) => w.kind !== "clone"));
  const [isSlow, setIsSlow] = useState(false);
  useEffect(() => {
    setIsSlow(false);
    if (!work) return;
    const timer = setTimeout(() => setIsSlow(true), 300);
    return () => clearTimeout(timer);
  }, [work?.task]);
  if (!work || !isSlow) return null;
  const known = ["commit", "merge", "rebase", "cherryPick", "revert", "checkout", "fetch", "pull", "push", "pushTag"];
  return (
    <span className="working">
      <LoaderCircle className="spin" size={12} />
      <button type="button" onClick={showConsole} title={work.said}>{t((known.includes(work.kind) ? `git.doing.${work.kind}` : "git.doing.other") as Key)}</button>
      <button type="button" title={t("prompt.cancel")} aria-label={t("prompt.cancel")} onClick={() => cancelWork(work.task)}><X size={12} /></button>
    </span>
  );
}

const lineEndNames = { lf: "LF", crlf: "CRLF", cr: "CR" } as const;

/** How the file is written: the line ends and the encoding, and how to change them. */
function Format({ tab }: { tab: Tab }) {
  const t = useT();
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const show = (e: React.MouseEvent, items: MenuItem[]) => {
    const box = e.currentTarget.getBoundingClientRect();
    setMenu({ x: box.left, y: box.top - 6, items });
  };
  const item = (name: string, isNow: boolean, how: Parameters<typeof convert>[1]): MenuItem => ({
    label: isNow ? `✓ ${name}` : t("editor.convertTo", { name }), disabled: isNow, run: () => void convert(tab.id, how).catch(report),
  });
  const ends = (["lf", "crlf"] as const).map((ends) => item(lineEndNames[ends], tab.lineEnds === ends, { lineEnds: ends }));
  const encodings = ["UTF-8", "GB18030"].map((encoding) => item(encoding, tab.encoding === encoding, { encoding }));
  return (
    <>
      <button type="button" title={t("editor.lineEnds")} disabled={tab.readOnly} onClick={(e) => show(e, ends)}>{lineEndNames[tab.lineEnds]}</button>
      <button type="button" title={t("editor.encoding")} disabled={tab.readOnly} onClick={(e) => show(e, encodings)}>{tab.encoding}</button>
      {menu && <Menu above x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </>
  );
}

const megabytes = (bytes: number) => `${Math.round(bytes / 1024 / 1024)} MB`;

export function StatusBar() {
  const t = useT();
  const project = useStore((s) => s.project);
  const building = useStore((s) => s.building);
  const problems = useStore((s) => s.problems);
  const cursor = useStore((s) => s.cursor);
  const tab = useStore((s) => s.tabs.find((x) => x.id === s.active));
  const memory = useStore((s) => s.info?.memory ?? 0);
  useEffect(() => {
    const update = () => {
      if (!document.hidden) call("app.info", {}).then((info) => set({ info }), () => {});
    };
    update();
    const timer = setInterval(update, 15000);
    return () => clearInterval(timer);
  }, []);
  if (!project) return null;
  const errors = problems.filter((p) => p.severity === "error").length;
  return (
    <footer className="status-bar">
      <span>
        {project.loading || building ? <><LoaderCircle className="spin" size={12} /> {t(building ? "problems.building" : "status.loading")}</> : t("status.ready", { files: project.files, types: project.types })}
      </span>
      {errors > 0 && <button type="button" className="bad" onClick={() => set({ bottom: "problems" })}><CircleAlert size={12} /> {errors}</button>}
      {project.missing.length > 0 && <button type="button" className="warn" onClick={() => set({ maven: true })}><TriangleAlert size={12} /> {t("maven.missing", { count: project.missing.length })}</button>}
      <span className="space" />
      <Working />
      {tab && <span>{t("status.line", cursor)}</span>}
      {tab && !tab.libraryType && <Format tab={tab} />}
      <button type="button" className={project.jdk ? "" : "bad"} title={project.jdk?.home} onClick={() => set({ dialog: { kind: "settings" } })}><Coffee size={12} /> {project.jdk ? `JDK ${project.jdk.version}` : t("status.noJdk")}</button>
      {memory > 0 && <span title={t("status.memoryHint")}>{t("status.memory", { size: megabytes(memory) })}</span>}
    </footer>
  );
}
