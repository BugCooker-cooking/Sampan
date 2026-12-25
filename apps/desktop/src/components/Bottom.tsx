import { useEffect, useRef, useState } from "react";
import {
  Maximize, ChevronDown, CircleAlert, CircleCheck, CircleDot, Console, Eye, Hammer, MatchCase, OctagonX, Play, Plus, Regex, Rerun, Sparkles, Spinner, Stop, TriangleAlert, WholeWord, X,
} from "../icons";
import type { RunInfo } from "../bindings/RunInfo";
import type { TextMatch } from "../bindings/TextMatch";
import { closeTerminal, terminalCompanion, mount, newTerminal, terminalConsole } from "../consoles";
import { startActivity, useActivity } from "../activity";
import { open, resumeTerminalInput } from "../editor/documents";
import { call } from "../host/api";
import { baseName, folderOf, relativePath } from "../host/platform";
import { useT } from "../i18n";
import { build, forgetRun, runAgain, stopRun } from "../running";
import { get, projectId, report, set, useStore } from "../state";
import { Empty, FileIcon, IconButton, Menu, Rows, Subtabs } from "./common";
import { Debug } from "./Debug";
import { Git } from "./Git";
import { Hide } from "./Hide";
import { Hierarchy } from "./Hierarchy";
import { RunOutput } from "./RunOutput";
import { useTerminalTools } from "./TerminalTools";
import { FailedAgain, TestRunIcon, Tests } from "./Tests";

export function Bottom() {
  const bottom = useStore((s) => s.bottom);
  if (bottom === "run") return <Runs />;
  if (bottom === "debug") return <Debug />;
  if (bottom === "problems") return <Problems />;
  if (bottom === "find") return <Find />;
  if (bottom === "terminal") return <Terminals />;
  if (bottom === "git") return <Git />;
  if (bottom === "hierarchy") return <Hierarchy />;
  return null;
}

// ---- programs ----------------------------------------------------------------

function RunStateIcon({ run }: { run: RunInfo }) {
  if (run.state === "building" || run.state === "stopping") return <Spinner className="spin" />;
  if (run.tests && run.state === "exited") return <TestRunIcon run={run} />;
  if (run.state === "running") return <CircleDot className="tone-green" />;
  return run.exitCode === 0 ? <CircleCheck className="tone-plain" /> : <OctagonX className="tone-red" />;
}

function Runs() {
  const t = useT();
  const all = useStore((s) => s.runs);
  const runs = all.filter((r) => !r.debug);
  const activeRun = useStore((s) => s.activeRun);
  const run = runs.find((r) => r.id === activeRun) ?? runs.at(-1);
  const status = (r: RunInfo) =>
    r.state !== "exited" ? t(r.tests && r.state === "running" ? "tests.running" : `run.${r.state}`) : r.tests ? "" : r.exitCode === null ? t("run.exited") : t("run.exitCode", { code: r.exitCode });
  return (
    <section className="panel">
      <header className="panel-header">
        <h2>{t("panel.run")}</h2>
        <Subtabs active={run?.id}>
          {runs.map((r) => (
            <div key={r.id} className={`subtab ${r.id === run?.id ? "active" : ""}`} title={r.title} onClick={() => set({ activeRun: r.id })}>
              <RunStateIcon run={r} /> <span>{r.title}</span>
              {r.state === "exited" && <button type="button" aria-label={t("actions.closeTab")} onClick={(e) => { e.stopPropagation(); forgetRun(r.id); }}><X size={14} /></button>}
            </div>
          ))}
        </Subtabs>
        <div className="tools">
          {run && <span className="run-status">{status(run)}</span>}
          {run && <IconButton icon={Rerun} label={t("run.again")} onClick={() => void runAgain(run).catch(report)} />}
          {run?.tests && <FailedAgain run={run} />}
          {run && run.state !== "exited" && <IconButton icon={Stop} label={t(run.state === "stopping" ? "run.kill" : "title.stop")} onClick={() => void stopRun(run.id).catch(report)} />}
          <Hide />
        </div>
      </header>
      {!run ? <Empty icon={Play}>{t("run.none")}</Empty> : run.tests ? <Tests key={run.id} run={run} /> : <RunOutput key={run.id} id={run.id} />}
    </section>
  );
}

// ---- terminals -----------------------------------------------------------------

