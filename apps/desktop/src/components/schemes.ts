import { tokens, type Colours, type Mode, type Token } from "../palette";

type Preset = Record<Exclude<Token, "terminal" | "terminalText">, string>;

/** Separate from palette.ts: only the settings window needs every preset. */
export const schemes = {
  light: {
    pine: {
      accent: "#147350", background: "#f8fcf8", foreground: "#20372e", selection: "#bce8d7",
      keyword: "#814192", string: "#286536", number: "#98500f", comment: "#546e63", doc: "#406e59",
      annotation: "#975018", type: "#006b64", function: "#195aa3", property: "#963869", tag: "#9d402e",
    },
    lagoon: {
      accent: "#006b89", background: "#f5fafd", foreground: "#1a3045", selection: "#b9e4f1",
      keyword: "#7143a5", string: "#056553", number: "#964308", comment: "#536d83", doc: "#3d6e73",
      annotation: "#835412", type: "#006a7a", function: "#0b56a8", property: "#94416b", tag: "#ae3920",
    },
    dusk: {
      accent: "#99415c", background: "#fffbf5", foreground: "#392832", selection: "#f7d5d6",
      keyword: "#913859", string: "#39652b", number: "#9c460e", comment: "#78645c", doc: "#6f634d",
      annotation: "#88560b", type: "#076a70", function: "#6148a2", property: "#864479", tag: "#a53a1a",
    },
  },
  dark: {
    pine: {
      accent: "#6bd5aa", background: "#11201e", foreground: "#d9ede4", selection: "#245b4c",
      keyword: "#d3abff", string: "#a4dc96", number: "#f8be80", comment: "#8ba99e", doc: "#92bda7",
      annotation: "#f0cb85", type: "#68dec9", function: "#8dbef6", property: "#f7a7ba", tag: "#f7ad8c",
    },
    lagoon: {
      accent: "#5ed5e6", background: "#10202f", foreground: "#e2f1f7", selection: "#1c5064",
      keyword: "#c2acff", string: "#94e2b4", number: "#fbc38e", comment: "#86a6bd", doc: "#8ab7c1",
      annotation: "#f7c876", type: "#63d8de", function: "#93c5ff", property: "#e9a8ce", tag: "#ffb292",
    },
    dusk: {
      accent: "#f9a4b6", background: "#281d29", foreground: "#faece5", selection: "#644057",
      keyword: "#ffa5bd", string: "#bcda97", number: "#ffba82", comment: "#b399a7", doc: "#ccaf9e",
      annotation: "#f4ce94", type: "#7ed9cf", function: "#c4b3ff", property: "#f1aee1", tag: "#ffae82",
    },
  },
} satisfies Record<Mode, Record<string, Preset>>;

export const presets = ["sampan", "pine", "lagoon", "dusk"] as const;
export type Scheme = typeof presets[number] | "custom";

export function schemeOf(mode: Mode, current: Colours): Scheme {
  if (Object.keys(current).length === 0) return "sampan";
  for (const [key, colours] of Object.entries(schemes[mode])) {
    if (tokens.every((k) => current[k]?.toLowerCase() === (colours as Colours)[k])) return key as Scheme;
  }
  return "custom";
}

export function resolveColour(token: Token, values: Colours, defaults: Colours): string {
  if (token === "terminal" && !values.terminal) return resolveColour("background", values, defaults);
  if (token === "terminalText" && !values.terminalText) return resolveColour("foreground", values, defaults);
  return values[token] ?? defaults[token] ?? "#000000";
}
