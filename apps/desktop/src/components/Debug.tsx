// The debugger's window: where a program is, what its variables are, and what
// it has printed.

import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToDot, ArrowUpFromDot, Bug, ChevronDown, ChevronRight, CircleCheck, CircleDot, CirclePause, CircleSlash, Flame, Layers, ListTodo, LoaderCircle, OctagonX,
  PanelRight, Pause, Plus, RedoDot, RotateCw, Square, SquareTerminal, StepForward, TextCursor, Undo2, X, Zap,
} from "lucide-react";
import type { Frame } from "../bindings/Frame";
import type { RunInfo } from "../bindings/RunInfo";
import type { StopReason } from "../bindings/StopReason";
import type { ThreadStatus } from "../bindings/ThreadStatus";
import { shortcut } from "../actions";
import {
  evaluate, explainTrouble, moreFrames, pause, popFrame, reportUnlessGone, resume, runToCursor, selectFrame, selectThread, type Session, toggleMute,
  setWatches, showRun, step, swapCode, useDebug, watch, whereabouts,
} from "../debugging";
import { onAsked } from "../editor/ask";
import { call } from "../host/api";
import { isMac } from "../host/platform";
import { type Key, useT } from "../i18n";
import { forgetRun, runAgain, stopRun } from "../running";
import { report, set, useStore } from "../state";
import { Empty, IconButton, Rows, Splitter, Subtabs, useSize } from "./common";
import { ExpressionField, type ExpressionHandle, type Scope } from "./ExpressionField";
import { RunOutput } from "./RunOutput";
import { FailedAgain, TestRunIcon, Tests } from "./Tests";
import { type Root, Values } from "./Values";

export function Debug() {
  const t = useT();
  const all = useStore((s) => s.runs);
  const sessions = useDebug((s) => s.sessions);
  const active = useDebug((s) => s.active);
  const muted = useDebug((s) => s.settings.muted);
  const runs = all.filter((r) => r.debug);
  const run = runs.find((r) => r.id === active) ?? runs.at(-1);
  const session = run && sessions[run.id];
  const [withConsole, setWithConsole] = useState(() => localStorage.getItem("debug.console") !== "no");
  useEffect(() => {
    if (run && run.id !== active) showRun(run.id);
  }, [run?.id, active]);

  const isAlive = run !== undefined && run.state !== "exited" && session !== undefined && !session.state.status.ended;
  const stop = isAlive ? session.state.status.stop : null;
  const isStopped = stop !== null && stop !== undefined;
  const outdated = isAlive ? session.state.outdated : 0;
  const action = (icon: Parameters<typeof IconButton>[0]["icon"], label: Key, id: string, run: () => Promise<unknown>, enabled = isStopped) => (
    <IconButton icon={icon} label={`${t(label)} ${shortcut(id)}`.trim()} disabled={!enabled} onClick={() => void run().catch(reportUnlessGone)} />
  );
  return (
    <section className="panel debug">
      <header className="panel-header">
        <h2>{t("panel.debug")}</h2>
        <Subtabs active={run?.id}>
          {runs.map((r) => (
            <div key={r.id} className={`subtab ${r.id === run?.id ? "active" : ""}`} title={r.title} onClick={() => showRun(r.id)}>
              <SessionIcon run={r} session={sessions[r.id]} /> <span>{r.title}</span>
              {r.state === "exited" && <button type="button" aria-label={t("actions.closeTab")} onClick={(e) => { e.stopPropagation(); forgetRun(r.id); }}><X size={12} /></button>}
            </div>
          ))}
        </Subtabs>
        {run && run.state !== "exited" && (
          <div className="stepping">
            {isStopped ? action(StepForward, "debug.resume", "resume", resume) : action(Pause, "debug.pause", "pause", pause, isAlive)}
            <i />
            {action(RedoDot, "debug.over", "stepOver", step("over"))}
            {action(ArrowDownToDot, "debug.into", "stepInto", step("into"))}
            {action(ArrowUpFromDot, "debug.out", "stepOut", step("out"))}
            {action(TextCursor, "debug.runToCursor", "runToCursor", runToCursor)}
            {action(Undo2, "debug.popFrame", "popFrame", popFrame, isStopped && (session?.total ?? 0) > session!.frame + 1)}
            {outdated > 0 && (
              <button type="button" className="swap" title={t("debug.swapHint")} onClick={() => void swapCode().catch(report)}><Flame size={13} /> {t("debug.swap")}</button>
            )}
          </div>
        )}
        <div className="tools">
          {run && <StatusText run={run} session={session} />}
          <IconButton icon={ListTodo} label={`${t("debug.breakpoints")} ${shortcut("breakpoints")}`} onClick={() => set({ dialog: { kind: "breakpoints", id: null } })} />
          <IconButton icon={CircleSlash} label={t("debug.mute")} active={muted} onClick={() => void toggleMute().catch(report)} />
          <i />
          {run && <IconButton icon={RotateCw} label={t("run.again")} onClick={() => void runAgain(run).catch(report)} />}
          {run?.tests && <FailedAgain run={run} />}
          {run && run.state !== "exited" && <IconButton icon={Square} label={t(run.state === "stopping" ? "run.kill" : run.mainClass || run.tests ? "title.stop" : "debug.detach")} onClick={() => void stopRun(run.id).catch(report)} />}
          <IconButton
            icon={PanelRight} label={t("debug.console")} active={withConsole}
            onClick={() => {
              setWithConsole(!withConsole);
              localStorage.setItem("debug.console", withConsole ? "no" : "yes");
            }}
          />
          <Hide />
        </div>
      </header>
      {run ? <Body key={run.id} run={run} session={session} withConsole={withConsole} /> : <Empty icon={Bug}>{t("debug.none")}</Empty>}
    </section>
  );
}

