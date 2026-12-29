import "@fontsource-variable/jetbrains-mono";
import "./styles.css";
import { createRoot } from "react-dom/client";
import { startShortcuts } from "./actions";
import { App } from "./App";
import { refreshPreferences } from "./components/settingChanges";
import { mayCloseAll, saveAll } from "./editor/documents";
import { rememberWorkspace } from "./editor/workspace";
import { call, connect, inDesktopApp, startupFolder } from "./host/api";
import { isMac } from "./host/platform";
import { releaseDesktop } from "./localChat";
import { languageOf, t } from "./i18n";
import { report, set, toast } from "./state";
import { openProject, startSync } from "./sync";
import { startTooltips } from "./tooltips";
import { projectsToReopen, startUpdates } from "./update";

/** Saves what was typed in the last second before the window goes away. */
async function saveOnClose(): Promise<void> {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().onCloseRequested(async (event) => {
    await saveAll();
    if (!(await mayCloseAll())) event.preventDefault();
    else {
      try {
        if (!await releaseDesktop() && !isMac) {
          event.preventDefault();
          toast(t("local.closeFailed"), true);
          return;
        }
      } catch (error) {
        if (!isMac) event.preventDefault();
        report(error);
      }
      rememberWorkspace();
    }
  });
}

// Capture before shortcut handlers. Only change the attribute when the input
// device changes, so ordinary typing has no style or React work to do.
function trackPointer(): void {
  const root = document.documentElement;
  const clear = () => root.removeAttribute("data-pointer");
  window.addEventListener("pointerdown", () => {
    if (root.hasAttribute("data-pointer")) return;
    root.setAttribute("data-pointer", "");
    window.addEventListener("keydown", clear, { capture: true, once: true });
  }, true);
  window.addEventListener("pointercancel", clear, true);
  window.addEventListener("click", (event) => { if (event.detail === 0) clear(); }, true);
}

async function start(): Promise<void> {
  trackPointer();
  startSync();
  startShortcuts();
  startTooltips();
  // None of these reads publishes events. Subscribe before opening the
  // project, without adding a round trip for each startup preference.
  const [settings, folder] = await Promise.all([
    call("settings.get", { system: languageOf("") }),
    startupFolder(),
    connect(),
    inDesktopApp && saveOnClose(),
  ]);
  set({ settings });
  for (const path of [folder, ...projectsToReopen()]) if (path) await openProject(path).catch(report);
  void startUpdates().catch(report);
  if (inDesktopApp) window.addEventListener("focus", () => void refreshPreferences().catch(report));
}

// Some things are drawn the way the system draws them, such as scroll bars.
document.documentElement.dataset.platform = isMac ? "mac" : "other";

const root = document.getElementById("root");
if (root) {
  start()
    .catch((e: unknown) => toast(t("error.unreachable", { message: e instanceof Error ? e.message : String(e) }), true))
    .finally(() => createRoot(root).render(<App />));
}
