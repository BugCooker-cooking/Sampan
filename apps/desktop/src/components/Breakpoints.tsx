// What breakpoints do: next to the line, and in a list of all of them.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Copy, Trash2, X, Zap } from "lucide-react";
import type { Breakpoint } from "../bindings/Breakpoint";
import type { ExceptionRule } from "../bindings/ExceptionRule";
import { shortcut } from "../actions";
import { attach, changeBreakpoint, removeBreakpoints, setExceptions, toggleMute, useDebug } from "../debugging";
import { lookOf } from "../editor/debug";
import { closeDialog, open } from "../editor/documents";
import { baseName } from "../host/platform";
import { useT } from "../i18n";
import { report, set } from "../state";
import { IconButton } from "./common";
import { ExpressionField } from "./ExpressionField";
import { Modal, Segments } from "./Modal";

const fileOf = (b: Breakpoint) => (b.libraryType ? `${b.libraryType.split(".").pop()}.java` : baseName(b.path));

/** Text that is saved when one stops typing, or goes away. */
function useDraft(value: string, onCommit: (value: string) => void): [string, (text: string) => void, () => void] {
  const [text, setText] = useState(value);
  const state = useRef({ text, saved: value, onCommit });
  state.current = { ...state.current, text, onCommit };
  const commit = () => {
    const now = state.current;
    if (now.text === now.saved) return;
    now.saved = now.text;
    now.onCommit(now.text.trim());
  };
  useEffect(() => {
    const timer = setTimeout(commit, 400);
    return () => clearTimeout(timer);
  }, [text]);
  useEffect(() => commit, []);
  return [text, setText, commit];
}

function Code({ value, label, onCommit, breakpoint: b, ...rest }: {
  value: string;
  label: string;
  onCommit: (value: string) => void;
  breakpoint: Breakpoint;
  placeholder: string;
  autoFocus?: boolean;
}) {
  const [text, setText, commit] = useDraft(value, onCommit);
  // The variables of a method breakpoint are those at its first line.
  const scope = { path: b.path, libraryType: b.libraryType, line: b.kind === "method" ? b.line + 1 : b.line, lambda: b.scope === "lambdas" };
  const enter = () => {
    commit();
    closeDialog();
  };
  return <ExpressionField className="text" value={text} label={label} scope={scope} onChange={setText} onBlur={commit} onEnter={enter} onEscape={closeDialog} {...rest} />;
}

function Hits({ value, onCommit }: { value: number; onCommit: (value: number) => void }) {
  const [text, setText, commit] = useDraft(value > 1 ? String(value) : "", (n) => onCommit(Math.max(1, Number.parseInt(n, 10) || 1)));
  return <input className="text mono" value={text} inputMode="numeric" placeholder="1" onChange={(e) => setText(e.target.value.replace(/\D/g, ""))} onBlur={commit} />;
}

function BreakpointForm({ breakpoint: b, focus }: { breakpoint: Breakpoint; focus?: boolean }) {
  const t = useT();
  const change = (part: Partial<Breakpoint>) => void changeBreakpoint(b.id, part).catch(report);
  return (
    <div className="breakpoint-form">
      {b.lambdas && (
        <div className="form-line"><span>{t("breakpoint.scope")}</span>
          <Segments label={t("breakpoint.scope")} value={b.scope} choices={[["line", t("breakpoint.scopeLine")], ["lambdas", t("breakpoint.scopeLambdas")], ["all", t("breakpoint.scopeAll")]]} onChange={(scope) => change({ scope })} />
        </div>
      )}
      <div className="form-line"><span>{t("breakpoint.condition")}</span><Code breakpoint={b} value={b.condition} label={t("breakpoint.condition")} autoFocus={focus} placeholder="count > 10" onCommit={(condition) => change({ condition })} /></div>
      <div className="form-line"><span>{t("breakpoint.log")}</span><Code breakpoint={b} value={b.log} label={t("breakpoint.log")} placeholder={'"order " + order.getId()'} onCommit={(log) => change({ log })} /></div>
      <div className="form-line"><span>{t("breakpoint.halt")}</span>
        <Segments label={t("breakpoint.halt")} value={b.halt} choices={[["all", t("breakpoint.haltAll")], ["thread", t("breakpoint.haltThread")], ["nothing", t("breakpoint.haltNothing")]]} onChange={(halt) => change({ halt })} />
      </div>
      <label className="form-line"><span>{t("breakpoint.fromHit")}</span><span className="short"><Hits value={b.fromHit} onCommit={(fromHit) => change({ fromHit })} /> {t("breakpoint.fromHitUnit")}</span></label>
    </div>
  );
}

