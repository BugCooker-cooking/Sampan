import { useEffect, useRef } from "react";
import { Eraser, GitBranch, History, SquareTerminal, X } from "lucide-react";
import { changeGit, closeView, currentRepository, showLog, useGit } from "../git";
import { baseName } from "../host/platform";
import { useT } from "../i18n";
import { NoRepository } from "./Commit";
import { Empty, IconButton } from "./common";
import { Hide } from "./Hide";
import { Log } from "./Log";

/** The Git panel at the bottom: the history, and what git has said. */
export function Git() {
  const t = useT();
  const views = useGit((s) => s.views);
  const shown = useGit((s) => s.view);
  const hasRepository = useGit((s) => (s.state?.repositories.length ?? 0) > 0);
  const view = views.find((v) => v.id === shown) ?? (shown === "console" ? undefined : views[0]);
  const isConsole = shown === "console";
  const hasLog = views.some((v) => v.path === null);
  const openLog = () => {
    const repo = currentRepository();
    if (repo) showLog(repo.root);
  };
  useEffect(() => {
    if (hasRepository && views.length === 0 && !isConsole) openLog();
  }, [hasRepository, views.length, isConsole]);
  return (
    <section className="panel git">
      <header className="panel-header">
        <h2>{t("panel.git")}</h2>
        <div className="subtabs">
          {!hasLog && hasRepository && <div className="subtab" onClick={openLog}><GitBranch size={13} /> <span>{t("git.log")}</span></div>}
          {views.map((v) => (
            <div key={v.id} className={`subtab ${v === view ? "active" : ""}`} title={v.path ?? v.repo} onClick={() => changeGit({ view: v.id })}>
              {v.path === null ? <GitBranch size={13} /> : <History size={13} />}
              <span>{v.path === null ? t("git.log") : baseName(v.path)}</span>
              {v.path !== null && <button type="button" aria-label={t("actions.closeTab")} onClick={(e) => { e.stopPropagation(); closeView(v.id); }}><X size={12} /></button>}
            </div>
          ))}
          <div className={`subtab ${isConsole ? "active" : ""}`} onClick={() => changeGit({ view: "console" })}><SquareTerminal size={13} /> <span>{t("git.console")}</span></div>
        </div>
        <div className="tools">
          {isConsole && <IconButton icon={Eraser} label={t("git.clearConsole")} onClick={() => changeGit({ output: [] })} />}
          <Hide />
        </div>
      </header>
      {isConsole ? <Output /> : view ? <Log key={view.id} view={view} /> : <NoRepository />}
    </section>
  );
}

function Output() {
  const t = useT();
  const output = useGit((s) => s.output);
  const box = useRef<HTMLDivElement>(null);
  const isAtEnd = useRef(true);
  useEffect(() => {
    if (box.current && isAtEnd.current) box.current.scrollTop = box.current.scrollHeight;
  }, [output]);
  if (output.length === 0) return <Empty icon={SquareTerminal}>{t("git.consoleEmpty")}</Empty>;
  return (
    <div className="git-output mono" ref={box} onScroll={({ currentTarget: el }) => void (isAtEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 30)}>
      {output.map((line, i) => <div key={i} className={line.startsWith("$ ") ? "command" : /^(error|fatal)\b/.test(line) ? "bad" : ""}>{line || " "}</div>)}
    </div>
  );
}
