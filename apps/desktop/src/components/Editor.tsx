import { useEffect, useLayoutEffect, useRef, useState, type DragEvent } from "react";
import { EditorView } from "@codemirror/view";
import { ClassNode, Clock, Console, DiffFile, type Icon, Lock, PageSearch, Search, SplitRight, SplitDown, Table, X } from "../icons";
import { actions, perform } from "../actions";
import { shortcut } from "../shortcuts";
import { pauseForEditor } from "../activity";
import { hasBlame, toggleBlame } from "../editor/blame";
import { compareActive } from "../editor/changes";
import { consoleOf, sourceOf, useDatabase } from "../database";
import { activate, activeTab, attach, attachSide, canSplit, close, compareConflict, detach, editor, keepTab, save, splitTab, transferTab, unsplit, useTheirs } from "../editor/documents";
import { opposite, type Pane } from "../editor/panes";
import { markOf, repositoryOf, showHistory, useGit } from "../git";
import { t as translate, useT } from "../i18n";
import { useOutlines } from "../outline";
import { isSql } from "../sqlRuns";
import { get, type MenuItem, report, set, type Tab, useStore } from "../state";
import { closeTool, openTool, plugins } from "../tools";
import { FileIcon, Logo, IconButton, Splitter, useSize, useTabScroll } from "./common";
import { editorMenu, placeForMenu } from "./editorMenu";
import { NoTables } from "./MapperTables";
import { closeHint } from "./Dialogs";
import { DeclarationSign } from "./Structure";
import { onDemand } from "./onDemand";

const startActions: [string, Icon][] = [["search", Search], ["class", ClassNode], ["recent", Clock], ["find", PageSearch]];

function StartActions() {
  const t = useT();
  const project = useStore((s) => s.project?.name);
  useStore((s) => s.settings.keymap);
  return (
    <div className="no-file">
      <div className="start-actions">
        <div className="start-project"><Logo size={44} /><strong title={project}>{project}</strong></div>
        <p>{t("editor.empty")}</p>
        {startActions.map(([id, Sign]) => {
          const action = actions.find((a) => a.id === id);
          const keys = shortcut(id);
          return action && (
            <button key={id} type="button" onClick={() => perform(action)}>
              <Sign /><span>{t(action.title)}</span>{keys && <kbd>{keys}</kbd>}
            </button>
          );
        })}
      </div>
    </div>
  );
}

const BundleModes = onDemand(() => import("./Bundle").then((m) => ({ default: m.BundleModes })));
const Diff = onDemand(() => import("./Diff").then((m) => ({ default: m.Diff })));
const SqlBar = onDemand(() => import("./SqlPanel").then((m) => ({ default: m.SqlBar })));
const SqlResults = onDemand(() => import("./SqlPanel").then((m) => ({ default: m.SqlResults })));
const isProperties = (tab: Tab) => !tab.libraryType && !tab.comparison && tab.path.endsWith(".properties");
const loading = { fallback: () => <p className="empty">{translate("view.loading")}</p> };
const toolViews = { graph: onDemand(() => import("./ClassGraph"), loading), spring: onDemand(() => import("./Spring"), loading) };
const TableView = onDemand(() => import("./TableView"), { fallback: () => <div className="table-view" /> });

