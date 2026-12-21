// What belongs to a file with statements: a bar with what can be done with
// them above it, and what has come of them below.

import {
  Check, ChevronDown, CircleCheck, CircleX, Database, Filter, Layers, Log as LogIcon, PanelBottom, PanelBottomOff, Pin, PinOff, Plan, Play, PlayAll, Spinner, Stop, Table, Trash, Undo, X,
} from "../icons";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { shortcut } from "../shortcuts";
import { connect, sourceOf, useDatabase } from "../database";
import { editor } from "../editor/documents";
import { sourceIn } from "../editor/sql";
import { useT } from "../i18n";
import { filterSheet, useSheets } from "../sheets";
import {
  changeRuns, clearLog, closeResult, endTransaction, kindOf, type LogEntry, pickSchema, pickTarget, pinResult, type Runs, runSql, runsOf, setManual, stopSql, targetOf, useSql, type Wanted,
} from "../sqlRuns";
import { report, set, type Tab } from "../state";
import { durationOf, inOneLine } from "../statements";
import { Empty, IconButton, keepFocus, Menu, Splitter, Subtabs, useSize } from "./common";
import { Grid } from "./Grid";
import { EditTools, ExportButton, focusGrid, GridStatus, GridTrouble, RefreshButton } from "./GridTools";

/** Databases that cannot say how they would do something. */
const withoutPlans = ["oracle", "sqlServer", "db2", "derby", "other"];

const run = (tab: Tab, wanted: Wanted) => {
  const view = editor();
  if (view) void runSql(tab, sourceIn(view.state), wanted).catch(report);
};

/** Below the button that opens it. */
const below = (e: React.MouseEvent) => {
  const box = e.currentTarget.getBoundingClientRect();
  return { x: box.left, y: box.bottom + 4 };
};

/** How long it has been going on. */
function Clock({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 100);
    return () => clearInterval(timer);
  }, [since]);
  // Most are done before one could read it.
  return now - since < 400 ? null : <time>{durationOf((now - since) * 1000)}</time>;
}

