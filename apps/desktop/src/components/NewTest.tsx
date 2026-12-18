import { useEffect, useRef, useState } from "react";
import type { TestProposal } from "../bindings/TestProposal";
import { closeDialog, openLocation } from "../editor/documents";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { useT } from "../i18n";
import { projectId, report, useStore } from "../state";
import { Modal } from "./Modal";

/** Writes a test class for a class. */
export function NewTest({ path, proposal }: { path: string; proposal: TestProposal }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const [className, setClassName] = useState(proposal.className);
  const [methods, setMethods] = useState<ReadonlySet<string>>(new Set());
  const [setUp, setSetUp] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.select(), []);
  const canCreate = proposal.framework !== "" && /^[\p{L}_$][\p{L}\p{N}_$]*$/u.test(className);
  const create = async () => {
    closeDialog();
    const chosen = proposal.methods.filter((method) => methods.has(method));
    await openLocation(await call("tests.create", { project: projectId(), path, className, methods: chosen, setUp }));
  };
  const toggle = (method: string) => setMethods((all) => {
    const next = new Set(all);
    if (!next.delete(method)) next.add(method);
    return next;
  });
  const hasAll = methods.size === proposal.methods.length;
  return (
    <Modal title={t("tests.create").replace("…", "")} wide footer={<><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" disabled={!canCreate} onClick={() => void create().catch(report)}>{t("tests.createNow")}</button></>}>
      {proposal.framework === "" && <p className="dialog-text bad">{t("error.noTestFramework")}</p>}
      <label className="form-row"><span>{t("prompt.className")}</span><input ref={input} autoFocus className="text mono" value={className} spellCheck={false} onChange={(e) => setClassName(e.target.value)} /></label>
      <div className="form-row"><span>{t("tests.framework")}</span><span>{proposal.framework || "–"}</span></div>
      <div className="form-row"><span>{t("tests.folder")}</span><span className="path-text">{relativePath(root, proposal.folder)}</span></div>
      <label className="check alone"><input type="checkbox" checked={setUp} onChange={(e) => setSetUp(e.target.checked)} /> {t("tests.setUp")}</label>
      {proposal.methods.length > 0 && (
        <div className="method-list">
          <label className="check all"><input type="checkbox" checked={hasAll} onChange={() => setMethods(new Set(hasAll ? [] : proposal.methods))} /> {t("tests.methods")}</label>
          {proposal.methods.map((method) => <label key={method} className="check"><input type="checkbox" checked={methods.has(method)} onChange={() => toggle(method)} /> <code>{method}()</code></label>)}
        </div>
      )}
    </Modal>
  );
}