function AgentMenu() {
  const t = useT();
  const [at, show] = useState<{ x: number; y: number } | null>(null);
  const visible = useStore((s) => s.right === "activity");
  const disabled = useStore((s) => s.settings.disabledPlugins.includes("activity"));
  const { current, pending, projectEdits } = useActivity();
  const hint = t(projectEdits ? "activity.editProject" : "activity.inherit");
  if (disabled) return null;
  return <>
    <button type="button" className={`terminal-agent${visible ? " active" : ""}`} disabled={pending}
      title={t(current ? "activity.tooltip" : "activity.terminalMenu")} onClick={(event) => {
        if (current) return set({ right: visible ? null : "activity" });
        const box = event.currentTarget.getBoundingClientRect();
        show({ x: box.left, y: box.bottom + 3 });
      }}>
      <Sparkles />{t("tools.activity")}{current ? <span>{current.files.length}</span> : <ChevronDown size={13} />}
    </button>
    {at && <Menu {...at} onClose={() => show(null)} items={[
      { label: t("activity.startCodex"), hint, icon: <Sparkles />, run: () => void startActivity("codex") },
      { label: t("activity.startClaude"), hint, icon: <Sparkles />, run: () => void startActivity("claude") },
      { label: t("activity.shell"), icon: <Console />, run: () => void startActivity("shell") },
      { label: t("activity.watch"), icon: <Eye />, separated: true, run: () => void startActivity("watch") },
    ]} />}
  </>;
}

export function Terminals({ expanded = false }: { expanded?: boolean }) {
  const t = useT();
  const terminals = useStore((s) => s.terminals);
  const active = useStore((s) => s.activeTerminal);
  const exit = terminals.find((t) => t.id === active)?.exit;
  const box = useRef<HTMLDivElement>(null);
  const session = active === null ? undefined : terminalConsole(active);
  const tools = useTerminalTools(session?.terminal);
  useEffect(() => {
    // A shell can exit while the user types in another panel. Switching the
    // mounted xterm in that case must not redirect those keystrokes.
    if (session && box.current) return mount(session, box.current, tools.finding || get().focused !== "terminal");
  }, [session]);
  return (
    <section className="panel terminal-panel"
      onPointerDownCapture={resumeTerminalInput} onFocusCapture={resumeTerminalInput}
      onPasteCapture={resumeTerminalInput} onCompositionStartCapture={resumeTerminalInput}
      onKeyDownCapture={(e) => { resumeTerminalInput(); tools.onKeyDownCapture(e); }}>
      <header className="panel-header">
        <h2><Console size={16} />{t("panel.terminal")}</h2>
        <Subtabs active={active}>
          {terminals.map((x) => (
            <div key={x.id} className={`subtab ${x.id === active ? "active" : ""}`} data-running={x.exit === undefined} title={t("terminal.cycle") + "  Ctrl+Tab"}
              onClick={() => x.id === active ? tools.focus() : set({ activeTerminal: x.id })}>
              <span>{x.title}</span>
              <button type="button" aria-label={t("actions.closeTab")} onClick={(e) => { e.stopPropagation(); closeTerminal(x.id); }}><X size={14} /></button>
            </div>
          ))}
          <IconButton icon={Plus} label={t("terminal.new")} onClick={() => void newTerminal(get().project?.root ?? "").catch(report)} />
        </Subtabs>
        <div className="tools">
          {exit !== undefined && <span className="run-status">{exit === null ? t("run.exited") : t("run.exitCode", { code: exit })}</span>}
          {!expanded && <AgentMenu />}{tools.buttons}
          {!expanded && <>
            <IconButton icon={Maximize} label={t("companion.terminal")} onClick={() => void terminalCompanion().catch(report)} />
            <Hide />
          </>}
        </div>
      </header>
      {tools.controls}
      <div className="console-box" ref={box} onContextMenuCapture={tools.onContextMenuCapture} />
    </section>
  );
}

// ---- problems --------------------------------------------------------------------

function Problems() {
  const t = useT();
  const problems = useStore((s) => s.problems);
  const building = useStore((s) => s.building);
  const root = useStore((s) => s.project?.root ?? "");
  return (
    <section className="panel">
      <header className="panel-header">
        <h2>{t("panel.problems")}</h2>
        {building && <span className="run-status"><Spinner className="spin" /> {t("problems.building")}</span>}
        <div className="tools">
          <IconButton icon={Hammer} label={t("problems.build")} disabled={building} onClick={() => void build().catch(report)} />
          <Hide />
        </div>
      </header>
      <Rows
        items={problems} empty={!building && <Empty icon={CircleCheck}>{t("problems.none")}</Empty>}
        render={(p, i, style) => (
          <div key={i} className="row" style={{ ...style, paddingLeft: 12 }} title={p.message} onClick={() => void open({ path: p.path, libraryType: null, span: p.span }).catch(report)}>
            {p.severity === "error" ? <CircleAlert className="icon tone-red" /> : <TriangleAlert className="icon tone-yellow" />}
            <span className="name">{p.message.replace(/\n/g, "  ")}</span>
            <span className="detail">{baseName(p.path)}:{p.span.line + 1}</span>
            <span className="detail faint">{relativePath(root, folderOf(p.path))}</span>
          </div>
        )}
      />
    </section>
  );
}

// ---- finding ---------------------------------------------------------------------

type FindRow = { kind: "file"; path: string; count: number } | { kind: "match"; match: TextMatch };

