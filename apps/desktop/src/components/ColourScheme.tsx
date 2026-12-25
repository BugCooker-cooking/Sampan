import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { Check, Pencil, RotateCcw } from "../icons";
import { contrast, effectiveMode, ink, isColour, properties, tokens, type Colours, type Mode, type Token } from "../palette";
import { useStore } from "../state";
import { presets, resolveColour, schemeOf, type Scheme } from "./schemes";
import { changePalette } from "./settingChanges";

function useMode(): Mode {
  const theme = useStore((s) => s.settings.theme);
  const [dark, setDark] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  useEffect(() => {
    const system = matchMedia("(prefers-color-scheme: dark)");
    const update = () => setDark(system.matches);
    update();
    system.addEventListener("change", update);
    return () => system.removeEventListener("change", update);
  }, []);
  return effectiveMode(theme, dark);
}

export const schemeNames = ["sampan", ...new Set([...presets("light"), ...presets("dark")].map(([name]) => name))] as const;
export const colourWords = [...schemeNames, "custom", "edit", ...tokens] as const;

export function ColourScheme() {
  const mode = useMode();
  return <Swatches key={mode} mode={mode} />;
}

function Swatches({ mode }: { mode: Mode }) {
  const t = useT();
  const { current, custom } = useStore((s) => s.settings.palettes[mode]);
  const [editing, edit] = useState(false);
  const [token, select] = useState<Token>("accent");
  const [defaults, setDefaults] = useState<Colours>({});
  const sample = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    // Same CSS as the light/dark thumbnails, independent of the current overrides.
    const css = getComputedStyle(sample.current!);
    const read = (prop: string) => css.getPropertyValue(prop).trim();
    const base: Colours = { background: read("--editor"), foreground: read("--text") };
    for (const k of tokens) base[k] ??= read(properties[k]);
    setDefaults(base);
  }, []);

  const chosen = schemeOf(mode, current);
  const options: [Scheme, Colours][] = [["sampan", {}], ...presets(mode)];
  if (Object.keys(custom).length || chosen === "custom") options.push(["custom", custom]);
  const use = (key: Scheme, colours: Colours) => {
    if (chosen !== key) changePalette[mode]({ current: colours, custom });
    if (key === "custom") edit(true);
  };
  const change = (next: string | undefined) => {
    const updated = { ...current };
    if (next) updated[token] = next;
    else delete updated[token];
    changePalette[mode]({ current: updated, custom: updated });
  };
  const colour = (k: Token) => resolveColour(k, current, defaults);
  const value = colour(token);
  const against: Token = token === "terminal" ? "terminalText" : token === "terminalText" ? "terminal"
    : token === "background" || token === "selection" ? "foreground" : "background";
  const ratio = contrast(value, colour(against));
  return <div className="scheme">
    <span hidden ref={sample} className={`mini ${mode}`} />
    <div className="form-row top">
      <span>{t("palette.palette")}</span>
      <div className="scheme-choices" role="group" aria-label={t("palette.palette")}>
        {options.map(([key, colours]) => {
          const swatch = (token: Token) => resolveColour(token, colours, defaults);
          const background = swatch("background");
          return <button key={key} type="button" className="scheme-swatch" data-scheme={key} aria-pressed={key === chosen}
            style={{ background, color: ink(swatch("foreground"), background) }} onClick={() => use(key, colours)}>
            {t(`palette.${key}`)}
            <span aria-hidden="true">
              {(["accent", "keyword", "string", "function"] as const).map((k) => <i key={k} style={{ background: swatch(k) }} />)}
              {key === chosen && <Check size={13} />}
            </span>
          </button>;
        })}
        <button type="button" className="settings-restore scheme-edit" aria-expanded={editing} onClick={() => edit(!editing)}>
          {editing ? <Check size={13} /> : <Pencil size={13} />}{t(editing ? "palette.done" : "palette.edit")}
        </button>
      </div>
    </div>
    {editing && <div className="scheme-tools">
      <div className="scheme-line">
        <select value={token} aria-label={t("palette.token")} onChange={(e) => select(e.target.value as Token)}>
          {tokens.map((k) => <option value={k} key={k}>{t(`palette.${k}`)}</option>)}
        </select>
        <ColourField key={token} token={token} value={value} change={change} />
        <button type="button" className="scheme-reset" disabled={!current[token]}
          title={t("palette.reset")} aria-label={t("palette.reset")} onClick={() => change(undefined)}><RotateCcw size={14} /></button>
        <span className={`scheme-contrast${ratio < 4.5 ? " low" : ""}`} role="status">
          {ratio < 4.5 && t("palette.low") + " "}{t("palette.contrast", { ratio: ratio.toFixed(1) + "∶1" })}
        </span>
      </div>
      <div className="scheme-note">
        <span>{t("palette.perMode", { mode: t(`settings.${mode}`) })}</span>
        <button className="settings-restore scheme-default" type="button" disabled={chosen === "sampan"} onClick={() => use("sampan", {})}>{t("settings.restore")}</button>
      </div>
    </div>}
  </div>;
}

function ColourField({ token, value, change }: { token: Token; value: string; change: (colour: string) => void }) {
  const t = useT();
  const [draft, setDraft] = useState<string | null>(null);
  const normalized = draft === null ? value : "#" + draft.trim().replace(/^#/, "");
  const valid = isColour(normalized);
  return <div className="scheme-field">
    <input type="color" value={value} aria-label={t(`palette.${token}`)} onChange={(e) => change(e.target.value)} />
    <input className="scheme-hex" value={draft ?? value.toUpperCase()} aria-label={t("palette.hex")}
      aria-invalid={!valid} title={t(valid ? "palette.hex" : "palette.badHex")} spellCheck={false}
      onFocus={(e) => e.currentTarget.select()} onBlur={() => setDraft(null)}
      onChange={(e) => {
        const raw = e.target.value;
        setDraft(raw);
        const candidate = "#" + raw.trim().replace(/^#/, "");
        if (isColour(candidate)) change(candidate.toLowerCase());
      }}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Enter" || (e.key === "Escape" && draft !== null)) {
          e.preventDefault();
          e.stopPropagation();
          if (e.key === "Escape" || valid) e.currentTarget.blur();
        }
      }} />
    {!valid && <span role="alert" className="scheme-invalid">{t("palette.badHex")}</span>}
  </div>;
}
