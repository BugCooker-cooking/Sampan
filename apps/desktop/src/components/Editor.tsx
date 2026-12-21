import { lazy, Suspense, useEffect, useRef } from "react";
import { EditorView } from "@codemirror/view";
import { Console, DiffFile, Lock, Table, X } from "../icons";
import { shortcut } from "../shortcuts";
import { pauseForEditor } from "../activity";
import { hasBlame, toggleBlame } from "../editor/blame";
import { compareActive } from "../editor/changes";
import { consoleOf, sourceOf, useDatabase } from "../database";
import { activate, activeTab, attach, close, compareConflict, detach, editor, keepTab, save, useTheirs } from "../editor/documents";
import { markOf, repositoryOf, showHistory, useGit } from "../git";
import { type Key, useT } from "../i18n";
import { useOutlines } from "../outline";
import { isSql } from "../sqlRuns";
import { get, type MenuItem, report, set, type Tab, useStore } from "../state";
import { closeTool, openTool, plugins } from "../tools";
import { BundleModes, isProperties } from "./Bundle";
import { FileIcon, Logo } from "./common";
import { Diff } from "./Diff";
import { editorMenu, placeForMenu } from "./editorMenu";
import { NoTables } from "./MapperTables";
import { closeHint } from "./Dialogs";
import { SqlBar, SqlResults } from "./SqlPanel";
import { DeclarationSign } from "./Structure";

const toolViews = { graph: lazy(() => import("./ClassGraph")) };
const TableView = lazy(() => import("./TableView"));

function tabMenu(tab: Tab, t: ReturnType<typeof useT>): MenuItem[] {
  const closeAll = async (wanted: (other: Tab) => boolean) => {
    // One after the other: some of them may have to ask first.
    for (const other of get().tabs.filter(wanted)) if (!(await close(other.id))) return;
  };
  const items: MenuItem[] = [
    { label: t("actions.closeTab"), hint: closeHint, run: () => void close(tab.id).catch(report) },
    { label: t("editor.closeOthers"), run: () => void closeAll((other) => other.id !== tab.id).catch(report) },
    { label: t("editor.closeAll"), run: () => void closeAll(() => true).catch(report) },
  ];
  if (tab.preview) items.push({ label: t("editor.keepOpen"), run: () => keepTab(tab.id) });
  if (tab.libraryType) return items;
  if (tab.table) return [...items, { label: t("database.copyName"), separated: true, run: () => void navigator.clipboard.writeText(tab.title) }];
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

function Tabs() {
  const t = useT();
  const consoles = useDatabase((s) => s.consoles);
  const tabs = useStore((s) => s.tabs);
  const state = useGit((s) => s.state);
  const tool = useStore((s) => s.tool);
  const toolTabs = useStore((s) => s.toolTabs);
  const active = useStore((s) => s.tool ? null : s.active);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // The braces matter: newer browsers return a promise here.
    bar.current?.querySelector(".active")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active, tool, tabs.length]);
  return (
    <div className="tabs" role="tablist" ref={bar}>
      {tabs.map((tab) => (
        <div
          key={tab.id} role="tab" aria-selected={tab.id === active} className={`tab ${tab.id === active ? "active" : ""} ${tab.trouble ?? ""} ${tab.preview ? "preview" : ""}`} title={titleOf(tab)}
          onMouseDown={(e) => {
            if (e.button === 0) activate(tab.id);
            if (e.button === 1) void close(tab.id).catch(report);
          }}
          onDoubleClick={() => tab.preview && keepTab(tab.id)}
          onContextMenu={(e) => {
            e.preventDefault();
            set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: tabMenu(tab, t) } });
          }}
        >
          <TabIcon tab={tab} isConsole={consoles.some((c) => c.path === tab.path)} />
          <span className={`tab-title mark-${(!tab.libraryType && !tab.comparison && !tab.table && markOf(state, tab.path)) || "none"}`}>{consoleOf(tab.path)?.name ?? tab.title}</span>
          {tab.libraryType && <Lock size={12} />}
          <button type="button" className={tab.dirty ? "dirty" : ""} title={`${t("actions.closeTab")} ${closeHint}`} aria-label={t("actions.closeTab")} onMouseDown={(e) => e.stopPropagation()} onClick={() => void close(tab.id).catch(report)}><X /></button>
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

export function Editor() {
  const t = useT();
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
  const hints: [string, Key][] = [["search", "actions.searchEverywhere"], ["class", "actions.goClass"], ["recent", "actions.recentFiles"], ["find", "actions.findInFiles"]];
  return (
    <section className="editor" data-tool={tool ?? undefined} onPointerDownCapture={pauseForEditor} onKeyDownCapture={pauseForEditor}>
      <Tabs />
      {toolTabs.map((id) => {
        if (id !== "graph") return null;
        const View = toolViews[id];
        return <div key={id} className="work-tool" hidden={tool !== id}>
          <Suspense fallback={<p className="empty">{t("status.loading")}</p>}><View /></Suspense>
        </div>;
      })}
      {tab && <Trouble tab={tab} />}
      {tab && <NoTables tab={tab} />}
      {tab && isSql(tab) && <SqlBar key={`bar ${tab.id}`} tab={tab} />}
      <div
        className="editor-box" ref={box} hidden={!tab || tab.comparison !== null || tab.bundle === true || tab.table !== undefined}
        onMouseDownCapture={(e) => {
          const view = editor();
          if (e.button !== 2 || !view || !inCode(e.target)) return;
          // Not the word under the mouse, as a Mac would choose.
          e.preventDefault();
          placeForMenu(view, e.clientX, e.clientY);
        }}
        onContextMenu={(e) => {
          const [view, now] = [editor(), activeTab()];
          if (e.defaultPrevented || !view || !now || !inCode(e.target)) return;
          e.preventDefault();
          set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: editorMenu(now, view) } });
        }}
      />
      {tab && isSql(tab) && <SqlResults key={`results ${tab.id}`} tab={tab} />}
      {tab?.table && <Suspense fallback={<div className="table-view" />}><TableView key={tab.id} place={tab.table} /></Suspense>}
      {tab?.comparison && <Diff key={tab.id} tab={tab} />}
      {tab && isProperties(tab) && <BundleModes key={tab.id} tab={tab} />}
      {!tab && (
        <div className="no-file">
          <Logo size={56} />
          <p>{t("editor.empty")}</p>
          <dl>{hints.map(([id, title]) => <div key={id}><dt>{t(title)}</dt><dd><kbd>{shortcut(id)}</kbd></dd></div>)}</dl>
        </div>
      )}
    </section>
  );
}
