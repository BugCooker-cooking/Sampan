import "./terminal.css";
import type { Terminal } from "@xterm/xterm";
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { isMac } from "../host/platform";
import { useT } from "../i18n";
import { ArrowDown, ArrowUp, Copy, Eraser, MatchCase, Search, X } from "../icons";
import { combination, inputMethodKey } from "../keys";
import { written } from "../shortcuts";
import { get, set, toast } from "../state";
import { findInTerminal, type Match, type Matches } from "../terminalFind";
import { IconButton, Menu } from "./common";

const findKey = isMac ? "Mod+F" : "Mod+Shift+F";
const copyKey = isMac ? "Mod+C" : "Mod+Shift+C";
const pasteKey = isMac ? "Mod+V" : "Mod+Shift+V";

export function useTerminalTools(terminal?: Terminal) {
  const t = useT();
  const [finding, show] = useState(false);
  const [query, search] = useState("");
  const [at, menu] = useState<{ x: number; y: number }>();
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => { menu(undefined); }, [terminal]);
  const focus = () => terminal?.focus();
  const find = () => {
    if (!terminal) return;
    const selected = terminal.getSelection();
    if (!finding && selected && selected.length <= 256 && !/[\r\n]/.test(selected)) search(selected);
    show(true);
    field.current?.select();
  };
  const close = () => { show(false); focus(); };
  const clear = () => {
    if (!terminal) return;
    terminal.clearSelection();
    terminal.clear();
    close();
  };
  const clipboardUnavailable = () => toast(t("terminal.clipboard"), true);
  const copy = () => {
    const selected = terminal?.getSelection();
    focus();
    if (!selected) return;
    if (!navigator.clipboard?.writeText) return clipboardUnavailable();
    void navigator.clipboard.writeText(selected).catch(clipboardUnavailable);
  };
  const paste = () => {
    if (!terminal || terminal.options.disableStdin) return;
    focus();
    if (!navigator.clipboard?.readText) return clipboardUnavailable();
    void navigator.clipboard.readText().then((text) => {
      // Never send clipboard contents to a different shell after an async permission prompt.
      if (terminal.textarea === document.activeElement && !terminal.options.disableStdin) terminal.paste(text);
    }).catch(clipboardUnavailable);
  };
  const onKeyDownCapture = (e: KeyboardEvent<HTMLElement>) => {
    if (!terminal || e.defaultPrevented || inputMethodKey(e.nativeEvent)) return;
    const key = combination(e.nativeEvent);
    const shell = e.target === terminal.textarea;
    let action: (() => void) | undefined;
    if (key === findKey) action = find;
    else if (key === "Escape" && finding) action = close;
    else if (e.ctrlKey && !e.metaKey && !e.altKey && e.code === "Tab") {
      const { activeTerminal, terminals } = get();
      const i = terminals.findIndex((x) => x.id === activeTerminal);
      if (i >= 0 && terminals.length > 1) action = () => {
        const next = (i + (e.shiftKey ? -1 : 1) + terminals.length) % terminals.length;
        set({ activeTerminal: terminals[next]!.id });
      };
    } else if (shell && isMac && key === "Mod+K") action = clear;
    // A highlighted search hit is not a manual selection. Ctrl+C must still
    // interrupt a running command when the prompt regains focus.
    else if (shell && !isMac && (key === copyKey || key === "Mod+C" && !finding && terminal.hasSelection())) action = copy;
    else if (shell && !isMac && key === pasteKey) action = paste;
    // Let xterm and the system handle ordinary Command+C/V, Ctrl+C interrupts, and the TUI's keys.
    if (!action) return;
    e.preventDefault();
    e.stopPropagation();
    action();
  };
  const onContextMenuCapture = (e: MouseEvent) => {
    if (!terminal) return;
    e.preventDefault();
    e.stopPropagation();
    menu({ x: e.clientX, y: e.clientY });
  };
  const clearLabel = t("terminal.clear") + (isMac ? "  " + written("Mod+K") : "");
  return {
    finding, onKeyDownCapture, onContextMenuCapture, focus,
    buttons: <>
      <IconButton icon={Search} label={t("terminal.find") + "  " + written(findKey)} active={finding} disabled={!terminal} onClick={finding ? close : find} />
      <IconButton icon={Eraser} label={clearLabel} disabled={!terminal} onClick={clear} />
    </>,
    controls: <>
      {finding && terminal && <Find terminal={terminal} field={field} query={query} search={search} close={close} />}
      {at && terminal && <Menu {...at} onClose={() => menu(undefined)} items={[
        { label: t("terminal.copy"), hint: written(copyKey), icon: <Copy />, disabled: !terminal.hasSelection(), run: copy },
        { label: t("terminal.paste"), hint: written(pasteKey), disabled: !!terminal.options.disableStdin, run: paste },
        { label: t("terminal.find"), hint: written(findKey), icon: <Search />, separated: true, run: find },
        { label: t("terminal.clear"), hint: isMac ? written("Mod+K") : undefined, icon: <Eraser />, run: clear },
      ]} />}
    </>,
  };
}

