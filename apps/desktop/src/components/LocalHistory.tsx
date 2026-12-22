import { unifiedMergeView } from "@codemirror/merge";
import { useEffect, useState } from "react";
import type { Revision } from "../bindings/Revision";
import type { HistoryPreview } from "../bindings/HistoryPreview";
import { changedOnDisk, closeDialog, open } from "../editor/documents";
import { call } from "../host/api";
import { baseName, relativePath } from "../host/platform";
import { useT } from "../i18n";
import { get, projectId, report, toast, useStore } from "../state";
import { CodeView } from "./CodeView";
import { Modal } from "./Modal";
import "./LocalHistory.css";

export default function LocalHistory({ path }: { path?: string }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const project = projectId();
  const [list, setList] = useState<Revision[]>();
  const [current, select] = useState<Revision>();
  const [snapshot, preview] = useState<HistoryPreview>();
  const [filter, search] = useState(path ? relativePath(root, path) : "");
  const [clear, askClear] = useState(false);
  const [busy, wait] = useState(false);
  const [reload, refresh] = useState(0);
  const [stale, markStale] = useState(false);
  const visible = list?.filter((v) => relativePath(root, v.path).toLowerCase().includes(filter.toLowerCase()));
  const selected = visible?.find((v) => v.id === current?.id) ?? visible?.[0];
  const dirty = useStore((s) => s.tabs.some((tab) => tab.path === selected?.path && tab.dirty));
  useEffect(() => {
    let live = true;
    call("history.list", { project }).then((all) => { if (live) setList(all); }, report);
    return () => { live = false; };
  }, [project]);
  useEffect(() => {
    preview(undefined);
    markStale(false);
    askClear(false);
    if (!selected) return;
    let live = true;
    call("history.preview", { project, id: selected.id }).then((p) => { if (live) preview(p); }, report);
    return () => { live = false; };
  }, [project, selected, reload]);
  const restore = async () => {
    if (!selected || !snapshot || dirty || stale) return;
    wait(true);
    try {
      const file = await call("history.restore", { project, id: selected.id, version: snapshot.version });
      if (project !== projectId()) return;
      closeDialog();
      await changedOnDisk([file]);
      if (project === projectId()) await open({ path: file, libraryType: null });
      toast(t("history.restored", { name: baseName(file) }));
    } catch (e) {
      markStale(true);
      report(e);
    } finally { wait(false); }
  };
  const remove = async () => {
    wait(true);
    try {
      await call("history.clear", { project, confirmed: true });
      setList([]);
      askClear(false);
    } finally { wait(false); }
  };
  const blocked = !selected || !snapshot || busy || dirty || stale || (snapshot.version !== null && snapshot.text === snapshot.current);
  return <Modal title={t("history.name")} wide="extra" onClose={() => { if (!busy) closeDialog(); }}
    footer={clear ? <>
      <span className="history-ask">{t("history.ask")}</span>
      <button type="button" className="button" onClick={() => askClear(false)}>{t("prompt.cancel")}</button>
      <button type="button" className="button danger" disabled={busy} onClick={() => void remove().catch(report)}>{t("history.clear")}</button>
    </> : <>
      <button type="button" className="link history-ask" disabled={!list?.length || busy} onClick={() => askClear(true)}>{t("history.clear")}</button>
      <button type="button" className="button" onClick={closeDialog} disabled={busy}>{t("prompt.cancel")}</button>
      {stale ? <button type="button" className="button primary" onClick={() => refresh(reload + 1)}>{t("history.refresh")}</button>
        : <button type="button" className="button primary" disabled={blocked} onClick={() => void restore()}>{t("history.restore")}</button>}
    </>}>
    <div className="local-history">
      <div className="history-versions">
        <input type="search" value={filter} placeholder={t("history.filter")} aria-label={t("history.filter")} onChange={(e) => { search(e.target.value); select(undefined); }} />
        <div className="history-items">{visible?.map((item) => <button type="button" key={item.id} className={item === selected ? "selected" : ""}
          title={relativePath(root, item.path)} disabled={busy} onClick={() => select(item)}>
          <strong>{baseName(item.path)}</strong><small>{new Date(item.time).toLocaleString()} · {t(item.deleted ? "history.deleted" : "history.edited")}</small>
        </button>)}</div>
      </div>
      <div className="history-diff">
        {selected && snapshot ? <>
          <header title={selected.path}>{relativePath(root, selected.path)}</header>
          <p>{dirty ? t("editor.cannotClose", { name: baseName(selected.path) }) : t(snapshot.version ? "history.compare" : "history.missing")}</p>
          <CodeView key={selected.id + "/" + reload} name={selected.path} text={snapshot.text} extra={[unifiedMergeView({ original: snapshot.current, mergeControls: false, diffConfig: { scanLimit: 800, timeout: 300 } })]} />
        </> : <div className="empty">{!list || selected ? t("status.loading") : t(get().settings.editor.localHistory ? "history.empty" : "history.off")}</div>}
      </div>
    </div>
  </Modal>;
}
