// The bars around the editor: title, tool strips and status.

import { useEffect, useState } from "react";
import {
  BranchPlus, ChevronDown, CircleAlert, Coffee, CommitTool, DatabaseTool, DebugTool, FindTool, Gear, GitTool, GradleTool, GraphTool, HierarchyTool, type Icon, MavenTool, OpenFolder, PluginsTool, ProblemsTool, ProjectTool, RunTool, Search,
  ActivityTool, EndpointsTool, ServicesTool, Box, Pulse, Spinner, StructureTool, TerminalTool, TriangleAlert, X,
} from "../icons";
import { openSearch, toggleBottom, toggleLeft, toggleRight } from "../actions";
import { focusTerminal } from "../consoles";
import { connectDesktop, desktopClients, layout, useCompanion, useCustomApp } from "../companion";
import { PanelRight, Prompt, Window } from "../icons";
import { useActivity } from "../activity";
import { shortcut } from "../shortcuts";
import type { Plugin } from "../bindings/Plugin";
import type { ProjectStatus } from "../bindings/ProjectStatus";
import { useDebug } from "../debugging";
import { convert } from "../editor/documents";
import { cancelWork, showConsole, useGit } from "../git";
import { call, inDesktopApp } from "../host/api";
import { type Key, useT } from "../i18n";
import { type MenuItem, report, set, type Tab, useStore } from "../state";
import { openTool, pluginIds } from "../tools";
import { chooseProject, closeProject, openProject } from "../sync";
import { BranchWidget } from "./Branches";
import { IconButton, Logo, Menu, Monogram } from "./common";
import { Crumbs } from "./Crumbs";
import { projectName, shortPath } from "./Dialogs";
import { MapperStatus } from "./MapperTables";
import { RunWidget } from "./RunWidget";
import { UpdatePill } from "./UpdatePill";
import { AgentChip } from "../waiting/AgentChip";
import { Harmless } from "../waiting/Harmless";