function tabMenu(tab: Tab, t: ReturnType<typeof useT>, pane?: Pane): MenuItem[] {
  const split = get().split;
  const group = pane && split?.groups[pane];
  const closeAll = async (wanted: (other: Tab) => boolean) => {
    // One after the other: some of them may have to ask first.
    for (const other of get().tabs.filter(wanted)) {
      if (group && !group.includes(other.id)) continue;
      if (!(await close(other.id, pane))) return;
    }
  };
  const items: MenuItem[] = [
    { label: t("actions.closeTab"), hint: closeHint, run: () => void close(tab.id, pane).catch(report) },
    { label: t("editor.closeOthers"), run: () => void closeAll((other) => other.id !== tab.id).catch(report) },
    { label: t("editor.closeAll"), run: () => void closeAll(() => true).catch(report) },
  ];
  if (canSplit(tab) && !split) items.push(
    { label: t("split.right"), icon: <SplitRight />, separated: true, run: () => splitTab(tab.id, "right") },
    { label: t("split.down"), icon: <SplitDown />, run: () => splitTab(tab.id, "down") },
    { label: t("split.duplicate"), icon: <SplitRight />, run: () => splitTab(tab.id, "right", true) },
    { label: t("split.duplicateDown"), icon: <SplitDown />, run: () => splitTab(tab.id, "down", true) },
  );
  if (split && pane && canSplit(tab)) items.push(
    { label: t("split.copy"), separated: true, run: () => transferTab(tab.id, pane, opposite(pane), true) },
    { label: t("split.move"), run: () => transferTab(tab.id, pane, opposite(pane)) },
  );
  if (split) items.push({ label: t("split.close"), run: () => unsplit() });
  if (tab.preview) items.push({ label: t("editor.keepOpen"), run: () => keepTab(tab.id) });
  if (tab.libraryType) return items;
  if (tab.table) return [...items, { label: t("database.copyName"), separated: true, run: () => void navigator.clipboard.writeText(tab.title) }];
  items.push({ label: t("history.name"), separated: true, run: () => set({ dialog: { kind: "history", path: tab.path } }) });
  items.push({ label: t("tree.copyPath"), separated: true, run: () => void navigator.clipboard.writeText(tab.path) });
  const mark = markOf(useGit.getState().state, tab.path);
  if (tab.comparison || !repositoryOf(tab.path) || mark === "untracked" || mark === "ignored") return items;
  const here = (act: () => Promise<void>) => () => {
    activate(tab.id);
    void act().catch(report);
  };
  if (mark && mark !== "conflict") items.push({ label: t("diff.withCommitted"), separated: true, run: here(() => compareActive(tab.path)) });
  items.push(
    { label: t("git.history"), separated: !mark || mark === "conflict", run: () => showHistory(tab.path) },
    { label: t(get().active === tab.id && hasBlame() ? "git.hideBlame" : "git.blame"), run: here(toggleBlame) },
  );
  return items;
}

function JavaIcon({ tab }: { tab: Tab }) {
  const head = useOutlines((s) => s.heads[tab.id]);
  return head ? <DeclarationSign item={head} /> : <FileIcon name={tab.title} kind={tab.title.endsWith(".java") ? "class" : null} />;
}

function TabIcon({ tab, isConsole }: { tab: Tab; isConsole: boolean }) {
  if (tab.table) return <Table className="icon tone-blue" />;
  if (isConsole) return <Console className="icon tone-blue" />;
  if (tab.comparison) return <DiffFile className="icon tone-blue" />;
  return <JavaIcon tab={tab} />;
}

function titleOf({ table, libraryType, path }: Tab): string {
  const of = table ?? consoleOf(path)?.target;
  return of ? [sourceOf(of.source)?.name, of.schema, table?.name].filter(Boolean).join(" › ") : (libraryType ?? path);
}

const tabType = "application/x-sampan-tab";

const paneType = "application/x-sampan-pane";
const sourcePane = (e: DragEvent): Pane => e.dataTransfer.getData(paneType) === "second" ? "second" : "first";
const copying = (e: DragEvent) => e.ctrlKey || e.altKey;

