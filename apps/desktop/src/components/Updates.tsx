// What a new version brings, and the way to it.
import { type CSSProperties, useEffect, useState } from "react";
import { closeDialog } from "../editor/documents";
import { languageOf, useT } from "../i18n";
import { Copy, Spinner } from "../icons";
import { blocksOf, notesIn } from "../releaseNotes";
import { report, set, toast, useStore } from "../state";
import { checkForUpdate, loadUpdate, type News, reasonOf, releasesPage, restartIntoUpdate, skipUpdate, useUpdate } from "../update";
import { IconButton } from "./common";
import { Modal } from "./Modal";
import "./updates.css";

const megabytes = (bytes: number) => `${(bytes / 1024 / 1024).toFixed(1)} MB`;

function ReleasesPage() {
  const t = useT();
  const copy = () => void navigator.clipboard.writeText(releasesPage).then(() => toast(t("update.copied")), report);
  return <div className="copyable"><code>{releasesPage}</code><IconButton icon={Copy} label={t("update.copy")} onClick={copy} /></div>;
}

function Notes({ news }: { news: News }) {
  const language = useStore((s) => languageOf(s.settings.language));
  return (
    <div className="update-notes" tabIndex={0}>
      {blocksOf(notesIn(language, news.notes)).map((block, i) => (block.kind === "list"
        ? <ul key={i}>{block.items.map((item, n) => <li key={n}>{item}</li>)}</ul>
        : block.kind === "heading" ? <h3 key={i}>{block.text}</h3> : <p key={i}>{block.text}</p>))}
    </div>
  );
}

function dateText(date: string | null, language: string): string | null {
  const day = new Date(date ?? NaN);
  return Number.isNaN(day.getTime()) ? null : new Intl.DateTimeFormat(language, { dateStyle: "medium" }).format(day);
}

export function UpdateDialog() {
  const t = useT();
  const { news, stage, received, total, failure } = useUpdate();
  const installed = useStore((s) => s.info?.version);
  const language = useStore((s) => languageOf(s.settings.language));
  // It was skipped or withdrawn.
  useEffect(() => { if (!news) closeDialog(); }, [news]);
  if (!news) return null;
  const isLeaving = stage === "leaving";
  const date = dateText(news.date, language);
  const way = stage === "loading" ? (total ? Math.min(1, received / total) : 0) : 1;
  return (
    <Modal title={t("update.title", { version: news.version })} onClose={() => { if (!isLeaving) closeDialog(); }} footer={
      isLeaving ? undefined
        : stage === "ready" ? <>
          <button type="button" className="button" onClick={closeDialog}>{t("update.later")}</button>
          <button type="button" className="button primary" autoFocus onClick={() => void restartIntoUpdate().catch(report)}>{t("update.restart")}</button>
        </>
        : stage === "loading" ? <button type="button" className="button" autoFocus onClick={closeDialog}>{t("update.background")}</button>
        : <>
          <button type="button" className="button update-skip" onClick={skipUpdate}>{t("update.skip")}</button>
          <button type="button" className="button" onClick={closeDialog}>{t("update.later")}</button>
          <button type="button" className="button primary" autoFocus onClick={() => void loadUpdate()}>{t("update.load")}</button>
        </>
    }>
      {stage !== "news" && <div className="update-way" data-endless={stage === "loading" && !total || undefined} style={{ "--way": way } as CSSProperties} role="progressbar"
        aria-label={t("update.load")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={stage === "loading" && !total ? undefined : Math.round(way * 100)} />}
      <p className="update-about" role="status">
        {isLeaving ? t("update.leaving")
          : stage === "ready" ? t("update.ready")
          : stage === "loading" ? t(total ? "update.loadingOf" : "update.loading", { received: megabytes(received), total: megabytes(total ?? 0) })
          : <>{installed && <span>{t("update.now", { version: installed })}</span>}{date && <span>{t("update.date", { date })}</span>}</>}
      </p>
      {failure && <div className="update-failure" role="alert"><p>{t("update.failed", { message: failure })}</p><p>{t("update.manual")}</p><ReleasesPage /></div>}
      {(stage === "news" || stage === "loading") && news.notes.trim() && <Notes news={news} />}
    </Modal>
  );
}

/** In the settings: which version this is, and whether there is a later one. */
export function VersionCheck() {
  const t = useT();
  const { news, isChecking, isPossible } = useUpdate();
  const installed = useStore((s) => s.info?.version);
  const [answer, tell] = useState("");
  const check = () => {
    tell("");
    checkForUpdate().then((found) => tell(found ? "" : t("update.none")), (e) => tell(t("update.unreachable", { message: reasonOf(e) })));
  };
  return (
    <div className="update-check">
      <div>
        <b>{installed}</b>
        {isPossible && <button type="button" className="button" disabled={isChecking} onClick={check}>{isChecking ? <><Spinner className="spin" size={14} />{t("update.checking")}</> : t("update.check")}</button>}
        {news && !isChecking && <button type="button" className="button primary" onClick={() => set({ dialog: { kind: "update" } })}>{t("update.show")}</button>}
      </div>
      {isPossible ? <p className="hint" role="status">{news && !isChecking ? t("update.some", { version: news.version }) : answer}</p>
        : <><p className="hint">{t("update.off")}</p><ReleasesPage /></>}
    </div>
  );
}
