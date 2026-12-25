import { afterEach, expect, it, vi } from "vitest";
import type { Settings } from "../bindings/Settings";
import { call } from "../host/api";
import { get, set } from "../state";
import { appearance, changeLook, changePalette, refreshPreferences } from "./settingChanges";

vi.mock(import("../host/api"), async (original) => ({ ...await original(), call: vi.fn() }));
const send = vi.mocked(call);
const { settings } = get();
afterEach(() => {
  send.mockReset();
  set({ settings, toasts: [] });
});

it("merges rapid edits and rolls a failed save back to the last successful value", async () => {
  let finish!: (settings: Settings) => void;
  send.mockReturnValueOnce(new Promise<Settings>((done) => { finish = done; }))
    .mockRejectedValueOnce(new Error("read only"));
  appearance({ theme: "dark" });
  appearance({ language: "en" });
  appearance({ theme: "light" });
  expect(get().settings).toMatchObject({ theme: "light", language: "en" });
  expect(send).toHaveBeenCalledTimes(1);
  finish({ ...settings, theme: "dark" });
  await vi.waitFor(() => expect(get().toasts.at(-1)?.bad).toBe(true));
  expect(send).toHaveBeenLastCalledWith("settings.appearance", { theme: "light", language: "en" });
  expect(get().settings).toMatchObject({ theme: "dark", language: settings.language });
});

it("ignores stale fields in a response for a different group", async () => {
  let finish!: (s: Settings) => void;
  const editor = { ...settings.editor, fontSize: 18 };
  const light = { current: { accent: "#abc123" }, custom: {} };
  send.mockReturnValueOnce(new Promise<Settings>((done) => { finish = done; }))
    .mockResolvedValueOnce({ ...settings, palettes: { ...settings.palettes, light } });
  changeLook({ fontSize: 17 });
  changePalette.light(light);
  expect(send).toHaveBeenCalledTimes(2);
  finish({ ...settings, editor });
  await vi.waitFor(() => expect(get().settings.editor.fontSize).toBe(18));
  expect(get().settings.palettes.light).toEqual(light);
});


it("picks up another window's recent projects without reconfiguring the editor", async () => {
  const recent = ["C:/Projects/second", "C:/Projects/first"];
  send.mockResolvedValueOnce({ ...structuredClone(settings), recent, language: "en" });
  await refreshPreferences();
  expect(get().settings.recent).toEqual(recent);
  expect(get().settings.language).toBe("en");
  expect(get().settings.editor).toBe(settings.editor);
  expect(get().settings.palettes).toBe(settings.palettes);
});

it("a late focus refresh never undoes a preference changed in this window", async () => {
  let finish!: (settings: Settings) => void;
  let confirm!: (settings: Settings) => void;
  send.mockReturnValueOnce(new Promise<Settings>((done) => { finish = done; }))
    .mockReturnValueOnce(new Promise<Settings>((done) => { confirm = done; }));
  const refreshing = refreshPreferences();
  appearance({ theme: "dark" });
  await refreshPreferences();
  expect(send).toHaveBeenCalledTimes(2);
  finish({ ...settings, theme: "light" });
  await refreshing;
  expect(get().settings.theme).toBe("dark");
  confirm({ ...settings, theme: "dark" });
  await Promise.resolve();
});
