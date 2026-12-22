import { useState } from "react";
import { closeDialog } from "../editor/documents";
import { Copy } from "../icons";
import { useT } from "../i18n";
import { report, toast } from "../state";
import { Modal } from "./Modal";

export default function FailurePreview({ text }: { text: string }) {
  const t = useT();
  const [draft, change] = useState(text);
  const copy = async () => {
    await navigator.clipboard.writeText(draft);
    closeDialog();
    toast(t("review.copied"));
  };
  return <Modal title={t("review.diagnostics")} wide
    footer={<>
      <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
      <button type="button" className="button primary" disabled={!draft.trim()} onClick={() => void copy().catch(report)}><Copy />{t("review.copy")}</button>
    </>}>
    <p className="dialog-text">{t("review.preview")}</p>
    <textarea aria-label={t("review.diagnostics")} className="whole-text mono" rows={12} spellCheck={false} value={draft}
      onChange={(e) => change(e.currentTarget.value)} autoFocus />
  </Modal>;
}
