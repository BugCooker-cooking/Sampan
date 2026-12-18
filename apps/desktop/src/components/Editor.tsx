import { useEffect, useRef } from "react";
import { EditorView } from "@codemirror/view";
import { FileDiff, Lock, X } from "lucide-react";
import { shortcut } from "../actions";
import { hasBlame, toggleBlame } from "../editor/blame";
import { compareActive } from "../editor/changes";
import { activate, activeTab, attach, close, detach, editor, keepTab, save, useTheirs } from "../editor/documents";
import { markOf, repositoryOf, showHistory, useGit } from "../git";
import { type Key, useT } from "../i18n";
import { get, type MenuItem, report, set, type Tab, useStore } from "../state";
import { BundleModes, isProperties } from "./Bundle";
import { FileIcon, Logo } from "./common";
import { Diff } from "./Diff";
import { editorMenu, placeForMenu } from "./editorMenu";
import { closeHint } from "./Dialogs";

function tabMenu(tab: Tab, t: ReturnType<typeof useT>): MenuItem[] {
  const closeAll = (wanted: (other: Tab) => boolean) => void Promise.all(get().tabs.filter(wanted).map((other) => close(other.id))).catch(report);
  const items: MenuItem[] = [
    { label: t("actions.closeTab"), hint: closeHint, run: () => void close(tab.id).catch(report) },
    { label: t("editor.closeOthers"), run: () => closeAll((other) => other.id !== tab.id) },
    { label: t("editor.closeAll"), run: () => closeAll(() => true) },
  ];
  if (tab.preview) items.push({ label: t("editor.keepOpen"), run: () => keepTab(tab.id) });
  if (tab.libraryType) return items;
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

function Tabs() {
  const t = useT();
  const tabs = useStore((s) => s.tabs);
  const state = useGit((s) => s.state);
  const active = useStore((s) => s.active);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // The braces matter: newer browsers return a promise here.
    bar.current?.querySelector(".active")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active, tabs.length]);
  return (
    <div className="tabs" role="tablist" ref={bar}>
      {tabs.map((tab) => (
        <div
          key={tab.id} role="tab" aria-selected={tab.id === active} className={`tab ${tab.id === active ? "active" : ""} ${tab.trouble ?? ""} ${tab.preview ? "preview" : ""}`} title={tab.libraryType ?? tab.path}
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
          {tab.comparison ? <FileDiff className="icon tone-blue" size={14} /> : <FileIcon name={tab.title} kind={tab.title.endsWith(".java") ? "class" : null} />}
          <span className={`tab-title mark-${(!tab.libraryType && !tab.comparison && markOf(state, tab.path)) || "none"}`}>{tab.title}</span>
          {tab.libraryType && <Lock size={11} />}
          <button type="button" className={tab.dirty ? "dirty" : ""} title={`${t("actions.closeTab")} ${closeHint}`} aria-label={t("actions.closeTab")} onMouseDown={(e) => e.stopPropagation()} onClick={() => void close(tab.id).catch(report)}><X size={13} /></button>
        </div>
      ))}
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
    <section className="editor">
      <Tabs />
      {tab && <Trouble tab={tab} />}
      <div
        className="editor-box" ref={box} hidden={!tab || tab.comparison !== null || tab.bundle === true}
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
