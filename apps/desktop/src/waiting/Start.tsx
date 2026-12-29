// What the middle of the window shows while no file is open: a line to tell
// an agent what comes next, and the ways into the code.
import { useEffect, useRef, useState } from "react";
import { actions, perform } from "../actions";
import { startActivity, useActivity, useAgentPrograms } from "../activity";
import { Logo } from "../components/common";
import { GrowingText } from "../components/GrowingText";
import { Segments } from "../components/Modal";
import { onDemand } from "../components/onDemand";
import { useT } from "../i18n";
import { ArrowRight, History, type Icon, PageSearch, Search, Shapes } from "../icons";
import { shortcut } from "../shortcuts";
import { get, report, set, useStore } from "../state";
import { greetingAt } from "./greeting";
import "./start.css";

const Running = onDemand(() => import("./AgentCard").then((m) => ({ default: m.Running })));

type Agent = "claude" | "codex";
const LAST = "start.agent";

function Composer() {
  const t = useT();
  const pending = useActivity((s) => s.pending);
  const mayEdit = useActivity((s) => s.projectEdits);
  const isLoading = useStore((s) => s.project?.loading ?? false);
  const [text, write] = useState("");
  const [agent, choose] = useState<Agent>(() => (localStorage.getItem(LAST) === "codex" ? "codex" : "claude"));
  // Looking for the programs can wait until somebody wants to use one.
  const [isNear, approach] = useState(false);
  const programs = useAgentPrograms(isNear);
  const isMissing = programs?.[agent] === null;
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => { if (document.activeElement === document.body && !get().dialog) field.current?.focus({ preventScroll: true }); }, []);
  const go = () => {
    if (pending || isLoading) return;
    if (isMissing) set({ dialog: { kind: "settings", section: "plugins" } });
    else void startActivity(agent, text.trim()).catch(report);
  };
  return (
    <form className="composer" onSubmit={(e) => { e.preventDefault(); go(); }} onFocus={() => approach(true)} onPointerEnter={() => approach(true)}>
      <GrowingText field={field} rows={2} value={text} placeholder={t("start.ask")} aria-label={t("start.askLabel")} onChange={(e) => write(e.target.value)} onEnter={() => { if (text.trim()) go(); }} />
      <footer>
        <Segments label={t("start.agent")} value={agent} choices={[["claude", t("activity.claude")], ["codex", t("activity.codex")]]}
          onChange={(next) => { choose(next); localStorage.setItem(LAST, next); }} />
        <small>{isMissing ? t("activity.chooseProgram") : mayEdit ? t(`activity.edit.${agent}`) : t("activity.inherit")}</small>
        <button type="submit" className="button primary" disabled={pending || isLoading} title={t(text.trim() ? "start.goHint" : "start.goEmpty", { agent: t(`activity.${agent}`) })}>{t("start.go")}<ArrowRight size={16} /></button>
      </footer>
    </form>
  );
}

const ways: [string, Icon, string][] = [["search", Search, "blue"], ["class", Shapes, "teal"], ["recent", History, "purple"], ["find", PageSearch, "orange"]];

export function Start() {
  const t = useT();
  useStore((s) => s.settings.keymap);
  const hasAgents = useStore((s) => !s.settings.disabledPlugins.includes("activity"));
  const current = useActivity((s) => s.current);
  return (
    <div className="no-file">
      <div className="start">
        <h1><Logo size={42} /><span>{t(greetingAt(new Date()))}</span></h1>
        {hasAgents && (current?.running ? current.terminal !== null && <Running terminal={current.terminal} name={t(`activity.${current.kind}`)} /> : <Composer />)}
        <div className="start-actions">
          {ways.map(([id, Sign, tone]) => {
            const action = actions.find((a) => a.id === id);
            const keys = shortcut(id);
            return action && (
              <button key={id} type="button" onClick={() => perform(action)}>
                <Sign className={`ic-${tone}`} /><span>{t(action.title)}</span>{keys && <kbd>{keys}</kbd>}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