function Tabs({ pane }: { pane?: Pane }) {
  const t = useT();
  const consoles = useDatabase((s) => s.consoles);
  const all = useStore((s) => s.tabs);
  const split = useStore(s => s.split);
  const state = useGit((s) => s.state);
  const tool = useStore((s) => s.tool);
  const tools = useStore((s) => s.toolTabs);
  const current = useStore((s) => s.active);
  const toolTabs = pane === "second" ? [] : tools;
  const group = pane && split?.groups[pane];
  const byId = new Map(all.map(tab => [tab.id, tab]));
  const tabs = group ? group.flatMap(id => byId.get(id) ?? []) : all;
  const active = tool ? null : pane && split ? split[pane] : current;
  const bar = useTabScroll(tool ?? active, tabs.length + toolTabs.length);
  const [hover, mark] = useState<string | null>(null);
  const target = (e: DragEvent) => {
    const tab = (e.target as Element).closest<HTMLElement>("[data-tab-id]");
    if (!tab) return "";
    const rect = tab.getBoundingClientRect();
    return (e.clientX > rect.x + rect.width / 2 ? (tab.nextElementSibling as HTMLElement | null) : tab)?.dataset.tabId ?? "";
  };
  const normal = !pane && !tool && active && all.some(tab => tab.id === active && canSplit(tab));
  if (!tabs.length && !toolTabs.length) return null;
  return (
    <div className={`pane-tabs${pane && pane !== split?.focus ? " inactive" : ""}${hover !== null ? " dropping" : ""}`}
      onDragOver={e => {
        if (!e.dataTransfer.types.includes(tabType)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = copying(e) ? "copy" : "move";
        mark(target(e));
      }}
      onDragLeave={e => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) mark(null); }}
      onDragEnd={() => mark(null)}
      onDrop={e => {
        if (!e.dataTransfer.types.includes(tabType)) return;
        e.preventDefault();
        mark(null);
        transferTab(e.dataTransfer.getData(tabType), sourcePane(e), pane ?? "first", copying(e), target(e) || undefined);
      }}>
    <div className="tabs" role="tablist" aria-label={pane ? t(pane === "first" ? "split.primary" : "split.secondary") : undefined} ref={bar}>
      {tabs.map((tab) => (
        <div
          key={tab.id} data-tab-id={tab.id} data-drop={hover === tab.id || undefined} role="tab" aria-selected={tab.id === active} className={`tab ${tab.id === active ? "active" : ""} ${tab.trouble ?? ""} ${tab.preview ? "preview" : ""}`} title={titleOf(tab)}
          onMouseDown={(e) => {
            if (e.button === 0) activate(tab.id, false, pane);
            if (e.button === 1) void close(tab.id, pane).catch(report);
          }}
          draggable
          onDragStart={(e) => {
            e.dataTransfer.setData(tabType, tab.id);
            e.dataTransfer.setData(paneType, pane ?? "first");
            e.dataTransfer.effectAllowed = "copyMove";
          }}
          onDoubleClick={() => tab.preview && keepTab(tab.id)}
          onContextMenu={(e) => {
            e.preventDefault();
            set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: tabMenu(tab, t, pane) } });
          }}
        >
          <TabIcon tab={tab} isConsole={consoles.some((c) => c.path === tab.path)} />
          <span className={`tab-title mark-${(!tab.libraryType && !tab.comparison && !tab.table && markOf(state, tab.path)) || "none"}`}>{consoleOf(tab.path)?.name ?? tab.title}</span>
          {tab.libraryType && <Lock size={12} />}
          <button type="button" className={tab.dirty ? "dirty" : ""} title={`${t("actions.closeTab")} ${closeHint}`} aria-label={t("actions.closeTab")} onMouseDown={(e) => e.stopPropagation()} onClick={() => void close(tab.id, pane).catch(report)}><X /></button>
        </div>
      ))}
      {toolTabs.map((id) => {
        const Icon = plugins[id];
        return <div key={id} role="tab" aria-selected={tool === id} className={`tab tool-tab ${tool === id ? "active" : ""}`}
          onMouseDown={(e) => e.button === 1 ? closeTool(id) : e.button === 0 && openTool(id)}>
          <Icon className="icon tone-blue" size={14} />
          <span className="tab-title">{t(`tools.${id}`)}</span>
          <button type="button" onMouseDown={(e) => e.stopPropagation()} onClick={() => closeTool(id)} aria-label={t("actions.closeTab")}><X /></button>
        </div>;
      })}
    </div>
    {normal && <div className="pane-actions">
      <IconButton icon={SplitRight} label={t("split.duplicate")} onClick={() => splitTab(active, "right", true)} />
      <IconButton icon={SplitDown} label={t("split.duplicateDown")} onClick={() => splitTab(active, "down", true)} />
    </div>}
    {pane === "second" && split && <div className="pane-actions">
      <IconButton icon={split.axis === "right" ? SplitDown : SplitRight} label={t(split.axis === "right" ? "split.down" : "split.right")} onClick={() => set({ split: { ...split, axis: split.axis === "right" ? "down" : "right" } })} />
      <IconButton icon={X} label={t("split.close")} onClick={() => unsplit()} />
    </div>}
    </div>
  );
}

