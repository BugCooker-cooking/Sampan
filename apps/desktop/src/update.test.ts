import { afterEach, beforeEach, expect, test, vi } from "vitest";

const shell = vi.hoisted(() => ({
  check: vi.fn(), invoke: vi.fn(), call: vi.fn(), openProject: vi.fn(), closeProject: vi.fn(), mayCloseAll: vi.fn(),
  windows: [] as { label: string; close(): Promise<void>; setFocus(): Promise<void> }[],
}));
vi.mock("@tauri-apps/plugin-updater", () => ({ check: shell.check }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: shell.invoke, isTauri: () => true, Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }), getAllWindows: async () => [{ label: "main" }, ...shell.windows] }));
vi.mock("./host/api", () => ({ call: shell.call, inDesktopApp: true, HostFailure: class extends Error {} }));
vi.mock("./sync", () => ({ openProject: shell.openProject, closeProject: shell.closeProject }));
vi.mock("./editor/documents", () => ({ saveAll: async () => {}, mayCloseAll: shell.mayCloseAll }));
vi.mock("./localChat", () => ({ releaseDesktop: async () => true }));

const { t } = await import("./i18n");

const HOUR = 3_600_000;
const release = (version = "0.0.2") => ({ version, currentVersion: "0.0.1", body: "- 新东西", date: undefined, close: vi.fn(async () => {}), download: vi.fn(async (_: (event: unknown) => void) => {}), install: vi.fn(async () => {}) });

let kept: Map<string, string>;
beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
  kept = new Map();
  vi.stubGlobal("localStorage", { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) });
  vi.stubGlobal("window", new EventTarget());
  shell.windows = [];
  shell.invoke.mockReset().mockImplementation(async (command: string) => command === "can_update");
  shell.check.mockReset().mockResolvedValue(null);
  shell.openProject.mockReset().mockResolvedValue(undefined);
  shell.closeProject.mockReset().mockResolvedValue(true);
  shell.mayCloseAll.mockReset().mockResolvedValue(true);
  shell.call.mockReset().mockImplementation(async (method: string, { updates }: { updates?: unknown }) => {
    if (method === "app.info") return { version: "0.0.1" };
    if (method === "window.projects") return ["/other"];
    if (method === "settings.updates") return { ...(await import("./state")).get().settings, updates };
    return null;
  });
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

async function start() {
  const update = await import("./update");
  const state = await import("./state");
  await update.startUpdates();
  return { ...update, ...state, news: () => update.useUpdate.getState().news?.version };
}

test("asks once a day at most, and again sooner if there was no answer", async () => {
  const app = await start();
  expect(shell.check).not.toHaveBeenCalled();
  shell.check.mockRejectedValueOnce(new Error("offline"));
  await vi.advanceTimersByTimeAsync(20_000);
  expect(shell.check).toHaveBeenCalledTimes(1);
  expect(app.get().toasts).toEqual([]);
  shell.check.mockResolvedValue(release());
  await vi.advanceTimersByTimeAsync(2 * HOUR);
  expect(shell.check).toHaveBeenCalledTimes(2);
  expect(app.news()).toBe("0.0.2");
  await vi.advanceTimersByTimeAsync(20 * HOUR);
  expect(shell.check).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(5 * HOUR);
  expect(shell.check).toHaveBeenCalledTimes(3);
});

test("never asks by itself when that is switched off, or when the copy cannot replace itself", async () => {
  const { set } = await import("./state");
  set((s) => ({ settings: { ...s.settings, updates: { automatic: false, skipped: "" } } }));
  const app = await start();
  await vi.advanceTimersByTimeAsync(50 * HOUR);
  expect(shell.check).not.toHaveBeenCalled();
  shell.check.mockResolvedValue(release());
  expect(await app.checkForUpdate()).toMatchObject({ version: "0.0.2", notes: "- 新东西" });

  vi.resetModules();
  shell.check.mockClear();
  shell.invoke.mockResolvedValue(false);
  const own = await start();
  await vi.advanceTimersByTimeAsync(50 * HOUR);
  expect(own.useUpdate.getState().isPossible).toBe(false);
  expect(shell.check).not.toHaveBeenCalled();
});

test("another window and the next start know what was found, until the app is newer itself", async () => {
  shell.check.mockResolvedValue(release());
  await (await start()).checkForUpdate();
  vi.resetModules();
  expect((await start()).news()).toBe("0.0.2");
  vi.resetModules();
  shell.call.mockImplementation(async () => ({ version: "0.0.2" }));
  expect((await start()).news()).toBeUndefined();
});

