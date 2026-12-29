import type { Settings } from "../bindings/Settings";
import { call } from "../host/api";
import { languageOf } from "../i18n";
import type { Mode } from "../palette";
import { get, report, set } from "../state";

let writers = 0;

/** Another project window may have added a recent project or changed a global
 * preference. Preserve local drafts and avoid reconfiguring the editor or PTY
 * just because a freshly deserialised settings object has a new identity. */
export async function refreshPreferences(): Promise<void> {
  if (writers) return;
  const before = get().settings;
  const latest = await call("settings.get", { system: languageOf("") });
  if (before !== get().settings || writers) return;
  const changes = Object.entries(latest).filter(([key, value]) =>
    JSON.stringify(value) !== JSON.stringify(before[key as keyof Settings]));
  if (changes.length) set({ settings: { ...before, ...Object.fromEntries(changes) } });
}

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
    writers++;
    while (pending) {
      const value = pending;
      pending = undefined;
      try { confirmed = read(await save(value)); }
      catch (error) { report(error); }
    }
    writers--;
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

export const changeWaiting = preference(
  (s) => s.waiting, (_, waiting) => ({ waiting }), (waiting) => call("settings.waiting", { waiting }),
);

export const changeUpdates = preference(
  (s) => s.updates, (_, updates) => ({ updates }), (updates) => call("settings.updates", { updates }),
);

const colours = (mode: Mode) => preference(
  (s) => s.palettes[mode],
  (s, palette) => ({ palettes: { ...s.palettes, [mode]: palette } }),
  (palette) => call("settings.palette", { mode, palette }),
);

export const changePalette = { light: colours("light"), dark: colours("dark") };