function Trouble({ tab }: { tab: Tab }) {
  const t = useT();
  if (!tab.trouble) return tab.libraryType ? <div className="banner quiet">{t(tab.noSource ? "editor.noSource" : "editor.library")} · {tab.libraryType}</div> : null;
  const deleted = tab.trouble === "deleted";
  return (
    <div className="banner">
      <span>{t(deleted ? "editor.deleted" : "editor.conflict")}</span>
      {!deleted && <button type="button" className="button" onClick={() => void compareConflict(tab).catch(report)}>{t("diff.show")}</button>}
      <button type="button" className="button" onClick={() => void useTheirs(tab.id).catch(report)}>{t(deleted ? "actions.closeTab" : "editor.useTheirs")}</button>
      <button type="button" className="button" onClick={() => void save(tab.id, true)}>{t(deleted ? "editor.saveAgain" : "editor.useMine")}</button>
    </div>
  );
}

/** The text of the code, not its gutters or panels. */
const inCode = (target: EventTarget) => target instanceof Element && target.closest(".cm-content, .cm-line") !== null;

function paneEvents(tab?: Tab, pane: Pane = "first") {
  const focus = () => {
    if (tab && get().split && get().split?.focus !== pane) activate(tab.id, true, pane);
  };
  return { onMouseDownCapture: (e: React.MouseEvent) => {
    focus();
    const view = editor();
    if (e.button !== 2 || !view || !inCode(e.target)) return;
    e.preventDefault();
    placeForMenu(view, e.clientX, e.clientY);
  }, onFocusCapture: focus, onContextMenu: (e: React.MouseEvent) => {
    const [view, now] = [editor(), activeTab()];
    if (e.defaultPrevented || !view || !now || !inCode(e.target)) return;
    e.preventDefault();
    set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: editorMenu(now, view) } });
  }};
}

function Peer({ tab }: { tab: Tab }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!box.current) return;
    const editor = new EditorView({ parent: box.current });
    const cleanup = attachSide(editor);
    return () => { cleanup(); editor.destroy(); };
  }, []);
  return <div className="editor-box" ref={box} {...paneEvents(tab, "second")} />;
}

