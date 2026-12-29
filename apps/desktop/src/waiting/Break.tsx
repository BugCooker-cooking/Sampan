// A short break while the agent is at work: a circle to breathe with, and
// word from the agent once it stops.
import { useEffect, useState } from "react";
import { Modal } from "../components/Modal";
import { showTerminal } from "../consoles";
import { closeDialog } from "../editor/documents";
import { useT } from "../i18n";
import { Check, Console } from "../icons";
import { Words } from "./AgentCard";
import { Dots } from "./AgentChip";
import { clockText, foremost, lengthOf, markRead, offerCard, useClock, useTurns } from "./turns";
import "./break.css";

const phases = [["in", 4000], ["hold", 1000], ["out", 6000]] as const;

/** About five breaths a minute, at which the heart calms down. */
function Breath() {
  const t = useT();
  const [step, next] = useState(0);
  const [phase, length] = phases[step % phases.length]!;
  useEffect(() => {
    const timer = setTimeout(() => next(step + 1), length);
    return () => clearTimeout(timer);
  }, [step, length]);
  const breaths = Math.floor(step / phases.length);
  return (
    <div className="breath" data-phase={phase}>
      <i /><i />
      <p>{t(`break.${phase}`)}<small>{breaths > 0 && t("break.breaths", { count: breaths })}</small></p>
    </div>
  );
}

function leave(): void {
  closeDialog();
  offerCard();
}

export default function Break() {
  const t = useT();
  const turn = foremost(useTurns((s) => s.turns));
  const isBusy = turn?.to === null;
  const now = useClock(isBusy);
  const files = turn?.files.length ?? 0;
  return (
    <Modal title={t("waiting.break")} onClose={leave} footer={<>
      <span className="break-agent" role="status">
        {isBusy ? <span aria-hidden="true"><Dots />{t("waiting.working")}<b>{clockText(lengthOf(turn, now))}</b></span>
          : turn && <span className="done"><Check size={15} />{files ? t("waiting.done.files", { count: files }) : t("waiting.done.none")}</span>}
      </span>
      <button type="button" className={turn && !isBusy ? "button" : "button primary"} onClick={leave}>{t("break.leave")}</button>
      {turn && !isBusy && <button type="button" className="button primary" onClick={() => { markRead(turn); closeDialog(); showTerminal(turn.terminal); }}><Console size={15} />{t("waiting.toTerminal")}</button>}
    </>}>
      <Breath />
      <div className="break-words"><Words turn={turn} /></div>
    </Modal>
  );
}