const Hide = () => {
  const t = useT();
  return <IconButton icon={ChevronDown} label={t("panel.hide")} onClick={() => set({ bottom: null })} />;
};

function SessionIcon({ run, session }: { run: RunInfo; session: Session | undefined }) {
  if (run.state === "building" || run.state === "stopping") return <LoaderCircle className="spin" size={13} />;
  if (run.state === "exited" && run.tests) return <TestRunIcon run={run} />;
  if (run.state === "exited") return run.exitCode === null || run.exitCode === 0 ? <CircleCheck className="tone-plain" size={13} /> : <OctagonX className="tone-red" size={13} />;
  return session?.state.status.stop ? <CirclePause className="tone-orange" size={13} /> : <CircleDot className="tone-green" size={13} />;
}

const reasons: Record<StopReason["kind"], Key> = {
  breakpoint: "debug.atBreakpoint", step: "debug.afterStep", cursor: "debug.atCursor", pause: "debug.paused", exception: "debug.atException", field: "debug.atField",
};

function StatusText({ run, session }: { run: RunInfo; session: Session | undefined }) {
  const t = useT();
  const stop = session?.state.status.stop;
  if (run.state === "exited" && run.tests) return null;
  if (run.state === "exited") return <span className="run-status">{run.exitCode === null ? t("run.exited") : t("run.exitCode", { code: run.exitCode })}</span>;
  if (run.state !== "running") return <span className="run-status">{t(`run.${run.state}`)}</span>;
  if (!session) return <span className="run-status">{t("debug.connecting")}</span>;
  if (!stop) return <span className="run-status">{t("run.running")}</span>;
  return (
    <span className="run-status stopped">
      {t(reasons[stop.reason.kind])}{stop.waiting > 0 && <small>{t("debug.waiting", { count: stop.waiting })}</small>}
    </span>
  );
}

function Body({ run, session, withConsole }: { run: RunInfo; session: Session | undefined; withConsole: boolean }) {
  const t = useT();
  const [framesSize, setFramesSize] = useSize("debug.frames", 270);
  const [consoleSize, setConsoleSize] = useSize("debug.console", 340);
  const hasFrames = run.state !== "exited" && (session?.frames.length ?? 0) > 0;
  if (!hasFrames || !session) {
    if (run.tests) return <Tests run={run} />;
    // Until it stops, what a program prints is all there is to see.
    if (withConsole || run.state === "exited") return <RunOutput key={run.id} id={run.id} />;
    return session ? <Empty icon={CircleDot}>{t("debug.running")}</Empty> : <Empty icon={LoaderCircle} spin>{t("debug.connecting")}</Empty>;
  }
  return (
    <div className="debug-body">
      <div className="debug-frames" style={{ width: framesSize }}><Frames session={session} /></div>
      <Splitter size={framesSize} min={150} max={560} onChange={setFramesSize} />
      <div className="debug-values"><Variables session={session} /></div>
      {withConsole && (
        <>
          <Splitter reversed size={consoleSize} min={160} max={900} onChange={setConsoleSize} />
          <div className="debug-console" style={{ width: consoleSize }}>
            <div className="console-head"><SquareTerminal size={13} /> {t("debug.consoleTitle")}</div>
            <RunOutput key={run.id} id={run.id} calm />
          </div>
        </>
      )}
    </div>
  );
}

