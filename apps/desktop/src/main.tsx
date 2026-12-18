import "@fontsource-variable/jetbrains-mono";
import "@xterm/xterm/css/xterm.css";
import "./styles.css";
import { createRoot } from "react-dom/client";
import { startShortcuts } from "./actions";
import { App } from "./App";
import { saveAll } from "./editor/documents";
import { call, connect, inDesktopApp, startupFolder } from "./host/api";
import { isMac } from "./host/platform";
import { languageOf, t } from "./i18n";
import { report, set, toast } from "./state";
import { openProject, startSync } from "./sync";

/** Saves what was typed in the last second before the window goes away. */
async function saveOnClose(): Promise<void> {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().onCloseRequested(async () => {
    await saveAll();
  });
}

async function start(): Promise<void> {
  startSync();
  startShortcuts();
  if (inDesktopApp) await saveOnClose();
  await connect();
  set({ settings: await call("settings.get", { system: languageOf("") }) });
  const folder = await startupFolder();
  if (folder) await openProject(folder).catch(report);
}

// Some things are drawn the way the system draws them, such as scroll bars.
document.documentElement.dataset.platform = isMac ? "mac" : "other";

const root = document.getElementById("root");
if (root) {
  start()
    .catch((e: unknown) => toast(t("error.unreachable", { message: e instanceof Error ? e.message : String(e) }), true))
    .finally(() => createRoot(root).render(<App />));
}
