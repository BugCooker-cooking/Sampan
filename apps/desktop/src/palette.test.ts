import { describe, expect, it } from "vitest";
import { contrast, effectiveMode, isColour, paletteStyle, tokens, type Colours } from "./palette";
import { resolveColour, schemeOf, schemes } from "./components/schemes";

describe("workbench colours", () => {
  it("follows the system only for the automatic mode", () => {
    expect(effectiveMode("light", true)).toBe("light");
    expect(effectiveMode("dark", false)).toBe("dark");
    expect(effectiveMode("", false)).toBe("light");
    expect(effectiveMode("system", true)).toBe("dark");
  });

  it("allows only opaque hexadecimal colours in the expected roles", () => {
    expect(isColour("#fefEfE")).toBe(true);
    const values = JSON.parse('{"accent":"var(--other)","tag":"#fff","--editor":"red","property":"#abbcddee","comment":"#336699","__proto__":"#000000"}');
    expect(paletteStyle("dark", values)).toEqual({ "--code-comment": "#336699" });
    expect(paletteStyle("light")).toEqual({});
    expect(paletteStyle("light", { accent: "#fefefe" })["--on-accent"]).toBe("#080d14");
    expect(paletteStyle("dark", { accent: "#111111" })["--on-accent"]).toBe("#ffffff");
  });

  it("keeps navigation, button labels and carets legible without rewriting the chosen fill", () => {
    for (const mode of ["light", "dark"] as const) {
      const panel = mode === "light" ? "#ebedf4" : "#2a2c37";
      for (const accent of ["#ffffff", "#000000", "#777777", "#00ff00", "#101729", "#c2c1ef", "#bb4110"]) {
        const style = paletteStyle(mode, { accent, background: accent, terminal: accent });
        expect(style["--accent-fill"]).toBe(accent);
        expect(contrast(style["--accent"]!, panel)).toBeGreaterThanOrEqual(4.5);
        for (const key of ["--on-accent", "--code-accent", "--terminal-accent"]) {
          expect(contrast(style[key]!, accent)).toBeGreaterThanOrEqual(4.5);
        }
      }
      for (const preset of Object.values(schemes[mode])) {
        expect(paletteStyle(mode, preset)["--accent"]).toBe(preset.accent);
      }
    }
  });

  it("uses pure black throughout the workbench and keeps it after customising the syntax", () => {
    for (const colours of [schemes.dark.black, { ...schemes.dark.black, keyword: "#ffffff" }]) {
      const values = paletteStyle("dark", colours);
      for (const key of ["--chrome", "--editor", "--panel", "--code-background"]) {
        expect(values[key], key).toBe("#000000");
      }
      expect(resolveColour("terminal", colours, {})).toBe("#000000");
      expect(contrast(values["--text"]!, values["--panel"]!)).toBeGreaterThan(12);
    }
  });

  it("themes the workbench without letting a custom editor colour invert the UI", () => {
    for (const mode of ["light", "dark"] as const) {
      const opposite = mode === "dark" ? "#ffffff" : "#000000";
      const values = paletteStyle(mode, { background: opposite, foreground: opposite });
      expect(values["--code-background"]).toBe(opposite);
      expect(values["--editor"]).toBeUndefined();
      expect(values["--text"]).toBeUndefined();
      for (const preset of Object.values(schemes[mode])) {
        const style = paletteStyle(mode, preset);
        expect(style["--editor"]).toBe(preset.background);
        expect(style["--text"]).toBe(preset.foreground);
        expect(style["--raised"]).toBeDefined();
      }
    }
  });

  it("recognises a preset after a round-trip, even with keys sorted by the host", () => {
    for (const mode of ["light", "dark"] as const) {
      for (const [name, colours] of Object.entries(schemes[mode])) {
        expect(schemeOf(mode, Object.fromEntries(Object.entries(colours).reverse()))).toBe(name);
        expect(schemeOf(mode, { ...colours, terminal: "#444444" })).toBe("custom");
      }
      expect(schemeOf(mode, {})).toBe("sampan");
    }
  });

  it("keeps text legible in every preset and inherits terminal colours until overridden", () => {
    expect(contrast("#000000", "#ffffff")).toBe(21);
    for (const mode of ["light", "dark"] as const) {
      for (const [name, colours] of Object.entries(schemes[mode])) {
        for (const token of tokens) {
          if (token === "background" || token === "selection" || token === "terminal") continue;
          const value = resolveColour(token, colours, {});
          expect(contrast(value, colours.background), [mode, name, token].join(" ")).toBeGreaterThanOrEqual(4.5);
        }
        expect(resolveColour("terminal", colours, {})).toBe(colours.background);
        expect(resolveColour("terminalText", colours, {})).toBe(colours.foreground);
      }
    }
    const custom: Colours = { terminal: "#121212", background: "#140e11" };
    expect(resolveColour("terminal", custom, {})).toBe("#121212");
  });

  it("keeps the default look legible wherever a colour is used for text", async () => {
    // Tests leave style sheets out, so this one reads the file.
    const { readFileSync } = await import("node:fs" as string);
    const css: string = readFileSync(new URL("styles.css", import.meta.url), "utf8");
    const block = (selector: string) => {
      const from = css.indexOf(selector);
      const body = css.slice(css.indexOf("{", from) + 1, css.indexOf("}", from));
      return Object.fromEntries([...body.matchAll(/(--[\w-]+): ([^;]+);/g)].map(([, name, value]) => [name!, value!]));
    };
    const light = block(":root, .mini.light {");
    const looks = { light, dark: { ...light, ...block(':root[data-theme="dark"], .mini.dark {') } };
    const everywhere = ["chrome", "panel", "editor", "raised"];
    const on: Record<string, string[]> = {
      text: [...everywhere, "hover", "selected", "selection", "match", "found"], muted: [...everywhere, "hover", "selected"], faint: everywhere,
      accent: [...everywhere, "hover", "selected"], good: [...everywhere, "good-soft"], warn: [...everywhere, "warn-soft"], bad: [...everywhere, "bad-soft"],
      modified: ["panel"], added: ["panel"], new: ["panel"],
    };
    for (const role of ["keyword", "string", "number", "comment", "doc", "annotation", "type", "function", "tag", "property"]) on[`code-${role}`] = ["editor"];
    for (const [name, look] of Object.entries(looks)) {
      for (const [colour, grounds] of Object.entries(on)) for (const ground of grounds) {
        expect(contrast(look[`--${colour}`]!, look[`--${ground}`]!), `${name}: ${colour} on ${ground}`).toBeGreaterThanOrEqual(4.5);
      }
      expect(contrast(look["--on-accent"]!, look["--accent-fill"]!), `${name}: buttons`).toBeGreaterThanOrEqual(4.5);
    }
  });
});
