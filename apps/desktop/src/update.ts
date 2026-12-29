// Keeps the desktop app up to date. Every release on GitHub carries a small
// file that says what is new. Nothing is downloaded or installed before the
// user asks for it, and everything that is open is saved first.
import { invoke } from "@tauri-apps/api/core";
import type { Window } from "@tauri-apps/api/window";
import type { Update } from "@tauri-apps/plugin-updater";
import { create } from "zustand";
import { changeUpdates } from "./components/settingChanges";
import { mayCloseAll, saveAll } from "./editor/documents";
import { call, inDesktopApp } from "./host/api";
import { isMac } from "./host/platform";
import { t } from "./i18n";
import { releaseDesktop } from "./localChat";
import { get, report, set } from "./state";
import { closeProject, openProject } from "./sync";

export interface News {
  version: string;
  notes: string;
  /** When it was published, if the release says so. */
  date: string | null;
}

/** What is known is kept for the other windows, and for the next start. */
interface Remembered extends News {
  /** The version of the app that asked. After an update this is old news. */
  from: string;
}

export const useUpdate = create<{
  /** This copy can replace itself: it is a release, and carries the key to check the next one with. */
  isPossible: boolean;
  news: News | null;
  /** `ready`: it is downloaded, and waits for the user to restart. */
  stage: "news" | "loading" | "ready" | "leaving";
  received: number;
  /** Unknown if the server does not say it. */
  total: number | null;
  isChecking: boolean;
  /** Why it could not be downloaded or installed. */
  failure: string | null;
}>()(() => ({ isPossible: false, news: null, stage: "news", received: 0, total: null, isChecking: false, failure: null }));

export const releasesPage = "https://github.com/BugCooker-cooking/Sampan/releases";

const NEWS = "update.news", DUE = "update.due", REOPEN = "update.reopen";
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/** The first look waits until the project is open. */
const SETTLE = 20_000;

let found: Update | null = null;

/** Why it did not work, for people. The library speaks of response bodies. */
export function reasonOf(error: unknown): string {
  const words = error instanceof Error ? error.message : String(error);
  if (/signature/i.test(words)) return t("update.forged");
  if (/error sending request|error decoding response body|timed out|connection/i.test(words)) return t("update.offline");
  return words;
}

function remembered(): News | null {
  try {
    const { from, ...news } = JSON.parse(localStorage.getItem(NEWS) ?? "null") as Remembered;
    return from === get().info?.version && news.version !== get().settings.updates.skipped ? news : null;
  } catch { return null; }
}

/** Asks GitHub for the latest release. Says what is new, `null` if nothing is. */
async function look(): Promise<News | null> {
  // The other windows need not ask as well. After a failure it is worth trying again soon.
  localStorage.setItem(DUE, String(Date.now() + HOUR));
  const { check } = await import("@tauri-apps/plugin-updater");
  const update = await check({ timeout: 20_000 });
  localStorage.setItem(DUE, String(Date.now() + DAY));
  if (useUpdate.getState().stage === "news") {
    void found?.close().catch(() => {});
    found = update;
  }
  if (!update) {
    localStorage.removeItem(NEWS);
    return null;
  }
  const news: News = { version: update.version, notes: update.body ?? "", date: update.date ?? null };
  localStorage.setItem(NEWS, JSON.stringify({ ...news, from: update.currentVersion } satisfies Remembered));
  return news;
}

async function lookQuietly(): Promise<void> {
  if (!get().settings.updates.automatic || useUpdate.getState().stage !== "news" || Date.now() < Number(localStorage.getItem(DUE) ?? 0)) return;
  // Nobody asked for this, so nobody needs to hear that there is no network.
  const news = await look().catch(() => undefined);
  if (news !== undefined) useUpdate.setState({ news: news?.version === get().settings.updates.skipped ? null : news });
}

/** The user wants to know. This also brings back a version that was skipped. */
export async function checkForUpdate(): Promise<News | null> {
  useUpdate.setState({ isChecking: true });
  try {
    const news = await look();
    if (news && news.version === get().settings.updates.skipped) changeUpdates({ skipped: "" });
    if (useUpdate.getState().stage === "news") useUpdate.setState({ news, failure: null });
    return news;
  } finally {
    useUpdate.setState({ isChecking: false });
  }
}

