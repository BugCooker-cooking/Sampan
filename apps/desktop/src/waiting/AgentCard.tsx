// What the agent is doing, from close by: as a card over the window, and at
// the head of the panel that follows it. Both show the same turn.
import { useEffect, useRef, useState } from "react";
import { reviewNext, useActivity } from "../activity";
import { IconButton } from "../components/common";
import { GrowingText } from "../components/GrowingText";
import { pasteInto, showTerminal } from "../consoles";
import { t, useT } from "../i18n";
import { Check, Coffee, Console, DiffFile, Pencil, Sparkles, X } from "../icons";
import { report, set, useStore } from "../state";
import { Dots } from "./AgentChip";
import { useNote, writeNote } from "./note";
import { useTally } from "./tally";
import { clockText, closeCard, foldCard, foremost, lengthOf, markRead, type Turn, underWay, useClock, useTurns, useWords } from "./turns";
import "./agent.css";

/** `45 分钟`, or hours for a long day. */
function durationText(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  return minutes < 60 ? t("waiting.minutes", { count: Math.max(1, minutes) }) : t("waiting.hours", { hours: Math.floor(minutes / 60), minutes: minutes % 60 });
}

function Clock({ turn }: { turn: Turn }) {
  const t = useT();
  const now = useClock(turn.to === null);
  const files = turn.files.length;
  return (
    <span className="agent-clock">
      <b>{clockText(lengthOf(turn, now))}</b>
      {files > 0 && <span title={t("waiting.filesHint")}>{t("waiting.filesSoFar", { count: files })}</span>}
    </span>
  );
}

/** Words for the time in between. */
export function Words({ turn }: { turn: Turn | undefined }) {
  useClock(turn?.to === null);
  const words = useWords(turn);
  return words ? <p key={words} className="agent-words">{words}</p> : null;
}

function Today() {
  const t = useT();
  const { turns, seconds, files } = useTally();
  return <span className="agent-today">{turns ? t("waiting.today", { turns, time: durationText(seconds), files }) : t("waiting.todayNone")}</span>;
}

/** Writing down the next message. It goes to the terminal when the user says so, and is never sent. */
function Note({ terminal, focus = false }: { terminal: number | undefined; focus?: boolean }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const canPaste = useStore((s) => s.terminals.some((x) => x.id === terminal && x.exit === undefined));
  const text = useNote(root);
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => { if (focus) box.current?.focus(); }, [focus]);
  const put = () => {
    if (terminal === undefined || !text.trim() || !pasteInto(terminal, text.trim())) return;
    writeNote(root, "");
  };
  return (
    <div className="agent-note">
      <GrowingText field={box} className="text" rows={2} value={text} placeholder={t("waiting.noteHint")} aria-label={t("waiting.note")} onChange={(e) => writeNote(root, e.target.value)} />
      <button type="button" className="button" disabled={!canPaste || !text.trim()} title={t("waiting.notePutHint")} onClick={put}>{t("waiting.notePut")}</button>
    </div>
  );
}

/** On the first page of a project, while an agent has a terminal there. */
export function Running({ terminal, name }: { terminal: number; name: string }) {
  const t = useT();
  return (
    <div className="start-running">
      <div><strong>{t("start.running", { agent: name })}</strong><button type="button" className="button" onClick={() => showTerminal(terminal)}><Console size={15} />{t("waiting.toTerminal")}</button></div>
      <Note terminal={terminal} />
    </div>
  );
}

/** Opens the first of the files that changed meanwhile, if they are on record. */
function useReview(turn: Turn | undefined): (() => void) | null {
  const current = useActivity((s) => s.current);
  if (!turn || !current || current.terminal !== turn.terminal) return null;
  const first = current.files.find((file) => turn.files.includes(file.path)) ?? current.files[0];
  return first ? () => {
    markRead(turn);
    set({ right: "activity" });
    void reviewNext(first.path, 0).catch(report);
  } : null;
}

function takeBreak(): void {
  closeCard();
  set({ dialog: { kind: "break" } });
}

/** How long a card stays that came by itself, while the user is there to see it. */
const STAY = 25_000;

