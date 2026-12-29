import type { CSSProperties } from "react";
import { useT } from "../i18n";
import { Download, RotateCcw } from "../icons";
import { set } from "../state";
import { useUpdate } from "../update";

/** Says that there is a new version, and how far it has come. */
export function UpdatePill() {
  const t = useT();
  const { news, stage, received, total } = useUpdate();
  if (!news) return null;
  const part = total ? Math.min(1, received / total) : 0;
  const isReady = stage === "ready" || stage === "leaving";
  const label = t(isReady ? "update.pillReady" : "update.pill", { version: news.version });
  return (
    <button type="button" className="update-pill" data-stage={stage} title={label} aria-label={label} style={{ "--part": `${part * 100}%` } as CSSProperties}
      onClick={() => set({ dialog: { kind: "update" } })}>
      {isReady ? <RotateCcw size={14} /> : <Download size={14} />}
      <span>{stage === "loading" && total ? `${Math.floor(part * 100)}%` : label}</span>
    </button>
  );
}
