import { tokens, type Colours, type Mode, type Token } from "../palette";

type Preset = Record<Exclude<Token, "terminal" | "terminalText">, string>;

/** Separate from palette.ts: only the settings window needs every preset. */
export const schemes = {
  light: {
    ink: {
      accent: "#393b40", background: "#f8f8f7", foreground: "#27292b", selection: "#d8dce0",
      keyword: "#5e428a", string: "#276341", number: "#8e4d1c", comment: "#626869", doc: "#466561",
      annotation: "#885126", type: "#075f69", function: "#285794", property: "#8e3d5e", tag: "#9c372c",
    },
    paper: {
      accent: "#8e480d", background: "#fff6df", foreground: "#392c1d", selection: "#f3d8a2",
      keyword: "#983b25", string: "#49611d", number: "#8c4615", comment: "#756447", doc: "#636732",
      annotation: "#835002", type: "#07605f", function: "#6a458a", property: "#9b3455", tag: "#a32e1a",
    },
    lilac: {
      accent: "#6542aa", background: "#f8f5ff", foreground: "#322943", selection: "#dfd2f9",
      keyword: "#73389d", string: "#126550", number: "#964328", comment: "#6e6380", doc: "#4b6479",
      annotation: "#8b4d12", type: "#086470", function: "#4746b0", property: "#a03571", tag: "#ac352c",
    },
    rose: {
      accent: "#a62f56", background: "#fff4f7", foreground: "#40252f", selection: "#f9cddc",
      keyword: "#a52b5a", string: "#26603b", number: "#9a4119", comment: "#79616c", doc: "#5c6665",
      annotation: "#8d4a03", type: "#09696f", function: "#64479f", property: "#923969", tag: "#ab3429",
    },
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
    black: {
      accent: "#ededed", background: "#000000", foreground: "#eeeeee", selection: "#3a3a3a",
      keyword: "#d6acff", string: "#9ee6ab", number: "#ffc37c", comment: "#999999", doc: "#90b9aa",
      annotation: "#e8d579", type: "#70dfd2", function: "#94caff", property: "#f6abcf", tag: "#ffa184",
    },
    graphite: {
      accent: "#ff9c80", background: "#222324", foreground: "#e3e3e3", selection: "#59433e",
      keyword: "#ff987d", string: "#a5d393", number: "#dfaff8", comment: "#a0a2a3", doc: "#94b8a8",
      annotation: "#edc88d", type: "#8edace", function: "#f1cf97", property: "#e6acbd", tag: "#ff9e8a",
    },
    amber: {
      accent: "#ffc369", background: "#241c14", foreground: "#f1e5d1", selection: "#604527",
      keyword: "#ff9d67", string: "#c4d98c", number: "#e6acdf", comment: "#b4a18a", doc: "#b3b787",
      annotation: "#ffdc89", type: "#88d4bf", function: "#ffcb76", property: "#f7ac9d", tag: "#fea478",
    },
    violet: {
      accent: "#c7afff", background: "#201a30", foreground: "#ece6fa", selection: "#504074",
      keyword: "#d0a5ff", string: "#95e1c2", number: "#ffbc95", comment: "#a99bbf", doc: "#b4b2d7",
      annotation: "#ebd391", type: "#86d6e1", function: "#bcbdff", property: "#f6a5d5", tag: "#ff9ca8",
    },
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

type BuiltIn = keyof typeof schemes.light | keyof typeof schemes.dark;
export type Scheme = "sampan" | BuiltIn | "custom";
export const presets = (mode: Mode) => Object.entries(schemes[mode]) as [BuiltIn, Preset][];

export function schemeOf(mode: Mode, current: Colours): Scheme {
  if (Object.keys(current).length === 0) return "sampan";
  for (const [key, colours] of presets(mode)) {
    if (tokens.every((k) => current[k]?.toLowerCase() === (colours as Colours)[k])) return key;
  }
  return "custom";
}

export function resolveColour(token: Token, values: Colours, defaults: Colours): string {
  if (token === "terminal" && !values.terminal) return resolveColour("background", values, defaults);
  if (token === "terminalText" && !values.terminalText) return resolveColour("foreground", values, defaults);
  return values[token] ?? defaults[token] ?? "#000000";
}
