import { unifiedMergeView } from "@codemirror/merge";
import { useEffect, useRef, useState } from "react";
import type { RefactorPreview } from "../bindings/RefactorPreview";
import type { RevisionRequest } from "../bindings/RevisionRequest";
import type { SignatureParameter } from "../bindings/SignatureParameter";
import type { TextMatch } from "../bindings/TextMatch";
import { closeDialog, open } from "../editor/documents";
import { call, HostFailure } from "../host/api";
import { baseName, relativePath } from "../host/platform";
import { explain, useT } from "../i18n";
import { ArrowDown, ArrowUp, Plus, Trash } from "../icons";
import { perform } from "../refactoring";
import { type Dialog, get, projectId, report, useStore } from "../state";
import { CodeView } from "./CodeView";
import { IconButton } from "./common";
import { Modal } from "./Modal";
import "./Revise.css";

type Props = Extract<Dialog, { kind: "revise" }>;
type Parameter = SignatureParameter & { id: number };

function Parameters({ items, change }: { items: Parameter[]; change: (newItems: Parameter[]) => void }) {
  const t = useT();
  const nextId = useRef(Math.max(0, ...items.map((item) => item.id)));
  const form = useRef<HTMLDivElement>(null);
  const reorder = (from: number, by: number) => {
    const next = items.slice();
    next.splice(from + by, 0, ...next.splice(from, 1));
    change(next);
  };
  const add = () => {
    const id = ++nextId.current;
    change([...items, { id, source: null, name: "", ty: "String", value: '""' }]);
    requestAnimationFrame(() => form.current?.querySelector<HTMLInputElement>('[data-new="' + id + '"]')?.focus());
  };
  const update = (i: number, patch: Partial<Parameter>) =>
    change(items.map((item, index) => i === index ? { ...item, ...patch } : item));
  return <div className="revise-params" ref={form}>
    <div className="revise-row labels">
      <span>{t("revise.ty")}</span><span>{t("revise.name")}</span><span>{t("revise.literal")}</span>
    </div>
    {items.length === 0 && <p>{t("revise.noneLeft")}</p>}
    {items.map((p, i) => <div className="revise-row" key={p.id}>
      <input className="text mono" aria-label={t("revise.ty")} value={p.ty} spellCheck={false} maxLength={200}
        title={p.ty} readOnly={p.source !== null} onChange={(e) => update(i, { ty: e.currentTarget.value })} />
      <input className="text mono" aria-label={t("revise.name")} data-new={p.id} value={p.name} spellCheck={false}
        autoFocus={i === 0} onFocus={(e) => e.currentTarget.select()} maxLength={256}
        onChange={(e) => update(i, { name: e.currentTarget.value })} />
      {p.source === null ? <input className="text mono" aria-label={t("revise.literal")} value={p.value} maxLength={1024}
        spellCheck={false} onChange={(e) => update(i, { value: e.currentTarget.value })} /> : <span className="revise-blank">—</span>}
      <div className="tools">
        <IconButton icon={ArrowUp} label={t("revise.up")} disabled={!i} onClick={() => reorder(i, -1)} />
        <IconButton icon={ArrowDown} label={t("revise.down")} disabled={i === items.length - 1} onClick={() => reorder(i, 1)} />
        <IconButton icon={Trash} label={t("revise.remove")} onClick={() => change(items.filter((_, j) => i !== j))} />
      </div>
    </div>)}
    <button type="button" className="button small" onClick={add} disabled={items.length >= 127}><Plus />{t("revise.add")}</button>
    <p>{t("revise.argHint")}</p>
  </div>;
}

function Changes({ plan }: { plan: RefactorPreview }) {
  const t = useT();
  const [index, select] = useState(0);
  const root = useStore((s) => s.project?.root ?? "");
  const file = plan.files[index];
  const visit = ({ path, span }: TextMatch) => {
    closeDialog();
    void open({ path, span, libraryType: null }).catch(report);
  };
  if (plan.issue) return <div className="revise-blocked">
    <p role="alert">{t(`revise.issue.${plan.issue}`)}</p>
    {plan.places.length > 0 && <div className="revise-places">{plan.places.map((place, i) =>
      <button type="button" key={i} title={relativePath(root, place.path)} onClick={() => visit(place)}>
        <strong>{baseName(place.path)} · {place.span.line + 1}</strong>
        <code>{place.lineText}</code>
      </button>)}</div>}
  </div>;
  if (!file) return null;
  return <>
    <div className="revise-diff">
      {plan.files.length > 1 && <nav aria-label={t("revise.count", { count: plan.files.length })}>
        {plan.files.map((f, i) => <button type="button" key={f.path} aria-current={index === i}
          title={relativePath(root, f.path)} onClick={() => select(i)}>
          <strong>{baseName(f.path)}</strong><small>{relativePath(root, f.path)}</small>
        </button>)}
      </nav>}
      <section>
        <div className="revise-path">{relativePath(root, file.path)}
          {file.destination && file.destination !== file.path && <span> → {relativePath(root, file.destination)}</span>}
        </div>
        {!file.destination && <p className="bad">{t("revise.trash")}</p>}
        <CodeView key={file.path} name={file.path} text={file.after.replace(/\r\n?/g, "\n")}
          extra={[unifiedMergeView({ original: file.before.replace(/\r\n?/g, "\n"), mergeControls: false,
            collapseUnchanged: { margin: 4, minSize: 8 }, diffConfig: { scanLimit: 800, timeout: 250 } })]} />
      </section>
    </div>
    <p>{t("revise.scope")}</p>
  </>;
}

