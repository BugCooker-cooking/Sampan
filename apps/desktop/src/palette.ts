// Only the selected colours are needed at startup. Presets live in the settings chunk.
export type Mode = "light" | "dark";
export const properties = {
  accent: "--accent", background: "--code-background", foreground: "--code-foreground",
  selection: "--selection", keyword: "--code-keyword", string: "--code-string", number: "--code-number",
  comment: "--code-comment", doc: "--code-doc", annotation: "--code-annotation", type: "--code-type",
  function: "--code-function", property: "--code-property", tag: "--code-tag",
  terminal: "--terminal-background", terminalText: "--terminal-foreground",
} as const;
export type Token = keyof typeof properties;
export type Colours = Partial<Record<Token, string>>;
export const tokens = Object.keys(properties) as Token[];

export function effectiveMode(theme: string, dark: boolean): Mode {
  return theme === "dark" || (theme !== "light" && dark) ? "dark" : "light";
}

export function isColour(value: string | undefined): value is string {
  return !!value && /^#[a-f\d]{6}$/i.test(value);
}

function luminance(hex: string) {
  const linear = (at: number) => {
    const n = parseInt(hex.slice(at, at + 2), 16) / 255;
    return n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(1) + 0.7152 * linear(3) + 0.0722 * linear(5);
}

export function contrast(a: string, b: string) {
  const x = luminance(a) + 0.05;
  const y = luminance(b) + 0.05;
  return Math.max(x, y) / Math.min(x, y);
}

// A custom accent may be exactly the colour of the settings panel. Leave
// fills as chosen, but move the ink towards black or white until legible.
function ink(accent: string, background: string): string {
  if (contrast(accent, background) >= 4.5) return accent;
  const end = contrast("#ffffff", background) >= 4.5 ? 255 : 0;
  const rgb = [1, 3, 5].map((at) => parseInt(accent.slice(at, at + 2), 16));
  for (let step = 1; step < 16; step++) {
    const value = "#" + rgb.map((c) => Math.round(c + (end - c) * step / 16).toString(16).padStart(2, "0")).join("");
    if (contrast(value, background) >= 4.5) return value;
  }
  return end ? "#ffffff" : "#000000";
}

export function paletteStyle(mode: Mode, colours: Colours = {}): Record<string, string> {
  const result: Record<string, string> = {};
  for (const token of tokens) {
    const value = colours[token];
    if (isColour(value)) result[properties[token]] = value;
  }
  const dark = mode === "dark";
  const accent = result["--accent"];
  if (accent) {
    const mix = (amount: number, base = "transparent") => `color-mix(in srgb, var(--accent) ${amount}%, ${base})`;
    result["--accent-fill"] = accent;
    result["--accent"] = ink(accent, dark ? "#242d3c" : "#edf2f8");
    result["--on-accent"] = contrast(accent, "#ffffff") >= 4.5 ? "#ffffff" : ink("#080d14", accent);
    result["--accent-soft"] = mix(55, dark ? "#121721" : "white");
    result["--chrome"] = mix(dark ? 6 : 8, dark ? "#10131a" : "white");
    result["--panel"] = mix(dark ? 5 : 3, dark ? "#161b23" : "white");
    result["--hover"] = mix(8, "var(--panel)");
    result["--selected"] = mix(dark ? 22 : 13, "var(--panel)");
    result["--ring"] = mix(25);
    result["--line"] = mix(dark ? 8 : 6);
    result["--use"] = mix(dark ? 16 : 12);
  }
  const chosen = accent ?? (dark ? "#83baff" : "#135fbe");
  const editor = result["--code-background"];
  if (editor) result["--code-accent"] = ink(chosen, editor);
  const terminal = result["--terminal-background"];
  if (terminal) result["--terminal-accent"] = ink(chosen, terminal);
  return result;
}

/** Only clean up the properties we overrode. Font settings share the same element. */
export function applyPalette(root: HTMLElement, mode: Mode, colours?: Colours) {
  root.dataset.theme = mode;
  const values = paletteStyle(mode, colours);
  for (const [key, value] of Object.entries(values)) root.style.setProperty(key, value);
  return () => { for (const key of Object.keys(values)) root.style.removeProperty(key); };
}