export function SqlBar({ tab }: { tab: Tab }) {
  const t = useT();
  const { path } = tab;
  const runs = useSql((s) => runsOf(path, s));
  const stored = useSql((s) => s.targets[path]);
  useDatabase((s) => s.consoles);
  const target = stored ?? targetOf(path);
  const source = useDatabase((s) => (target ? sourceOf(target.source, s) : undefined));
  const isConnecting = useDatabase((s) => (target ? s.connecting.includes(target.source) : false));
  const schemas = useDatabase((s) => (target ? s.inside[target.source]?.schemas : undefined));
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const { running, isManual, hasChanges } = runs;
  const schema = target?.schema || schemas?.find((s) => s.isHome)?.name || source?.connection?.home || "";
  const hasSchemas = schemas?.some((s) => s.name) ?? false;
  const end = (what: "commit" | "rollback") => () => void endTransaction(path, what).catch(report);
  return (
    <header className={`grid-bar sql-bar ${source?.color ? `tint-${source.color}` : ""}`} onMouseDown={keepFocus}>
      <button type="button" className="icon-button go" title={`${t("sql.run")} ${shortcut("runSql")}`} aria-label={t("sql.run")} disabled={running !== null} onClick={() => run(tab, "here")}><Play /></button>
      <button type="button" className="icon-button go" title={t("sql.runAll")} aria-label={t("sql.runAll")} disabled={running !== null} onClick={() => run(tab, "all")}><PlayAll /></button>
      <button type="button" className="icon-button stop" title={t("sql.stop")} aria-label={t("sql.stop")} disabled={!running || running.isStopping} onClick={() => void stopSql(path).catch(report)}><Stop /></button>
      <IconButton icon={Plan} label={t("sql.explain")} disabled={running !== null || withoutPlans.includes(kindOf(path))} onClick={() => run(tab, "explain")} />
      <i className="bar" />
      <button type="button" className="chooser-button" title={t("sql.commits")} disabled={running !== null} onClick={(e) => setMenu(below(e))}>{t(isManual ? "sql.manual" : "sql.automatic")} <ChevronDown size={14} /></button>
      {isManual && (
        <>
          <IconButton icon={Check} label={t("sql.commit")} disabled={running !== null || !hasChanges} onClick={end("commit")} />
          <IconButton icon={Undo} label={t("sql.rollback")} disabled={running !== null || !hasChanges} onClick={end("rollback")} />
          {hasChanges && <span className="warn">{t("sql.hasChanges")}</span>}
        </>
      )}
      {running && <span className="sql-running"><Spinner className="spin" />{running.count > 1 && <span>{running.index + 1}/{running.count}</span>}<Clock since={running.since} /></span>}
      <span className="space" />
      {source && !source.connection && (isConnecting ? <span className="sql-running"><Spinner className="spin" /> {t("database.connecting")}</span> : <button type="button" className="link" onClick={() => void connect(source.id).catch(report)}>{t("database.connect")}</button>)}
      <button type="button" className={`chooser-button sql-target ${source ? "" : "open"}`} title={source?.url ?? t("sql.pickSource")} disabled={running !== null} onClick={(e) => void pickTarget(path, below(e).x, below(e).y).catch(report)}>
        <span className={`db-icon ${source?.connection ? "on" : ""}`}><Database /></span> <b>{source?.name ?? t("sql.pickSource")}</b> <ChevronDown size={14} />
      </button>
      {source && (hasSchemas || schema) && (
        <button type="button" className="chooser-button" title={t("sql.pickSchema")} disabled={running !== null} onClick={(e) => void pickSchema(path, below(e).x, below(e).y).catch(report)}><Layers /> {schema || t("sql.pickSchema")} <ChevronDown size={14} /></button>
      )}
      <IconButton icon={runs.isOpen ? PanelBottom : PanelBottomOff} label={t(runs.isOpen ? "sql.hideResults" : "sql.showResults")} onClick={() => changeRuns(path, { isOpen: !runs.isOpen })} />
      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)} items={[
          { label: t("sql.automaticText"), checked: !isManual, run: () => void setManual(path, false).catch(report) },
          { label: t("sql.manualText"), checked: isManual, run: () => void setManual(path, true).catch(report) },
        ]} />
      )}
    </header>
  );
}

function Entry({ entry, onShow }: { entry: LogEntry; onShow: (result: string) => void }) {
  const t = useT();
  const { at, state, sql, text, notes, micros, result } = entry;
  const hasResult = useSheets((all) => result !== null && result in all);
  const time = at.toLocaleTimeString("en-GB");
  const Icon = { running: Spinner, good: CircleCheck, bad: CircleX, note: null }[state];
  return (
    <li className={`sql-entry ${state}`}>
      <time>{time}</time>
      <span className="sql-state">{Icon && <Icon className={state === "running" ? "spin" : ""} size={13} />}</span>
      <div>
        {sql && <code title={sql.length > 80 ? sql.slice(0, 3000) : undefined}>{inOneLine(sql)}</code>}
        {text && (
          <p>
            {hasResult && result ? <button type="button" className="link" title={t("sql.showResult")} onClick={() => onShow(result)}>{text}</button> : text}
            {micros !== null && <span className="faint"> {durationOf(micros)}</span>}
          </p>
        )}
        {notes.map((note, i) => <p key={i} className="faint">{note}</p>)}
      </div>
    </li>
  );
}

function Log({ path, log }: { path: string; log: readonly LogEntry[] }) {
  const t = useT();
  const box = useRef<HTMLOListElement>(null);
  useLayoutEffect(() => {
    // What has just happened is at the end. The braces matter: newer browsers return a promise here.
    box.current?.scrollTo({ top: box.current.scrollHeight });
  }, [log]);
  if (log.length === 0) return <Empty icon={LogIcon}>{t("sql.noLog", { key: shortcut("runSql") })}</Empty>;
  return <ol ref={box} className="sql-log">{log.map((entry) => <Entry key={entry.id} entry={entry} onShow={(shown) => changeRuns(path, { shown })} />)}</ol>;
}

