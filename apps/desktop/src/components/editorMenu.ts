// The menu of the code, on a right click: what the keys do, for the mouse.

import type { EditorView } from "@codemirror/view";
import { actions, perform } from "../actions";
import { isConfig } from "../editor/config";
import { markOf, repositoryOf, useGit } from "../git";
import { extensionOf, isMac } from "../host/platform";
import { type Key, t } from "../i18n";
import { previewable, tablesOf } from "../mappers";
import { isSql } from "../sqlRuns";
import { springPage } from "../spring";
import type { MenuItem, Tab } from "../state";

/** A right click outside of the selection puts the cursor there, as in IDEA. */
export function placeForMenu(view: EditorView, x: number, y: number): void {
  const at = view.posAtCoords({ x, y });
  const { main } = view.state.selection;
  if (at !== null && (at < main.from || at > main.to)) view.dispatch({ selection: { anchor: at }, userEvent: "select.pointer" });
  view.focus();
}

/** The clipboard as the keys use it, so that whole lines and several cursors work alike. */
function clipboard(view: EditorView, what: "cut" | "copy" | "paste"): void {
  view.focus();
  if (what !== "paste") {
    document.execCommand(what);
    return;
  }
  void navigator.clipboard.readText().then((text) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    view.contentDOM.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, () => {});
}

export function editorMenu(tab: Tab, view: EditorView): MenuItem[] {
  const isJava = extensionOf(tab.path) === "java";
  const isOwn = !tab.libraryType;
  const canWrite = isOwn && !tab.readOnly;
  const items: MenuItem[] = [];
  let group = false;
  const add = (item: MenuItem) => {
    items.push({ ...item, separated: group && items.length > 0 });
    group = false;
  };
  const action = (id: string, options: { label?: Key; disabled?: boolean } = {}) => {
    const found = actions.find((a) => a.id === id);
    if (found) add({ label: t(options.label ?? found.title), action: id, disabled: options.disabled, run: () => perform(found) });
  };
  const next = () => void (group = true);

  if (isJava) {
    action("showActions", { disabled: !canWrite });
    action("generate", { disabled: !canWrite });
    action("refactorThis", { disabled: !canWrite });
    next();
    action("definition");
    action("implementations");
    action("usages");
    if (isOwn) action("test");
  } else if (isSql(tab)) {
    action("runSql");
    action("runAllSql");
    action("explainSql");
    next();
    action("definition", { label: "database.rows" });
  } else if (isOwn && isConfig(tab.path)) {
    action("definition");
    action("usages");
  } else if (isOwn && tablesOf(tab.path)) {
    action("definition");
  }
  if (isOwn && previewable(tab)) action("mapperPreview");
  if (springPage(tab, view)) action("springHere");
  next();
  const keys = (letter: string) => (isMac ? `⌘${letter}` : `Ctrl+${letter}`);
  const hasSelection = view.state.selection.ranges.some((range) => !range.empty);
  add({ label: t("editor.cut"), hint: keys("X"), disabled: !canWrite, run: () => clipboard(view, "cut") });
  add({ label: t("editor.copy"), hint: keys("C"), run: () => clipboard(view, "copy") });
  add({ label: t("editor.paste"), hint: keys("V"), disabled: !canWrite, run: () => clipboard(view, "paste") });
  if (actions.find((a) => a.id === "shareLocation")?.when?.()) action("shareLocation");
  if ((isJava || isSql(tab)) && canWrite) {
    next();
    action("reformat", { label: hasSelection ? "editor.reformatSelection" : undefined });
    if (isJava) action("optimizeImports");
  }
  if (isJava && isOwn) {
    next();
    action("runHere");
    action("debugHere");
    action("toggleBreakpoint");
  }
  const mark = markOf(useGit.getState().state, tab.path);
  if (isOwn && repositoryOf(tab.path) && mark !== "untracked" && mark !== "ignored") {
    next();
    action("blame");
    action("history");
    action("compare");
  }
  return items;
}
