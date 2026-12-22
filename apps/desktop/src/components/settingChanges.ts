import type { Settings } from "../bindings/Settings";
import { call } from "../host/api";
import type { Mode } from "../palette";
import { get, report, set } from "../state";

// The host may handle RPCs out of order. Keep one writer per independent
// preference group, even when the user closes or reopens the settings UI.
function preference<T extends object>(
  read: (settings: Settings) => T,
  patch: (settings: Settings, value: T) => Partial<Settings>,
  save: (value: T) => Promise<Settings>,
) {
  let pending: T | undefined;
  let busy = false;
  const display = (value: T) => set(({ settings }) => ({ settings: { ...settings, ...patch(settings, value) } }));
  const flush = async (confirmed: T) => {
    busy = true;
    while (pending) {
      const value = pending;
      pending = undefined;
      try { confirmed = read(await save(value)); }
      catch (error) { report(error); }
    }
    busy = false;
    display(confirmed);
  };
  return (change: Partial<T>) => {
    const previous = read(get().settings);
    pending = { ...previous, ...change };
    display(pending);
    if (!busy) void flush(previous);
  };
}

export const appearance = preference(
  ({ theme, language }) => ({ theme, language }),
  (_, value) => value,
  (value) => call("settings.appearance", value),
);

export const changeLook = preference(
  (s) => s.editor, (_, editor) => ({ editor }), (editor) => call("settings.editor", { editor }),
);

export const changeMaven = preference(
  (s) => s.maven, (_, maven) => ({ maven }), (maven) => call("settings.maven", { maven }),
);

export const changeGradle = preference(
  (s) => s.gradle, (_, gradle) => ({ gradle }), (gradle) => call("settings.gradle", { gradle }),
);

const colours = (mode: Mode) => preference(
  (s) => s.palettes[mode],
  (s, palette) => ({ palettes: { ...s.palettes, [mode]: palette } }),
  (palette) => call("settings.palette", { mode, palette }),
);

export const changePalette = { light: colours("light"), dark: colours("dark") };