/** Shows only the rows of a result that have a text in them. */
function TextFilter({ id }: { id: string }) {
  const t = useT();
  const filter = useSheets((all) => all[id]?.filter ?? "");
  return (
    <label className="grid-filter small">
      <Filter size={14} />
      <input
        value={filter} placeholder={t("grid.filterText")} spellCheck={false} onChange={(e) => filterSheet(id, e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && filter) filterSheet(id, "");
          else if (e.key === "Escape" || e.key === "ArrowDown" || e.key === "Enter") focusGrid();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      />
    </label>
  );
}

export function SqlResults({ tab }: { tab: Tab }) {
  const runs = useSql((s) => runsOf(tab.path, s));
  return runs.isOpen ? <Results path={tab.path} runs={runs} /> : null;
}

function Results({ path, runs }: { path: string; runs: Runs }) {
  const t = useT();
  const [size, setSize] = useSize("sql", 300);
  const { shown, results, log } = runs;
  const result = results.find((r) => r.id === shown);
  const show = (id: string) => changeRuns(path, { shown: id });
  const menuFor = (id: string) => (e: React.MouseEvent) => {
    e.preventDefault();
    const isPinned = results.find((r) => r.id === id)?.isPinned;
    const closeAll = async (wanted: (other: string) => boolean) => {
      for (const other of results.filter((r) => wanted(r.id))) await closeResult(path, other.id);
    };
    set({ dialog: { kind: "menu", x: e.clientX, y: e.clientY, items: [
      { label: t(isPinned ? "sql.unpin" : "sql.pin"), run: () => pinResult(path, id) },
      { label: t("actions.closeTab"), separated: true, run: () => void closeResult(path, id).catch(report) },
      { label: t("editor.closeOthers"), disabled: results.length < 2, run: () => void closeAll((other) => other !== id).catch(report) },
      { label: t("editor.closeAll"), run: () => void closeAll(() => true).catch(report) },
    ] } });
  };
  return (
    <>
      <Splitter vertical reversed size={size} min={120} max={900} onChange={setSize} />
      <section className="sql-results" style={{ height: size }}>
        <header className="grid-bar" onMouseDown={keepFocus}>
          <Subtabs active={shown}>
            <div role="tab" aria-selected={!result} className={`subtab ${result ? "" : "active"}`} onMouseDown={() => show("log")}><LogIcon /> <span>{t("sql.log")}</span></div>
            {results.map(({ id, title, isPinned }) => (
              <div
                key={id} role="tab" aria-selected={id === shown} className={`subtab ${id === shown ? "active" : ""}`} onContextMenu={menuFor(id)}
                onMouseDown={(e) => {
                  if (e.button === 0) show(id);
                  if (e.button === 1) void closeResult(path, id).catch(report);
                }}
              >
                <Table /> <span>{title}</span>
                {isPinned
                  ? <button type="button" title={t("sql.unpin")} aria-label={t("sql.unpin")} onMouseDown={(e) => e.stopPropagation()} onClick={() => pinResult(path, id)}><Pin size={12} /></button>
                  : <button type="button" title={t("actions.closeTab")} aria-label={t("actions.closeTab")} onMouseDown={(e) => e.stopPropagation()} onClick={() => void closeResult(path, id).catch(report)}><X size={14} /></button>}
              </div>
            ))}
          </Subtabs>
          <span className="space" />
          {result ? (
            <>
              <EditTools id={result.id} />
              <TextFilter id={result.id} />
              <RefreshButton id={result.id} />
              <IconButton icon={result.isPinned ? PinOff : Pin} label={t(result.isPinned ? "sql.unpin" : "sql.pin")} onClick={() => pinResult(path, result.id)} />
              <ExportButton id={result.id} />
            </>
          ) : <IconButton icon={Trash} label={t("sql.clearLog")} disabled={log.length === 0} onClick={() => clearLog(path)} />}
          <IconButton icon={PanelBottom} label={t("sql.hideResults")} onClick={() => changeRuns(path, { isOpen: false })} />
        </header>
        {result ? <><GridTrouble id={result.id} /><Grid key={result.id} id={result.id} /><GridStatus id={result.id} /></> : <Log path={path} log={log} />}
      </section>
    </>
  );
}
