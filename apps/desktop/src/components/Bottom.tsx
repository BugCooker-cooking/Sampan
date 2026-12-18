import { useEffect, useRef, useState } from "react";
import {
  CaseSensitive, ChevronDown, CircleAlert, CircleCheck, CircleDot, Hammer, LoaderCircle, OctagonX, Play, Plus, Regex, RotateCw, Square, TriangleAlert, WholeWord, X,
} from "lucide-react";
import type { RunInfo } from "../bindings/RunInfo";
import type { TextMatch } from "../bindings/TextMatch";
import { closeTerminal, mount, newTerminal, terminalConsole } from "../consoles";
import { open } from "../editor/documents";
import { call } from "../host/api";
import { baseName, folderOf, relativePath } from "../host/platform";
import { useT } from "../i18n";
import { build, forgetRun, runAgain, stopRun } from "../running";
import { get, projectId, report, set, useStore } from "../state";
import { Empty, FileIcon, IconButton, Rows, Subtabs } from "./common";
import { Debug } from "./Debug";
import { Git } from "./Git";
import { Hide } from "./Hide";
import { RunOutput } from "./RunOutput";
import { FailedAgain, TestRunIcon, Tests } from "./Tests";

export function Bottom() {
  const bottom = useStore((s) => s.bottom);
  if (bottom === "run") return <Runs />;
  if (bottom === "debug") return <Debug />;
  if (bottom === "problems") return <Problems />;
  if (bottom === "find") return <Find />;
  if (bottom === "terminal") return <Terminals />;
  if (bottom === "git") return <Git />;
  return null;
}

// ---- programs ----------------------------------------------------------------

function RunStateIcon({ run }: { run: RunInfo }) {
  if (run.state === "building" || run.state === "stopping") return <LoaderCircle className="spin" size={13} />;
  if (run.tests && run.state === "exited") return <TestRunIcon run={run} />;
  if (run.state === "running") return <CircleDot className="tone-green" size={13} />;
  return run.exitCode === 0 ? <CircleCheck className="tone-plain" size={13} /> : <OctagonX className="tone-red" size={13} />;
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
              {r.state === "exited" && <button type="button" aria-label={t("actions.closeTab")} onClick={(e) => { e.stopPropagation(); forgetRun(r.id); }}><X size={12} /></button>}
            </div>
          ))}
        </Subtabs>
        <div className="tools">
          {run && <span className="run-status">{status(run)}</span>}
          {run && <IconButton icon={RotateCw} label={t("run.again")} onClick={() => void runAgain(run).catch(report)} />}
          {run?.tests && <FailedAgain run={run} />}
          {run && run.state !== "exited" && <IconButton icon={Square} label={t(run.state === "stopping" ? "run.kill" : "title.stop")} onClick={() => void stopRun(run.id).catch(report)} />}
          <Hide />
        </div>
      </header>
      {!run ? <Empty icon={Play}>{t("run.none")}</Empty> : run.tests ? <Tests key={run.id} run={run} /> : <RunOutput key={run.id} id={run.id} />}
    </section>
  );
}

// ---- terminals -----------------------------------------------------------------

function Terminals() {
  const t = useT();
  const terminals = useStore((s) => s.terminals);
  const active = useStore((s) => s.activeTerminal);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const console = active === null ? undefined : terminalConsole(active);
    if (console && box.current) return mount(console, box.current);
  }, [active]);
  return (
    <section className="panel">
      <header className="panel-header">
        <h2>{t("panel.terminal")}</h2>
        <Subtabs active={active}>
          {terminals.map((x) => (
            <div key={x.id} className={`subtab ${x.id === active ? "active" : ""}`} onClick={() => set({ activeTerminal: x.id })}>
              <span>{x.title}</span>
              <button type="button" aria-label={t("actions.closeTab")} onClick={(e) => { e.stopPropagation(); closeTerminal(x.id); }}><X size={12} /></button>
            </div>
          ))}
          <IconButton icon={Plus} label={t("terminal.new")} onClick={() => void newTerminal(get().project?.root ?? "").catch(report)} />
        </Subtabs>
        <div className="tools"><Hide /></div>
      </header>
      <div className="console-box" ref={box} />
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
        {building && <span className="run-status"><LoaderCircle className="spin" size={13} /> {t("problems.building")}</span>}
        <div className="tools">
          <IconButton icon={Hammer} label={t("problems.build")} disabled={building} onClick={() => void build().catch(report)} />
          <Hide />
        </div>
      </header>
      <Rows
        items={problems} empty={!building && <Empty icon={CircleCheck}>{t("problems.none")}</Empty>}
        render={(p, i, style) => (
          <div key={i} className="row" style={{ ...style, paddingLeft: 12 }} title={p.message} onClick={() => void open({ path: p.path, libraryType: null, span: p.span }).catch(report)}>
            {p.severity === "error" ? <CircleAlert className="icon tone-red" size={14} /> : <TriangleAlert className="icon tone-yellow" size={14} />}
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
  const latest = useRef(0);

  useEffect(() => {
    if (usagesOf) return;
    const selection = getSelection()?.toString() ?? "";
    if (selection && !selection.includes("\n")) change({ text: selection });
    input.current?.focus();
    input.current?.select();
    // Only when the panel opens or goes back from usages to searching.
  }, [usagesOf]);

  const change = (part: Partial<typeof query>) => {
    const next = { ...get().find.query, ...part };
    set((s) => ({ find: { ...s.find, query: next, usagesOf: null } }));
    const request = ++latest.current;
    setTimeout(() => {
      if (request !== latest.current) return;
      call("search.text", { project: projectId(), ...next }).then((found) => {
        if (request === latest.current) set((s) => ({ find: { ...s.find, ...found, searched: next.text !== "" } }));
      }, (e) => next.regex || report(e));
    }, 160);
  };

  const groups = new Map<string, TextMatch[]>();
  for (const match of matches) groups.set(match.path, [...(groups.get(match.path) ?? []), match]);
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
              <IconButton icon={CaseSensitive} label={t("find.case")} active={query.caseSensitive} onClick={() => change({ caseSensitive: !query.caseSensitive })} />
              <IconButton icon={WholeWord} label={t("find.word")} active={query.wholeWord} onClick={() => change({ wholeWord: !query.wholeWord })} />
              <IconButton icon={Regex} label={t("find.regex")} active={query.regex} onClick={() => change({ regex: !query.regex })} />
            </div>
            <div className="field"><input value={query.extensions} onChange={(e) => change({ extensions: e.target.value })} placeholder={t("find.extensions")} spellCheck={false} /></div>
          </>
        )}
        <span className="run-status">{summary}</span>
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
                <span className="chevron"><ChevronDown size={13} style={{ transform: isOpen ? "" : "rotate(-90deg)" }} /></span>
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