export function skipUpdate(): void {
  const { news } = useUpdate.getState();
  if (news) changeUpdates({ skipped: news.version });
  useUpdate.setState({ news: null });
}

export async function loadUpdate(): Promise<void> {
  if (useUpdate.getState().stage !== "news") return;
  useUpdate.setState({ stage: "loading", received: 0, total: null, failure: null });
  try {
    if (!found) {
      const { check } = await import("@tauri-apps/plugin-updater");
      found = await check({ timeout: 20_000 });
    }
    // It may have been withdrawn since somebody last asked.
    if (!found) return useUpdate.setState({ stage: "news", news: null });
    await found.download((event) => {
      if (event.event === "Started") useUpdate.setState({ total: event.data.contentLength ?? null });
      else if (event.event === "Progress") useUpdate.setState((s) => ({ received: s.received + event.data.chunkLength }));
    });
    useUpdate.setState({ stage: "ready" });
  } catch (error) {
    useUpdate.setState({ stage: "news", failure: reasonOf(error) });
  }
}

/** Every other window saves and closes in its own way. The answer is one that could not. */
async function closeOthers(): Promise<Window | undefined> {
  const { getAllWindows, getCurrentWindow } = await import("@tauri-apps/api/window");
  const here = getCurrentWindow().label;
  const others = async () => (await getAllWindows()).filter((window) => window.label !== here);
  for (const window of await others()) await window.close();
  for (let waited = 0; waited < 8000; waited += 100) {
    if (!(await others()).length) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return (await others())[0];
}

/** Saves everything, installs the new version and starts it with the same projects. */
export async function restartIntoUpdate(): Promise<void> {
  if (!found || useUpdate.getState().stage !== "ready") return;
  useUpdate.setState({ stage: "leaving", failure: null });
  const here = get().project?.root;
  const elsewhere = () => call("window.projects", {}).catch(() => []);
  const folders = [...(here ? [here] : []), ...await elsewhere()];
  const reopen = async () => {
    localStorage.removeItem(REOPEN);
    const open = [get().project?.root, ...await elsewhere()];
    for (const folder of folders) if (!open.includes(folder)) await openProject(folder);
  };
  try {
    await saveAll();
    if (!(await mayCloseAll())) return useUpdate.setState({ stage: "ready" });
    const busy = await closeOthers();
    if (busy) {
      await reopen();
      await busy.setFocus();
      throw new Error(t("update.busy"));
    }
    if (!(await releaseDesktop()) && !isMac) throw new Error(t("local.closeFailed"));
    if (get().project && !(await closeProject())) throw new Error(t("update.busy"));
    localStorage.setItem(REOPEN, JSON.stringify(folders));
    set({ dialog: { kind: "update" } });
    // On Windows the installer takes over here, and starts the app when it is done.
    await found.install();
    await invoke("restart");
  } catch (error) {
    useUpdate.setState({ stage: "ready", failure: reasonOf(error) });
    await reopen().catch(report);
  }
}

/** The projects that were open before the update. They are only told once. */
export function projectsToReopen(): string[] {
  const kept = localStorage.getItem(REOPEN);
  if (!kept) return [];
  localStorage.removeItem(REOPEN);
  try { return (JSON.parse(kept) as unknown[]).filter((path) => typeof path === "string"); } catch { return []; }
}

/** Looks for a new version now and then, as long as the user has not switched it off. */
export async function startUpdates(): Promise<void> {
  if (!inDesktopApp || !(await invoke<boolean>("can_update"))) return;
  useUpdate.setState({ isPossible: true });
  // Another window may have found one, or the user may have skipped it there.
  const recall = () => { if (useUpdate.getState().stage === "news") useUpdate.setState({ news: remembered() }); };
  if (!get().info) set({ info: await call("app.info", {}) });
  recall();
  window.addEventListener("focus", recall);
  setTimeout(() => void lookQuietly(), SETTLE);
  setInterval(() => void lookQuietly(), HOUR);
}