const Enabled = ({ breakpoint: b }: { breakpoint: Breakpoint }) => (
  <input type="checkbox" checked={b.enabled} aria-label={fileOf(b)} onClick={(e) => e.stopPropagation()} onChange={(e) => void changeBreakpoint(b.id, { enabled: e.target.checked }).catch(report)} />
);

/** Shown next to the line when a breakpoint is clicked with the other button. */
export function BreakpointPopover({ id, x, y }: { id: number; x: number; y: number }) {
  const t = useT();
  const b = useDebug((s) => s.settings.breakpoints.find((other) => other.id === id));
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: x + 14, top: y + 12 });
  useLayoutEffect(() => {
    const size = box.current?.getBoundingClientRect();
    if (size) setAt({ left: Math.min(x + 14, innerWidth - size.width - 8), top: y + 12 + size.height > innerHeight ? Math.max(8, y - size.height - 12) : y + 12 });
  }, [x, y]);
  useEffect(() => {
    const close = (e: MouseEvent) => {
      // Suggestions float above everything.
      const isSuggestion = e.target instanceof Element && e.target.closest(".cm-tooltip");
      if (!isSuggestion && !box.current?.contains(e.target as Node)) closeDialog();
    };
    window.addEventListener("mousedown", close, true);
    return () => window.removeEventListener("mousedown", close, true);
  }, []);
  if (!b) return null;
  return (
    <div ref={box} className="popover" role="dialog" aria-label={t("breakpoint.title")} style={at} onKeyDown={(e) => (e.key === "Escape" || (e.key === "Enter" && !e.nativeEvent.isComposing)) && closeDialog()}>
      <header>
        <label><Enabled breakpoint={b} /> <b>{fileOf(b)}:{b.line + 1}</b></label>
        <span>{t(`breakpoint.${b.kind}`)}</span>
      </header>
      <BreakpointForm breakpoint={b} focus />
      <footer>
        <button type="button" className="link" onClick={() => set({ dialog: { kind: "breakpoints", id } })}>{t("breakpoint.all")} <kbd>{shortcut("breakpoints")}</kbd></button>
        <button type="button" className="button" onClick={() => void removeBreakpoints([id]).then(closeDialog, report)}><Trash2 size={13} /> {t("breakpoint.remove")}</button>
      </footer>
    </div>
  );
}

export function BreakpointsDialog({ id }: { id: number | null }) {
  const t = useT();
  const { breakpoints, exceptions, muted } = useDebug((s) => s.settings);
  const [selected, select] = useState<number | null>(id ?? breakpoints[0]?.id ?? null);
  const sorted = [...breakpoints].sort((a, b) => fileOf(a).localeCompare(fileOf(b)) || a.line - b.line);
  const b = breakpoints.find((other) => other.id === selected);
  const look = (found: Breakpoint) => void open({ path: found.path, libraryType: found.libraryType, span: { line: found.line, column: 0, endColumn: 0 } }).then(() => set({ dialog: null })).catch(report);
  return (
    <Modal
      title={t("debug.breakpoints")} wide="extra"
      footer={<>
        <label className="check"><input type="checkbox" checked={muted} onChange={() => void toggleMute().catch(report)} /> {t("debug.mute")}</label>
        {breakpoints.length > 0 && <button type="button" className="button" onClick={() => void removeBreakpoints(breakpoints.map((x) => x.id)).catch(report)}>{t("breakpoint.removeAll")}</button>}
        <button type="button" className="button primary" onClick={closeDialog}>{t("settings.close")}</button>
      </>}
    >
      <div className="breakpoints">
        <div className="breakpoint-list" role="listbox">
          <div className={`row ${b ? "" : "selected"}`} role="option" aria-selected={!b} onClick={() => select(null)}><Zap className="icon tone-red" size={15} /><span className="name">{t("exceptions.title")}</span></div>
          {sorted.map((x) => (
            <div key={x.id} className={`row ${x.id === selected ? "selected" : ""}`} role="option" aria-selected={x.id === selected} onClick={() => select(x.id)} onDoubleClick={() => look(x)}>
              <Enabled breakpoint={x} /><i className={lookOf(x)} />
              <span className="name">{fileOf(x)}:{x.line + 1}</span><code className="detail">{x.code}</code>
              <button type="button" className="row-action remove" aria-label={t("breakpoint.remove")} onClick={(e) => { e.stopPropagation(); void removeBreakpoints([x.id]).catch(report); }}><X size={13} /></button>
            </div>
          ))}
          {sorted.length === 0 && <p className="empty">{t("breakpoint.none")}</p>}
        </div>
        <div className="breakpoint-detail">
          {b ? (
            <>
              <button type="button" className="link code" onClick={() => look(b)}><b>{fileOf(b)}:{b.line + 1}</b><code>{b.code}</code></button>
              <BreakpointForm key={b.id} breakpoint={b} />
            </>
          ) : <Exceptions rules={exceptions} />}
        </div>
      </div>
    </Modal>
  );
}