export default function AgentCard() {
  const t = useT();
  const { turns, card } = useTurns();
  const turn = foremost(turns);
  const root = useStore((s) => s.project?.root ?? "");
  const [isHeld, hold] = useState(false);
  const hasNote = useNote(root).trim().length > 0;
  const review = useReview(turn);
  const box = useRef<HTMLElement>(null);
  useEffect(() => {
    if (card !== "offered" || isHeld) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const wait = () => { timer ??= setTimeout(foldCard, STAY); };
    if (document.hasFocus()) wait();
    addEventListener("focus", wait);
    return () => { clearTimeout(timer); removeEventListener("focus", wait); };
  }, [card, isHeld, turn?.terminal]);
  const isBusy = turn?.to === null;
  const isDone = !!turn && !isBusy;
  const others = underWay(turns).length - (isBusy ? 1 : 0);
  const toTerminal = turn && (() => { closeCard(); showTerminal(turn.terminal); });
  return (
    <section ref={box} className="agent-card" role="dialog" aria-label={t("waiting.title")} data-part="agent" data-state={isBusy ? "busy" : isDone ? "done" : "idle"}
      onPointerEnter={() => hold(true)} onPointerLeave={() => hold(!!box.current?.contains(document.activeElement))}
      onFocusCapture={() => hold(true)}
      onKeyDown={(e) => { if (e.key === "Escape" && !e.nativeEvent.isComposing) { e.stopPropagation(); closeCard(); } }}>
      <header>
        <span className="agent-sign">{isBusy ? <Dots /> : isDone ? <Check size={17} /> : <Sparkles size={17} />}</span>
        <h2 role="status">{isBusy ? t("waiting.working") : !turn ? t("waiting.idle") : turn.files.length ? t("waiting.done.files", { count: turn.files.length }) : t("waiting.done.none")}</h2>
        <IconButton icon={X} label={t("waiting.close")} onClick={closeCard} />
      </header>
      {isBusy ? <Clock turn={turn} /> : <>{isDone && <small>{t("waiting.took", { time: clockText(lengthOf(turn)) })}</small>}<Today /></>}
      {turn && <Words turn={turn} />}
      {others > 0 && <small>{t("waiting.more", { count: others })}</small>}
      {(isBusy || isDone && hasNote) && <Note terminal={turn?.terminal} />}
      <footer>
        {review && isDone && <button type="button" className="button primary" onClick={() => { closeCard(); review(); }}><DiffFile size={15} />{t("waiting.review")}</button>}
        {toTerminal && <button type="button" className={isDone && !review ? "button primary" : "button"} onClick={toTerminal}><Console size={15} />{t("waiting.toTerminal")}</button>}
        {!isDone && <button type="button" className="agent-tool" onClick={takeBreak}><Coffee size={16} />{t("waiting.break")}</button>}
      </footer>
    </section>
  );
}

/** At the head of the panel that shows what the agent changes, while it is at work or a message is waiting for it. */
export function AgentLine({ terminal }: { terminal: number }) {
  const t = useT();
  const isOn = useStore((s) => s.settings.waiting.status);
  const root = useStore((s) => s.project?.root ?? "");
  const turn = useTurns((s) => s.turns.find((other) => other.terminal === terminal));
  const hasNote = useNote(root).trim() !== "";
  const [isWriting, write] = useState(hasNote);
  if (!isOn || !turn && !hasNote) return null;
  const isBusy = turn?.to === null;
  return (
    <div className="agent-line" data-state={isBusy ? "busy" : turn ? "done" : "idle"}>
      <div>
        {isBusy ? <Dots /> : turn && <Check size={15} />}
        {isBusy ? <Clock turn={turn} /> : turn ? <span className="agent-clock" role="status"><b>{t("waiting.stopped")}</b><span>{t("waiting.took", { time: clockText(lengthOf(turn)) })}</span></span> : <Today />}
        <span className="space" />
        <IconButton icon={Pencil} label={t("waiting.noteOpen")} active={isWriting} onClick={() => write(!isWriting)} />
        <IconButton icon={Coffee} label={t("waiting.break")} onClick={takeBreak} />
      </div>
      {isBusy && <Words turn={turn} />}
      {isWriting && <Note terminal={terminal} focus />}
    </div>
  );
}
