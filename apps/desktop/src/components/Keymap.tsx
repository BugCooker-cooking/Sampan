import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { actions, type Action } from "../actions";
import { call } from "../host/api";
import { isMac } from "../host/platform";
import { useT } from "../i18n";
import { RotateCcw } from "../icons";
import { combination, DoubleModifier, inputMethodKey } from "../keys";
import { keysOf, shortcut, standardKeys, written } from "../shortcuts";
import { get, report, set, useStore } from "../state";
import { IconButton } from "./common";

async function saveKeys(keymap: Record<string, string>) {
  const settings = await call("settings.keymap", { keymap });
  set((s) => ({ settings: { ...s.settings, keymap: settings.keymap } }));
}

export function ResetKeymap() {
  const t = useT();
  const changed = useStore((s) => Object.keys(s.settings.keymap).length);
  return !!changed && <button type="button" className="link reset-keys" onClick={() => void saveKeys({}).catch(report)}>{t("keymap.all")}</button>;
}

const reserved = new Set(["Mod+C", "Mod+X", "Mod+V", "Mod+A", "Mod+Z", "Mod+Shift+Z", "Mod+Tab", "Mod+Space", "Alt+Tab", isMac ? "Mod+Q" : "Alt+F4"]);

export function Binding({ action }: { action: Action }) {
  const t = useT();
  const [edit, editing] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const recording = useRef(false);
  const taps = useRef<DoubleModifier | null>(null);
  useLayoutEffect(() => {
    if (recording.current && !edit) trigger.current?.focus({ preventScroll: true });
    recording.current = edit;
  }, [edit]);
  const [draft, change] = useState<string | null>(null);
  const [invalid, warn] = useState(false);
  const { id } = action;
  const customized = useStore((s) => s.settings.keymap[id] !== undefined);
  const start = (initial: string | null = null) => {
    taps.current = new DoubleModifier();
    change(initial);
    editing(true);
    warn(false);
  };
  const reset = draft === "" && !invalid;
  const next = reset ? standardKeys(id) : draft ? [draft] : [];
  // Built-in defaults can overlap in different focus contexts.
  const clashes = edit ? actions.filter((a) => a.id !== id && next.some((key) => keysOf(a.id).includes(key)
    && !(reset && standardKeys(a.id).includes(key)))) : [];
  const use = async (remove = false) => {
    const updated = { ...get().settings.keymap };
    if (remove) updated[id] = "";
    else {
      if (reset) delete updated[id];
      else if (draft) updated[id] = draft;
      for (const other of clashes) updated[other.id] = keysOf(other.id).filter((k) => !next.includes(k)).join(" ");
    }
    await saveKeys(updated);
    editing(false);
  };
  const record = (e: KeyboardEvent) => {
    const double = taps.current?.read(e.nativeEvent);
    if (inputMethodKey(e.nativeEvent) || (!double && e.type === "keyup")) return;
    if (e.key === "Tab" && !e.metaKey && !e.ctrlKey && !e.altKey) return;
    e.stopPropagation();
    e.preventDefault();
    if (e.key === "Escape") return editing(false);
    if (double) {
      warn(false);
      change(double);
      return;
    }
    if (e.repeat || /^(Control|Meta|Shift|Alt)/.test(e.code)) return;
    const key = combination(e.nativeEvent);
    const allowed = !reserved.has(key) && /^(?:[a-zA-Z0-9]+\+)*[a-zA-Z0-9]+$/.test(key)
      && (/^F\d+$/.test(e.code) || e.ctrlKey || e.altKey || (isMac && e.metaKey));
    warn(!allowed);
    change(allowed ? key : null);
  };
  const names = keysOf(id).map((key) => written(key)).join(" / ") || shortcut(id);
  const title = t(action.title);
  return <div className={`keymap-row${edit ? " recording" : ""}`} data-binding={id}>
    <span>{title}</span>
    {!edit ? <div className="tools">
      {customized && <IconButton icon={RotateCcw} label={t("keymap.reset")} onClick={() => start("")} />}
      <button type="button" ref={trigger} className={`key-edit${customized ? " custom" : ""}`} aria-label={t("keymap.edit", { title })} onClick={() => start()}>
        {names ? <kbd>{names}</kbd> : t("keymap.noKey")}
      </button>
    </div> : <div className="record-key" onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); editing(false); } }}>
      <button type="button" className="key-capture" autoFocus onKeyDown={record} onKeyUp={record}
        onBlur={() => taps.current?.reset()} onPointerDown={() => taps.current?.reset()}>
        {reset ? t("keymap.reset") : draft ? written(draft) : t("runAnything.record")}
      </button>
      {(invalid || clashes.length > 0) && <small role="status">{invalid ? t("keymap.blocked") : t("keymap.conflict", {names: clashes.map((a) => t(a.title)).join(", ")})}</small>}
      <div className="tools">
        {!!names && <button type="button" className="link" onClick={() => void use(true).catch(report)}>{t("keymap.remove")}</button>}
        <button type="button" className="button small" onClick={() => editing(false)}>{t("prompt.cancel")}</button>
        <button type="button" className="button primary small" disabled={draft === null} onClick={() => void use().catch(report)}>{t(clashes.length ? "keymap.replace" : "keymap.use")}</button>
      </div>
    </div>}
  </div>;
}