export function TitleBar() {
  const t = useT();
  const name = useStore((s) => s.project?.name ?? "");
  const { mode, busy, app: id } = useCompanion();
  const custom = useCustomApp();
  const app = id === "custom" ? custom ?? t("local.custom") : id;
  const watching = useActivity(s => s.current?.kind === "watch" && s.current.running ? s.current.session : null);
  const root = useStore((s) => s.project?.root);
  const recent = useStore((s) => s.settings.recent);
  useStore((s) => s.settings.keymap);
  const searchKey = shortcut("search");
  const runKey = shortcut("runAnything");
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [opened, setOpened] = useState<string[]>([]);
  useEffect(() => {
    if (!menu || !inDesktopApp) return;
    let live = true;
    void call("window.projects", {}).then((paths) => { if (live) setOpened(paths); }, report);
    return () => { live = false; };
  }, [menu]);
  const others = recent.filter((path) => path !== root && !opened.includes(path)).slice(0, 8);
  const projectItem = (path: string, i: number, active: boolean): MenuItem => ({
    label: projectName(path), detail: shortPath(path), separated: i === 0,
    icon: <Monogram name={projectName(path)} small />,
    hint: active ? t("app.switchWindow") : undefined,
    run: () => void openProject(path).catch(report),
  });
  return (
    <header className="title-bar" data-tauri-drag-region>
      <Logo size={27} />
      <button
        type="button" className={`chooser project ${menu ? "open" : ""}`} title={root}
        aria-haspopup="menu" aria-expanded={!!menu}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom + 4 });
        }}
      >
        <Monogram name={name} small /> <strong>{name}</strong> <ChevronDown />
      </button>
      <BranchWidget />
      <div className="command-bar">
        <button type="button" className="search-box" aria-haspopup="dialog" aria-label={t("actions.searchEverywhere")}
          title={`${t("actions.searchEverywhere")} ${searchKey}`.trim()} onClick={() => openSearch("all")}>
          <Search size={17} />
          <span className="full">{t("title.search")}</span>
          <span className="short">{t("actions.searchEverywhere")}</span>
          {searchKey && <kbd>{searchKey}</kbd>}
        </button>
        <button type="button" className="command-run" aria-haspopup="dialog" aria-label={t("runAnything.title")}
          title={`${t("runAnything.title")} ${runKey}`.trim()} onClick={() => openSearch("run")}><Prompt /></button>
      </div>
      {mode === "wide" && <div className="sc-wide">
        {desktopClients.length > 0 && watching &&
          <button type="button" className="sc-redock sc-return-chat" title={t("local.launch", { app })} disabled={busy}
            onClick={() => void connectDesktop(id, watching).catch(report)}><Window /><span>{app}</span></button>}
        <button type="button" className="sc-redock" title={t("companion.compact")} disabled={busy}
          onClick={() => void layout("side")}><PanelRight /><span>{t("companion.compact")}</span></button>
        <IconButton icon={X} label={t("companion.close")} disabled={busy} onClick={() => void layout("normal")} />
      </div>}
      <RunWidget />
      <UpdatePill />
      <IconButton icon={Gear} label={`${t("title.settings")} ${shortcut("settings")}`} onClick={() => set({ dialog: { kind: "settings" } })} />
      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)} items={[
          { label: t(inDesktopApp ? "app.openWindow" : "app.open"), icon: <OpenFolder />, hint: shortcut("openProject"), run: () => void chooseProject(t("app.choose")).catch(report) },
          ...(inDesktopApp ? [{ label: t("app.newWindow"), icon: <Window />, hint: shortcut("newWindow"), run: () => void call("window.new", {}).catch(report) }] : []),
          { label: t("git.cloneDots"), icon: <BranchPlus />, run: () => set({ dialog: { kind: "clone" } }) },
          ...opened.map((path, i) => projectItem(path, i, true)),
          ...others.map((path, i) => projectItem(path, i, false)),
          { label: t("packages.title"), icon: <Box />, hint: shortcut("packages"), separated: true, run: () => set({ dialog: { kind: "packages" } }) },
          { label: t("app.closeProject"), icon: <X />, separated: true, run: () => void closeProject().catch(report) },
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

/** A number, or a light in one of the colours. */
type Mark = { count: number; tone: "calm" | "bad" } | { light: "on" | "warn" };

function ToolButton({ icon: Icon, label, keys, active, panel, mark, onClick }: {
  icon: Icon;
  label: string;
  /** The action with the same shortcut. */
  keys?: string;
  active: boolean;
  /** Which part of the window it opens, to show where one is. */
  panel?: string;
  mark?: Mark | false;
  onClick: () => void;
}) {
  const isFocused = useStore((s) => active && s.focused === panel);
  return (
    <button type="button" className={`${active ? "active" : ""} ${isFocused ? "focused" : ""}`} title={`${label} ${keys ? shortcut(keys) : ""}`.trim()} aria-label={label} aria-pressed={active} data-panel={panel} onClick={onClick}>
      <Icon />
      {mark && ("light" in mark ? <i className={`mark ${mark.light}`} /> : <i className={`mark ${mark.tone}`}>{mark.count > 99 ? "99+" : mark.count}</i>)}
    </button>
  );
}

export function Strip() {
  const t = useT();
  const { left, bottom, problems, runs } = useStore();
  const errors = problems.filter((p) => p.severity === "error").length;
  const debugged = runs.filter((r) => r.debug && r.state !== "exited").map((r) => r.id);
  const changes = useGit((s) => s.state?.repositories.reduce((sum, repo) => sum + repo.status.changes.length, 0) ?? 0);
  const isUnfinished = useGit((s) => s.state?.repositories.some((repo) => repo.status.operation !== null) ?? false);
  const hasStopped = useDebug((s) => debugged.some((id) => s.sessions[id]?.state.status.stop));
  const isRunning = runs.some((r) => !r.debug && r.state !== "exited");
  const ofChanges: Mark | false = isUnfinished ? { light: "warn" } : changes > 0 && { count: changes, tone: "calm" };
  return (
    <nav className="strip">
      <ToolButton icon={ProjectTool} label={t("panel.project")} keys="project" panel="project" active={left === "project"} onClick={toggleLeft("project")} />
      <ToolButton icon={CommitTool} label={t("panel.commit")} keys="commitPanel" panel="commit" active={left === "commit"} mark={ofChanges} onClick={toggleLeft("commit")} />
      <ToolButton icon={StructureTool} label={t("panel.structure")} keys="outline" panel="structure" active={left === "structure"} onClick={toggleLeft("structure")} />
      <span className="space" />
      <ToolButton icon={ServicesTool} label={t("panel.services")} keys="services" panel="services" active={bottom === "services"} onClick={toggleBottom("services")} />
      <ToolButton icon={RunTool} label={t("panel.run")} keys="runPanel" panel="run" active={bottom === "run"} mark={isRunning && { light: "on" }} onClick={toggleBottom("run")} />
      <ToolButton icon={DebugTool} label={t("panel.debug")} keys="debugPanel" panel="debug" active={bottom === "debug"} mark={debugged.length > 0 && { light: hasStopped ? "warn" : "on" }} onClick={toggleBottom("debug")} />
      <ToolButton icon={ProblemsTool} label={t("panel.problems")} keys="problems" panel="problems" active={bottom === "problems"} mark={errors > 0 && { count: errors, tone: "bad" }} onClick={toggleBottom("problems")} />
      <ToolButton icon={FindTool} label={t("panel.find")} keys="find" panel="find" active={bottom === "find"} onClick={toggleBottom("find")} />
      {bottom === "hierarchy" && <ToolButton icon={HierarchyTool} label={t("panel.hierarchy")} keys="hierarchy" panel="hierarchy" active onClick={toggleBottom("hierarchy")} />}
      <ToolButton icon={TerminalTool} label={t("panel.terminal")} keys="terminal" panel="terminal" active={bottom === "terminal"} onClick={() => void focusTerminal("button").catch(report)} />
      <ToolButton icon={GitTool} label={t("panel.git")} keys="gitPanel" panel="git" active={bottom === "git"} onClick={toggleBottom("git")} />
    </nav>
  );
}

const toolIcons: Record<Plugin, Icon> = { database: DatabaseTool, graph: GraphTool, spring: EndpointsTool, deployment: ServicesTool, activity: ActivityTool };

export function ToolStrip() {
  const t = useT();
  const tool = useStore((s) => s.tool);
  const right = useStore((s) => s.right);
  const project = useStore((s) => s.project);
  const disabled = useStore((s) => s.settings.disabledPlugins);
  const activity = useActivity((s) => s.current);
  const unseen = useActivity((s) => s.current?.files.filter((f) => s.seen[f.path] !== f.revision).length ?? 0);
  const mark: Mark | false = unseen ? { count: unseen, tone: "calm" } : !!activity?.running && { light: "on" };
  const isGradle = (project?.gradleModules ?? 0) > 0 && project?.gradleModules === project?.modules;
  return (
    <nav className="strip tool-strip" aria-label={t("plugins.title")}>
      <ToolButton icon={isGradle ? GradleTool : MavenTool} label={buildPanelTitle(t, project)} keys="maven" panel="maven" active={right === "maven"} mark={(project?.missing.length ?? 0) > 0 && { light: "warn" }} onClick={toggleRight("maven")} />
      {pluginIds.filter((id) => !disabled.includes(id)).map((id) => {
        const side = id === "database" || id === "activity";
        const isOpen = side ? right === id : tool === id;
        const toggle = side ? toggleRight(id) : () => (isOpen ? set({ tool: null }) : openTool(id));
        return <ToolButton key={id} icon={toolIcons[id]} label={t(`tools.${id}`)} keys={id} panel={id} mark={id === "activity" && mark} active={isOpen} onClick={toggle} />;
      })}
      <span className="space" />
      <ToolButton icon={PluginsTool} label={t("plugins.title")} active={false} onClick={() => set({ dialog: { kind: "settings", section: "plugins" } })} />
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
      <Spinner className="spin" size={14} />
      <button type="button" onClick={showConsole} title={work.said}>{t((known.includes(work.kind) ? `git.doing.${work.kind}` : "git.doing.other") as Key)}</button>
      <button type="button" title={t("prompt.cancel")} aria-label={t("prompt.cancel")} onClick={() => cancelWork(work.task)}><X size={14} /></button>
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
  const tool = useStore((s) => s.tool);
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
  const isBusy = project.loading || building;
  return (
    <footer className="status-bar">
      {tab && !tool && <Crumbs tab={tab} />}
      <span className="space" />
      <Harmless><AgentChip /></Harmless>
      {isBusy ? <span className="busy"><Spinner className="spin" size={14} /> {t(building ? "problems.building" : "status.loading")}</span>
        : <span className={tab ? "counts quiet" : "counts"} title={t("status.ready", { files: project.files, types: project.types })}>{t("status.ready", { files: project.files, types: project.types })}</span>}
      {errors > 0 && <button type="button" className="bad" onClick={() => set({ bottom: "problems" })}><CircleAlert size={14} /> {errors}</button>}
      {project.missing.length > 0 && <button type="button" className="warn" onClick={() => set({ right: "maven" })}><TriangleAlert size={14} /> {t("maven.missing", { count: project.missing.length })}</button>}
      <Working />
      {tab && <MapperStatus key={tab.id} tab={tab} />}
      {tab && !tab.table && <span className="place">{t("status.line", cursor)}</span>}
      {tab && !tab.libraryType && !tab.table && <Format tab={tab} />}
      <button type="button" className={project.jdk ? "" : "bad"} title={project.jdk?.home} onClick={() => set({ dialog: { kind: "settings", section: "jdk" } })}><Coffee size={14} /> {project.jdk ? `JDK ${project.jdk.version}` : t("status.noJdk")}</button>
      {memory > 0 && <span className="memory" title={t("status.memoryHint")}><Pulse size={14} />{t("status.memory", { size: megabytes(memory) })}</span>}
    </footer>
  );
}