function Find() {
  const t = useT();
  const { query, usagesOf, matches, truncated, searched } = useStore((s) => s.find);
  const root = useStore((s) => s.project?.root ?? "");
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const input = useRef<HTMLInputElement>(null);
  const [error, setError] = useState("");
  const [searching, setSearching] = useState(false);

  useEffect(() => {
    if (usagesOf) return;
    const selection = getSelection()?.toString() ?? "";
    if (selection && !selection.includes("\n")) change({ text: selection });
    input.current?.focus();
    input.current?.select();
    // Only when the panel opens or goes back from usages to searching.
  }, [usagesOf]);

  const change = (part: Partial<typeof query>) => {
    set((s) => ({ find: { ...s.find, query: { ...s.find.query, ...part }, usagesOf: null } }));
  };

  useEffect(() => {
    if (usagesOf) return;
    let live = true;
    setError("");
    setSearching(!!query.text);
    const timer = setTimeout(() => {
      void call("search.text", { project: projectId(), ...query }).then((found) => {
        if (!live) return;
        setSearching(false);
        set((s) => ({ find: { ...s.find, ...found, searched: query.text !== "" } }));
      }, (e: unknown) => {
        if (!live) return;
        setSearching(false);
        setError(e instanceof Error ? e.message : String(e));
        set((s) => ({ find: { ...s.find, matches: [], truncated: false, searched: false } }));
      });
    }, 160);
    return () => { live = false; clearTimeout(timer); };
  }, [query, usagesOf]);

  const groups = new Map<string, TextMatch[]>();
  for (const match of matches) {
    const list = groups.get(match.path);
    if (list) list.push(match);
    else groups.set(match.path, [match]);
  }
  const rows: FindRow[] = [...groups].flatMap(([path, found]) => [
    { kind: "file" as const, path, count: found.length },
    ...(collapsed.has(path) ? [] : found.map((match) => ({ kind: "match" as const, match }))),
  ]);
  const summary = !searched ? "" : matches.length === 0 ? t("find.none") : truncated ? t("find.truncated", { count: matches.length }) : t("find.count", { count: matches.length, files: groups.size });

  return (
    <section className="panel">
      <header className="panel-header find-header">
        {usagesOf ? <h2 className="usages">{t("find.usages", { name: usagesOf })}</h2> : (
          <>
            <div className="field wide">
              <input ref={input} value={query.text} onChange={(e) => change({ text: e.target.value })} placeholder={t("find.placeholder")} spellCheck={false} />
              <IconButton icon={MatchCase} label={t("find.case")} active={query.caseSensitive} onClick={() => change({ caseSensitive: !query.caseSensitive })} />
              <IconButton icon={WholeWord} label={t("find.word")} active={query.wholeWord} onClick={() => change({ wholeWord: !query.wholeWord })} />
              <IconButton icon={Regex} label={t("find.regex")} active={query.regex} onClick={() => change({ regex: !query.regex })} />
            </div>
            <div className="field find-filter"><input aria-label={t("find.directory")} value={query.directory} onChange={(e) => change({ directory: e.target.value })} placeholder={t("find.directory")} spellCheck={false} /></div>
            <div className="field find-filter"><input aria-label={t("find.extensions")} title={t("find.masks")} value={query.extensions} onChange={(e) => change({ extensions: e.target.value })} placeholder={t("find.extensions")} spellCheck={false} /></div>
          </>
        )}
        {!usagesOf && error ? <span className="run-status bad" title={error}>{t("find.invalid")}</span>
          : <span className="run-status">{!usagesOf && searching ? t("find.searching") : summary}</span>}
        <div className="tools"><Hide /></div>
      </header>
      <Rows
        items={rows}
        render={(row, i, style) => {
          if (row.kind === "file") {
            const isOpen = !collapsed.has(row.path);
            const toggle = () => setCollapsed((all) => {
              const next = new Set(all);
              if (!next.delete(row.path)) next.add(row.path);
              return next;
            });
            return (
              <div key={row.path} className="row file" style={{ ...style, paddingLeft: 8 }} onClick={toggle}>
                <span className="chevron"><ChevronDown style={{ transform: isOpen ? "" : "rotate(-90deg)" }} /></span>
                <FileIcon name={row.path} kind={row.path.endsWith(".java") ? "class" : null} />
                <span className="name">{baseName(row.path)}</span><span className="count">{row.count}</span>
                <span className="detail faint">{relativePath(root, folderOf(row.path))}</span>
              </div>
            );
          }
          const { match } = row;
          return (
            <div key={i} className="row match" style={{ ...style, paddingLeft: 34 }} onClick={() => void open({ path: match.path, libraryType: null, span: match.span }).catch(report)}>
              <span className="line-number">{match.span.line + 1}</span>
              <code>{match.lineText.slice(0, match.start)}<mark>{match.lineText.slice(match.start, match.end)}</mark>{match.lineText.slice(match.end)}</code>
            </div>
          );
        }}
      />
    </section>
  );
}
