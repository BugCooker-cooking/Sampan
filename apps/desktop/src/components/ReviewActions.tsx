import { receiveActivity, reviewNext, setFollowing, useActivity } from "../activity";
import type { Activity } from "../bindings/Activity";
import type { ActivityFile } from "../bindings/ActivityFile";
import type { ReviewHunk } from "../bindings/ReviewHunk";
import { kept, reveal } from "../editor/documents";
import { call, HostFailure } from "../host/api";
import { relativePath } from "../host/platform";
import { Check, Undo } from "../icons";
import { t, useT } from "../i18n";
import { ask, get, projectId, report, type Tab, toast, useStore } from "../state";
import "./review.css";

interface Part {
  id: string;
  hunk: ReviewHunk;
  index: number;
}

function excerpt({ id, hunk }: Part) {
  const data = kept(id);
  if (!data) return "";
  const lines = (text: string, start: number, count: number, prefix: string) =>
    text.split("\n").slice(start - 1, start - 1 + count).map((line) => prefix + " " + line);
  return [
    ...lines(data.original ?? "", hunk.before, hunk.removed, "−"),
    ...lines(data.state.doc.toString(), hunk.after, hunk.added, "+"),
  ].join("\n");
}

async function decide(state: Activity, keep: boolean, file?: ActivityFile, part?: Part) {
  const { session } = state;
  const project = projectId();
  const files = file ? [file] : state.files;
  const blocked = () => get().tabs.some((tab) => files.some((f) => f.path === tab.path &&
    (tab.dirty || tab.trouble === "conflict" || (tab.trouble === "deleted" && f.kind !== "deleted"))));
  if (blocked()) return toast(t("review.unsaved"), true);
  setFollowing(false);
  const label = t(keep ? part ? "review.keepPart" : file ? "review.keepFile" : "review.keepAll"
    : part ? "review.undoPart" : file ? "review.undoFile" : "review.undoAll");
  const root = get().project?.root ?? "";
  const names = files.map((f) => t(`activity.${f.kind}`) + "   " + relativePath(root, f.path)).join("\n");
  const answer = await ask<string>((done) => ({
    kind: "choice", title: label, done,
    text: t(keep ? "review.explainKeep" : file?.mixed ? "review.mixedWarning" : part ? "review.explainPart" : "review.explainUndo"),
    details: names + (part ? "\n\n" + excerpt(part) : ""),
    choices: [{ id: "apply", label, look: keep ? "primary" : "danger" }],
  }));
  if (answer !== "apply" || project !== projectId() || useActivity.getState().pending) return;
  if (blocked()) return toast(t("review.unsaved"), true);
  useActivity.setState({ pending: true });
  try {
    const next = await call("activity.decide", { project, session, revision: file?.revision ?? state.revision,
      path: file?.path, hunk: part?.index, keep });
    if (project !== projectId()) return;
    receiveActivity(project, session, next);
    if (file && next.files.some((f) => f.path === file.path)) await reviewNext(file.path, 0);
    toast(t("review.applied", { count: next.files.length }));
  } catch (e) {
    if (e instanceof HostFailure && (e.code === "conflict" || e.code === "gone")) toast(t("review.conflict"), true);
    else report(e);
  } finally {
    if (project === projectId()) useActivity.setState({ pending: false });
  }
}

export function ReviewAll({ state }: { state: Activity }) {
  const t = useT();
  const pending = useActivity((s) => s.pending);
  const mixed = state.files.some((f) => f.mixed);
  return <div className="review-all">
    <button type="button" disabled={pending} onClick={() => void decide(state, true).catch(report)}><Check size={14} />{t("review.keepAll")}</button>
    <button type="button" className="undo" disabled={pending || mixed} title={mixed ? t("review.mixed") : undefined}
      onClick={() => void decide(state, false).catch(report)}><Undo size={14} />{t("review.undoAll")}</button>
  </div>;
}

/** The text and part numbers come from the same host snapshot. CodeMirror's
 * visual diff may group nearby lines differently, especially in large files. */
export function ReviewFile({ state, file, tab }: { state: Activity; file: ActivityFile; tab: Tab }) {
  const t = useT();
  const line = useStore((s) => s.cursor.line);
  const pending = useActivity((s) => s.pending);
  const hunks = kept(tab.id)?.hunks ?? [];
  const multiple = file.kind === "modified" && (hunks.length > 1 || file.mixed && hunks.length > 0);
  const index = hunks.reduce((nearest, h, i) => h.after <= line ? i : nearest, 0);
  const act = (keep: boolean, partial = false) => void decide(state, keep, file, partial ? { id: tab.id, index, hunk: hunks[index]! } : undefined).catch(report);
  return <div className="review-actions">
    {multiple && <>
      <select aria-label={t("review.choose")} value={index}
        onChange={(e) => reveal({ line: hunks[Number(e.currentTarget.value)]!.after - 1, column: 0, endColumn: 0 })}>
        {hunks.map((h, i) => <option key={i} value={i}>{t("review.hunk", { line: h.after, added: h.added, removed: h.removed })}</option>)}
      </select>
      <button type="button" disabled={pending} onClick={() => act(true, true)}>{t("review.keepPart")}</button>
      <button type="button" disabled={pending} className="undo" onClick={() => act(false, true)}>{t("review.undoPart")}</button>
    </>}
    {file.mixed && <span className="warn">{t("review.mixed")}</span>}
    <span className="space" />
    <button type="button" disabled={pending} onClick={() => act(true)}><Check size={14} />{t("review.keepFile")}</button>
    <button type="button" className="undo" disabled={pending || file.mixed} title={file.mixed ? t("review.mixed") : undefined}
      onClick={() => act(false)}><Undo size={14} />{t("review.undoFile")}</button>
  </div>;
}