// ---- the stack -------------------------------------------------------------------

type FrameRow = { kind: "frame"; frame: Frame } | { kind: "folded"; from: number; count: number } | { kind: "rest"; count: number };

const threadStates: Record<ThreadStatus, Key> = {
  running: "thread.running", sleeping: "thread.sleeping", blocked: "thread.blocked", waiting: "thread.waiting", ended: "thread.ended",
};

function Frames({ session }: { session: Session }) {
  const t = useT();
  const { run } = session.state;
  const [unfolded, setUnfolded] = useState<ReadonlySet<number>>(new Set());
  const { frames, frame: selected, total } = session;
  const rows = useMemo(() => {
    const list: FrameRow[] = [];
    for (let i = 0; i < frames.length; ) {
      let end = i;
      while (end < frames.length && !frames[end]?.own) end++;
      // What libraries do between two methods of the project is rarely of interest.
      if (end - i > 1 && !unfolded.has(i) && !(selected >= i && selected < end)) {
        list.push({ kind: "folded", from: i, count: end - i });
        i = end;
        continue;
      }
      end = Math.max(end, i + 1);
      for (const frame of frames.slice(i, end)) list.push({ kind: "frame", frame });
      i = end;
    }
    if (frames.length < total) list.push({ kind: "rest", count: total - frames.length });
    return list;
  }, [frames, total, unfolded, selected]);
  const choose = (frame: number) => void selectFrame(run, frame).catch(reportUnlessGone);
  const index = rows.findIndex((r) => r.kind === "frame" && r.frame.index === selected);
  const act = (row: FrameRow) => {
    if (row.kind === "frame") choose(row.frame.index);
    else if (row.kind === "folded") setUnfolded((all) => new Set(all).add(row.from));
    else void moreFrames(run).catch(reportUnlessGone);
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    const by = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    const next = rows.slice(by > 0 ? index + 1 : 0, by > 0 ? undefined : Math.max(index, 0)).filter((r) => r.kind === "frame").at(by > 0 ? 0 : -1);
    if (next?.kind === "frame") choose(next.frame.index);
  };
  const chooseThread = async (e: React.MouseEvent) => {
    const box = e.currentTarget.getBoundingClientRect();
    const threads = await call("debug.threads", { run });
    const items = threads.filter((x) => x.status !== "ended").map((x) => ({
      label: x.name, hint: t(x.stopped ? "thread.stopped" : threadStates[x.status]), disabled: !x.stopped,
      run: () => void selectThread(run, x.id, x.name).catch(reportUnlessGone),
    }));
    set({ dialog: { kind: "menu", x: box.left, y: box.bottom + 3, items } });
  };
  return (
    <>
      <button type="button" className="thread" title={t("debug.threads")} onClick={(e) => void chooseThread(e).catch(reportUnlessGone)}>
        <Layers size={13} /> <span>{session.threadName}</span> <ChevronDown size={12} />
      </button>
      <Rows
        items={rows} selected={index} tabIndex={0} role="listbox" onKeyDown={onKeyDown} className="frames"
        render={(row, i, style) => row.kind === "frame" ? (
          <div
            key={`f${row.frame.index}`} role="option" aria-selected={row.frame.index === selected} style={style}
            className={`row frame ${row.frame.index === selected ? "selected" : ""} ${row.frame.own ? "" : "foreign"}`}
            title={`${row.frame.package}.${row.frame.className}.${row.frame.method}`} onClick={() => act(row)}
          >
            <FrameName frame={row.frame} />
          </div>
        ) : (
          <div key={`g${i}`} className="row fold" style={style} onClick={() => act(row)}>
            <ChevronRight size={12} /> {t(row.kind === "folded" ? "debug.foreignFrames" : "debug.moreFrames", { count: row.count })}
          </div>
        )}
      />
    </>
  );
}