function Panes({ current, box }: { current?: Tab; box: React.RefObject<HTMLDivElement | null> }) {
  const split = useStore((s) => s.split);
  const first = useStore((s) => s.tabs.find((tab) => tab.id === split?.first)) ?? current;
  const second = useStore((s) => s.tabs.find((tab) => tab.id === split?.second));
  const root = useRef<HTMLDivElement>(null);
  const [over, drag] = useState<"right" | "down" | Pane | null>(null);
  const project = useStore((s) => s.project?.root);
  const down = split?.axis === "down";
  const [preferred, resize] = useSize(`splitPercent.${down ? "down" : "right"}.${project}`, 50);
  const percent = Math.min(80, Math.max(20, preferred));
  const [length, measure] = useState(500);
  useLayoutEffect(() => {
    const container = root.current;
    if (!split || !container) return;
    const observer = new ResizeObserver(() => measure(Math.max(1, down ? container.clientHeight : container.clientWidth)));
    observer.observe(container);
    return () => observer.disconnect();
  }, [down, !!split]);
  const target = (e: DragEvent) => {
    if (split) return (e.target as Element).closest(".secondary") ? "second" : "first";
    const r = e.currentTarget.getBoundingClientRect();
    return e.clientY - r.top > r.height * 0.72 ? "down" : "right";
  };
  const size = Math.round(length * percent / 100);
  return <div className={`editor-panes${down ? " stacked" : ""}`} ref={root} hidden={!current || !!current.comparison || !!current.bundle || !!current.table}
    onDragOverCapture={(e) => {
      if (!e.dataTransfer.types.includes(tabType)) return;
      if ((e.target as Element).closest(".pane-tabs")) { drag(null); return; }
      e.preventDefault();
      e.stopPropagation();
      e.dataTransfer.dropEffect = copying(e) ? "copy" : "move";
      drag(target(e));
    }}
    onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) drag(null); }}
    onDragEnd={() => drag(null)}
    onDropCapture={(e) => {
      if (!e.dataTransfer.types.includes(tabType) || (e.target as Element).closest(".pane-tabs")) return;
      e.preventDefault();
      e.stopPropagation();
      drag(null);
      const to = target(e), id = e.dataTransfer.getData(tabType);
      if (to === "first" || to === "second") {
        if (to !== sourcePane(e)) transferTab(id, sourcePane(e), to, copying(e));
      } else splitTab(id, to, copying(e));
    }}>
    <div className="editor-pane" style={second ? {flex: `0 0 ${percent}%`} : undefined}>
      {first && second && <Tabs pane="first" />}
      {over === "first" && <div className="split-target" />}
      <div className="editor-box" ref={box} {...paneEvents(first)} />
    </div>
    {second && <>
      <Splitter vertical={down} min={length * 0.2} max={length * 0.8} size={size} reset={length / 2} onChange={(v) => resize(Math.round(v * 100 / length))} />
      <div className="editor-pane secondary">
        <Tabs pane="second" />
        {over === "second" && <div className="split-target" />}
        <Peer tab={second} />
      </div>
    </>}
    {(over === "down" || over === "right") && <div className={`split-target ${over}`} />}
  </div>;
}

export function Editor() {
  const split = useStore(s => s.split);
  const tab = useStore((s) => s.tabs.find((x) => x.id === s.active));
  const tool = useStore((s) => s.tool);
  const toolTabs = useStore((s) => s.toolTabs);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!box.current) return;
    const view = new EditorView({ parent: box.current });
    attach(view);
    return () => {
      detach();
      view.destroy();
    };
  }, []);
  return (
    <section className="editor" data-tool={tool ?? undefined} onPointerDownCapture={pauseForEditor} onKeyDownCapture={pauseForEditor}>
      {(!split || tool) && <Tabs />}
      {toolTabs.map((id) => {
        if (id !== "graph" && id !== "spring") return null;
        const View = toolViews[id];
        return <div key={id} className="work-tool" hidden={tool !== id}>
          <View />
        </div>;
      })}
      {tab && <Trouble tab={tab} />}
      {tab && <NoTables tab={tab} />}
      {tab && isSql(tab) && <SqlBar key={`bar ${tab.id}`} tab={tab} />}
      <Panes current={tab} box={box} />
      {tab && isSql(tab) && <SqlResults key={`results ${tab.id}`} tab={tab} />}
      {tab?.table && <TableView key={tab.id} place={tab.table} />}
      {tab?.comparison && <Diff key={tab.id} tab={tab} />}
      {tab && isProperties(tab) && <BundleModes key={tab.id} tab={tab} />}
      {!tab && <StartActions />}
    </section>
  );
}