test("a skipped version stays away until there is a later one, or until somebody asks", async () => {
  shell.check.mockResolvedValue(release());
  const app = await start();
  await vi.advanceTimersByTimeAsync(20_000);
  app.skipUpdate();
  await vi.advanceTimersByTimeAsync(25 * HOUR);
  expect(shell.check).toHaveBeenCalledTimes(2);
  expect(app.news()).toBeUndefined();
  shell.check.mockResolvedValue(release("0.0.3"));
  await vi.advanceTimersByTimeAsync(25 * HOUR);
  expect(app.news()).toBe("0.0.3");
  app.skipUpdate();
  await app.checkForUpdate();
  expect(app.news()).toBe("0.0.3");
  expect(app.get().settings.updates.skipped).toBe("");
});

test("counts what arrives, and can try again after a failure", async () => {
  const next = release();
  shell.check.mockResolvedValue(next);
  const app = await start();
  await app.checkForUpdate();
  next.download.mockRejectedValueOnce("error decoding response body");
  await app.loadUpdate();
  expect(app.useUpdate.getState()).toMatchObject({ stage: "news", failure: t("update.offline") });
  next.download.mockImplementationOnce(async (tell) => {
    tell({ event: "Started", data: { contentLength: 100 } });
    tell({ event: "Progress", data: { chunkLength: 30 } });
    tell({ event: "Progress", data: { chunkLength: 70 } });
    tell({ event: "Finished" });
  });
  await app.loadUpdate();
  expect(app.useUpdate.getState()).toMatchObject({ stage: "ready", failure: null, received: 100, total: 100 });
});

test("says in plain words why it did not work", async () => {
  const { reasonOf } = await import("./update");
  expect(reasonOf("error sending request for url (https://github.com/)")).toBe(t("update.offline"));
  expect(reasonOf("The signature verification failed")).toBe(t("update.forged"));
  expect(reasonOf(new Error("No space left on device (os error 28)"))).toBe("No space left on device (os error 28)");
});

/** Found and downloaded, with a project here and one in another window. */
async function ready(closes = true) {
  const next = release();
  shell.check.mockResolvedValue(next);
  const app = await start();
  await app.checkForUpdate();
  await app.loadUpdate();
  app.set({ project: { root: "/here" } as never });
  shell.closeProject.mockImplementation(async () => { app.set({ project: null }); return true; });
  const other = { label: "project-1", close: vi.fn(async () => { if (closes) shell.windows = []; }), setFocus: vi.fn(async () => {}) };
  shell.windows = [other];
  return { ...app, next, other };
}

test("closes every window, installs, and opens the same projects after the restart", async () => {
  const app = await ready();
  await app.restartIntoUpdate();
  expect(app.other.close).toHaveBeenCalledOnce();
  expect(app.next.install).toHaveBeenCalledOnce();
  expect(shell.invoke).toHaveBeenLastCalledWith("restart");
  vi.resetModules();
  const { projectsToReopen } = await import("./update");
  expect(projectsToReopen()).toEqual(["/here", "/other"]);
  expect(projectsToReopen()).toEqual([]);
});

test("nothing is closed or installed while a file here cannot be saved", async () => {
  const app = await ready();
  shell.mayCloseAll.mockResolvedValue(false);
  await app.restartIntoUpdate();
  expect(app.other.close).not.toHaveBeenCalled();
  expect(app.next.install).not.toHaveBeenCalled();
  expect(app.useUpdate.getState().stage).toBe("ready");
});

test("a window that cannot close keeps the old version running and comes to the front", async () => {
  const app = await ready(false);
  const leaving = app.restartIntoUpdate();
  await vi.advanceTimersByTimeAsync(9000);
  await leaving;
  expect(app.other.setFocus).toHaveBeenCalledOnce();
  expect(app.next.install).not.toHaveBeenCalled();
  expect(shell.closeProject).not.toHaveBeenCalled();
  expect(app.useUpdate.getState()).toMatchObject({ stage: "ready", failure: expect.any(String) });
});

test("the projects come back if the new version cannot be installed", async () => {
  const app = await ready();
  shell.call.mockImplementation(async (method: string) => (method === "window.projects" ? (shell.windows.length ? ["/other"] : []) : null));
  app.next.install.mockRejectedValue("no permission");
  await app.restartIntoUpdate();
  expect(shell.openProject.mock.calls).toEqual([["/here"], ["/other"]]);
  expect(app.useUpdate.getState()).toMatchObject({ stage: "ready", failure: "no permission" });
  expect(app.projectsToReopen()).toEqual([]);
});
