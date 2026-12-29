// What the agent is doing, in the status bar: how long it has been at work,
// and that it has stopped. Nothing at all while there is nothing to say.
import { useT } from "../i18n";
import { Check } from "../icons";
import { useStore } from "../state";
import { clockText, closeCard, foremost, lengthOf, toggleCard, underWay, useClock, useTurns } from "./turns";
import "./agent.css";

export const Dots = () => <span className="agent-dots" aria-hidden="true"><i /><i /><i /></span>;

export function AgentChip() {
  return useStore((s) => s.settings.waiting.status) ? <Chip /> : null;
}

function Chip() {
  const t = useT();
  const { turns, card } = useTurns();
  const turn = foremost(turns);
  const isBusy = turn?.to === null;
  const now = useClock(isBusy);
  if (!turn) return null;
  const files = turn.files.length;
  const others = underWay(turns).length - (isBusy ? 1 : 0);
  return (
    <button type="button" className="agent-chip" data-state={isBusy ? "busy" : "done"} aria-expanded={card !== null} title={t(card ? "waiting.close" : "waiting.open")} onClick={toggleCard}
      onKeyDown={(e) => { if (e.key === "Escape" && card) { e.stopPropagation(); closeCard(); } }}>
      {isBusy ? <><Dots />{t("waiting.working")}<b>{clockText(lengthOf(turn, now))}</b>{files > 0 && <span>{t("waiting.files", { count: files })}</span>}</>
        : <><Check size={14} />{files ? t("waiting.done.files", { count: files }) : t("waiting.done.none")}</>}
      {others > 0 && <span title={t("waiting.more", { count: others })}>+{others}</span>}
    </button>
  );
}