export default function Revise({ target, cursor, mode }: Props) {
  const t = useT();
  const [pkg, setPackage] = useState(target.package);
  const [params, change] = useState<Parameter[]>(() => target.parameters.map((p, id) => ({ ...p, id })));
  const [request, preview] = useState<RevisionRequest | null>(() => mode === "delete" ? { kind: "delete" } : null);
  const [plan, show] = useState<RefactorPreview>();
  const [applying, apply] = useState(false);
  const [error, fail] = useState("");
  const title = t(mode === "delete" ? "actions.safeDelete" : mode === "move" ? "actions.moveClass" : "actions.changeSignature");
  const busy = !!request && !plan && !error;
  const invalid = mode === "move" ? !pkg.trim() || pkg.trim() === target.package :
    mode === "signature" && (params.some((p) => !p.name.trim() || !p.ty.trim() || (p.source === null && !p.value.trim()))
      || (params.length === target.parameters.length && params.every((p, i) => p.source === i && p.name === target.parameters[i]?.name)));
  const draft = (): RevisionRequest => mode === "signature"
    ? { kind: "signature", parameters: params.map(({ source, name, ty, value }) => ({ source, name: name.trim(), ty: ty.trim(), value: value.trim() })) }
    : mode === "move" ? { kind: "move", package: pkg.trim() } : { kind: "delete" };

  useEffect(() => {
    if (!request) return;
    let current = true;
    void call("refactor.preview", { ...cursor, request }).then(
      (result) => { if (current) show(result); },
      (e) => { if (current) fail(explain(e)); },
    );
    return () => { current = false; };
  }, [cursor, request]);

  const go = (next: RevisionRequest | null) => {
    fail("");
    show(undefined);
    preview(next);
  };
  const commit = async () => {
    if (!request || !plan?.token || applying || cursor.project !== projectId()) return;
    const token = plan.token;
    apply(true);
    try {
      await perform(() => call("refactor.apply", { ...cursor, request, token }), (done) =>
        mode === "delete" ? t("revise.removed", { name: target.name }) : t("revise.done", { count: done.files.length }));
      const current = get().dialog;
      if (current?.kind === "revise" && current.cursor === cursor) closeDialog();
    } catch (e) {
      fail(e instanceof HostFailure && e.code === "conflict" ? t("revise.stale") : explain(e));
    } finally { apply(false); }
  };
  const owner = mode === "move" || !target.owner ? target.name : target.owner + "." + target.name;
  return <Modal title={title} wide={request ? "extra" : true} onClose={() => { if (!applying) closeDialog(); }} footer={<>
    {!!plan?.token && <span className="revise-count">{t("revise.count", { count: plan.files.length })}</span>}
    {request && mode !== "delete" && <button type="button" className="button" disabled={applying}
      onClick={() => go(null)}>{t("revise.back")}</button>}
    <button type="button" className="button" disabled={applying} onClick={closeDialog}>{t("prompt.cancel")}</button>
    {!request ? <button type="button" className="button primary" disabled={invalid} onClick={() => go(draft())}>{t("revise.preview")}</button>
      : error ? <button type="button" className="button primary" onClick={() => go(draft())}>{t("history.refresh")}</button>
      : plan?.token && <button type="button" className={mode === "delete" ? "button danger" : "button primary"}
        disabled={applying} onClick={() => void commit()}>{t(mode === "delete" ? "revise.delete" : "revise.confirm")}</button>}
  </>}>
    <div className="revise" aria-busy={busy || applying}>
      <div className="revise-heading"><code title={target.owner}>{owner}</code>
        <span title={target.declaration.path}>{baseName(target.declaration.path)} · {target.declaration.span.line + 1}</span></div>
      {error ? <p role="alert" className="bad">{error}</p>
        : busy ? <p role="status">{t("revise.check")}</p>
        : plan ? <Changes plan={plan} />
        : mode === "move" ? <>
          <label className="form-row"><span>{t("revise.package")}</span>
            <input className="text mono" autoFocus spellCheck={false} value={pkg} maxLength={255}
              onFocus={(e) => e.currentTarget.select()} onChange={(e) => setPackage(e.currentTarget.value)} /></label>
          <p>{t("revise.moveNote")}</p>
        </> : mode === "signature" ? <Parameters items={params} change={change} /> : null}
    </div>
  </Modal>;
}