function FrameName({ frame: f }: { frame: Frame }) {
  const t = useT();
  const simple = f.className.split(".").pop() ?? f.className;
  const method = f.method === "<init>" ? `new ${simple}` : f.method === "<clinit>" ? "static { }" : f.method;
  return (
    <>
      <span className="name">{f.obsolete ? t("debug.obsolete") : method}</span>
      {f.lambda && <span className="lambda" title="lambda">λ</span>}
      <span className="detail">{f.className}{f.line !== null && <>:{f.line + 1}</>}</span>
      <span className="detail faint">{f.package}</span>
    </>
  );
}

// ---- values ------------------------------------------------------------------------

function Reason({ reason }: { reason: StopReason }) {
  const t = useT();
  const line = (className: string, icon: ReactNode, text: ReactNode) => <p className={`reason ${className}`}>{icon}<span>{text}</span></p>;
  switch (reason.kind) {
    case "exception":
      return line("bad", <Zap size={13} />, <><b>{reason.typeName.split(".").pop()}</b> {reason.text.replace(/^[\w.$]+(: )?/, "")}<small>{t(reason.caught ? "debug.caught" : "debug.uncaught")}</small></>);
    case "field":
      return line("", <CircleDot size={13} />, <><b>{reason.name}</b> {reason.old} → {reason.new}</>);
    case "breakpoint":
      return reason.trouble && line("bad", <OctagonX size={13} />, t("debug.badCondition", { why: explainTrouble(reason.trouble) }));
    default:
      return null;
  }
}

function Variables({ session }: { session: Session }) {
  const t = useT();
  const watches = useDebug((s) => s.settings.watches);
  const { seen, answer, state, frame } = session;
  const roots = useMemo(() => {
    const list: Root[] = [];
    if (answer) list.push({ key: "?answer", value: answer.value, expression: answer.text });
    for (const text of watches) {
      list.push({
        key: `?${text}`, value: session.watches[text] ?? null, expression: text,
        remove: () => void setWatches(watches.filter((w) => w !== text)).catch(report),
        change: (to) => void setWatches(watches.map((w) => (w === text ? to : w))).catch(report),
      });
    }
    for (const value of seen?.variables ?? []) list.push({ key: `${value.role}:${value.name}`, value });
    return list;
  }, [answer, watches, session.watches, seen]);
  const stop = state.status.stop;
  const isOld = session.frames[frame]?.obsolete;
  const { place } = session;
  const scope = place && { path: place.path, libraryType: place.libraryType, line: place.span.line, lambda: session.frames[frame]?.lambda ?? false };
  return (
    <>
      <Ask scope={scope} />
      {stop && frame === 0 && <Reason reason={stop.reason} />}
      {isOld && <p className="reason"><Flame size={13} /><span>{t("debug.obsoleteHint")}</span></p>}
      {seen && <Values roots={roots} at={seen.at} where={whereabouts(session)} scope={scope} empty={<p className="empty">{t("debug.noVariables")}</p>} />}
    </>
  );
}

/** Where one can ask for anything, and keep the question for every stop. */
function Ask({ scope }: { scope: Scope | null }) {
  const t = useT();
  const [text, setText] = useState("");
  const field = useRef<ExpressionHandle>(null);
  const ask = (wanted: string) => void evaluate(wanted).catch(reportUnlessGone);
  useEffect(() =>
    onAsked((wanted) => {
      if (wanted) field.current?.set(wanted);
      field.current?.select();
      if (wanted) ask(wanted);
    }), []);
  const keep = () => void watch(text).then(() => field.current?.set(""), report);
  return (
    <div className="ask">
      <ExpressionField handle={field} value="" scope={scope} label={t("debug.evaluate")} placeholder={t("debug.ask")} onChange={setText} onEnter={ask} onKeep={keep} />
      <IconButton icon={Plus} label={`${t("debug.addWatch")} ${isMac ? "⇧⌘↩" : "Ctrl+Shift+Enter"}`} disabled={!text.trim()} onClick={keep} />
    </div>
  );
}