function Exceptions({ rules }: { rules: ExceptionRule[] }) {
  const t = useT();
  const [name, setName] = useState("");
  const any = rules.find((r) => r.class === "") ?? { class: "", caught: false, uncaught: false };
  const shown = [any, ...rules.filter((r) => r.class !== "")];
  const save = (next: ExceptionRule[]) => void setExceptions(next.filter((r) => r.class !== "" || r.caught || r.uncaught)).catch(report);
  const change = (rule: ExceptionRule, part: Partial<ExceptionRule>) => save(shown.map((r) => (r === rule ? { ...r, ...part } : r)));
  const add = () => {
    const wanted = name.trim();
    if (wanted && !shown.some((r) => r.class === wanted)) save([...shown, { class: wanted, caught: true, uncaught: true }]);
    setName("");
  };
  return (
    <>
      <p className="hint">{t("exceptions.hint")}</p>
      <table className="exceptions">
        <thead><tr><th /><th>{t("exceptions.uncaught")}</th><th>{t("exceptions.caught")}</th><th /></tr></thead>
        <tbody>
          {shown.map((r) => (
            <tr key={r.class}>
              <td>{r.class ? <code>{r.class}</code> : t("exceptions.any")}</td>
              <td><input type="checkbox" checked={r.uncaught} onChange={(e) => change(r, { uncaught: e.target.checked })} /></td>
              <td><input type="checkbox" checked={r.caught} onChange={(e) => change(r, { caught: e.target.checked })} /></td>
              <td>{r.class && <IconButton icon={X} label={t("breakpoint.remove")} onClick={() => save(shown.filter((other) => other !== r))} />}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="inline">
        <input className="text mono" value={name} spellCheck={false} placeholder="java.lang.NullPointerException" onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            add();
          }}
        />
        <button type="button" className="button" disabled={!name.trim()} onClick={add}>{t("exceptions.add")}</button>
      </div>
    </>
  );
}

export function AttachDialog() {
  const t = useT();
  const remote = useDebug((s) => s.settings.remote);
  const [address, setAddress] = useState(remote || "localhost:5005");
  const [failure, setFailure] = useState("");
  const [isBusy, setBusy] = useState(false);
  const [host, port = "5005"] = address.includes(":") ? address.split(":") : ["localhost", address];
  const isLocal = ["", "localhost", "127.0.0.1"].includes(host ?? "");
  const option = `-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=${isLocal ? "" : "*:"}${port || 5005}`;
  const connect = async () => {
    setBusy(true);
    setFailure("");
    try {
      await attach(address.trim());
      closeDialog();
    } catch (e) {
      setFailure(e instanceof Error ? e.message : String(e));
    }
    setBusy(false);
  };
  return (
    <Modal title={t("attach.title")} wide footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" disabled={isBusy || !address.trim()} onClick={() => void connect()}>{t("attach.connect")}</button></>}>
      <label className="form-row"><span>{t("attach.address")}</span><input className="text mono" autoFocus value={address} spellCheck={false} onChange={(e) => setAddress(e.target.value)} /></label>
      <div className="form-row top"><span>{t("attach.option")}</span>
        <div>
          <div className="copyable"><code>{option}</code><IconButton icon={Copy} label={t("text.copy")} onClick={() => void navigator.clipboard.writeText(option)} /></div>
          <p className="hint">{t(isLocal ? "attach.hint" : "attach.remoteHint", { port: port || 5005 })}</p>
        </div>
      </div>
      {failure && <p className="bad">{failure}</p>}
    </Modal>
  );
}