function reveal(terminal: Terminal, hit?: Match) {
  if (!hit) return terminal.clearSelection();
  const top = terminal.buffer.active.viewportY;
  if (hit.row < top || hit.row >= top + terminal.rows) {
    terminal.scrollToLine(Math.max(0, hit.row - Math.floor(terminal.rows / 2)));
  }
  terminal.select(hit.column, hit.row, hit.length);
}

function Find({ terminal, field, query, search, close }: {
  terminal: Terminal; field: React.RefObject<HTMLInputElement | null>; query: string; search: (query: string) => void; close: () => void;
}) {
  const t = useT();
  const [matchCase, changeCase] = useState(false);
  const [matches, setMatches] = useState<Matches>({ hits: [], more: false });
  const [index, select] = useState(-1);
  const selected = useRef<Match | undefined>(undefined);
  useEffect(() => {
    if (!get().dialog && get().focused === "terminal") field.current?.select();
    return () => terminal.clearSelection();
  }, [terminal, field]);

  useEffect(() => {
    let timer: number | undefined;
    const update = (keep: boolean) => {
      timer = undefined;
      const found = findInTerminal(terminal.buffer.active, terminal.cols, query, matchCase);
      setMatches(found);
      const last = keep ? selected.current : undefined;
      const same = last ? found.hits.findIndex((x) => x.row === last.row && x.column === last.column) : -1;
      const i = same < 0 ? found.hits.length - 1 : same;
      selected.current = found.hits[i];
      select(i);
      // Keep the count current, but don't replace a user's selection or
      // scroll away from the prompt after focus has left the search controls.
      if (field.current?.parentElement?.contains(document.activeElement)) reveal(terminal, selected.current);
    };
    if (!query) {
      update(false);
      return;
    }
    const schedule = () => { timer ??= window.setTimeout(() => update(true), 160); };
    timer = window.setTimeout(() => update(false), 45);
    const write = terminal.onWriteParsed(schedule);
    const resize = terminal.onResize(schedule);
    return () => { clearTimeout(timer); write.dispose(); resize.dispose(); };
  }, [terminal, query, matchCase, field]);

  const total = matches.hits.length;
  const step = (by: number) => {
    if (!total) return;
    const i = (index + by + total) % total;
    select(i);
    selected.current = matches.hits[i];
    reveal(terminal, selected.current);
    field.current?.focus();
  };
  return <div className="terminal-find" role="search" aria-label={t("terminal.find")}>
    <Search size={14} />
    <input ref={field} autoFocus aria-label={t("terminal.find")} placeholder={t("terminal.find")} maxLength={256}
      value={query} onChange={(e) => search(e.target.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && !inputMethodKey(e.nativeEvent)) { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
      }} />
    <span role="status" className={query && !total ? "none" : ""}>
      {query && (total ? `${index + 1} / ${total}${matches.more ? "+" : ""}` : t("terminal.none"))}
    </span>
    <IconButton icon={MatchCase} active={matchCase} label={t("terminal.case")} onClick={() => { changeCase(!matchCase); field.current?.focus(); }} />
    <IconButton icon={ArrowUp} label={t("terminal.previous") + "  " + written("Shift+Enter")} disabled={!total} onClick={() => step(-1)} />
    <IconButton icon={ArrowDown} label={t("terminal.next") + "  " + written("Enter")} disabled={!total} onClick={() => step(1)} />
    <IconButton icon={X} label={t("terminal.closed") + "  Esc"} onClick={close} />
  </div>;
}
