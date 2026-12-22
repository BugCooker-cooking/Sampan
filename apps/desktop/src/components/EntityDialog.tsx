import { useEffect, useMemo, useState } from "react";
import type { EntityDefaults } from "../bindings/EntityDefaults";
import type { EntityDraft } from "../bindings/EntityDraft";
import type { EntityMapping } from "../bindings/EntityMapping";
import type { EntityRequest } from "../bindings/EntityRequest";
import type { EntityStyle } from "../bindings/EntityStyle";
import { closeDialog, open } from "../editor/documents";
import { call, HostFailure } from "../host/api";
import { baseName, relativePath } from "../host/platform";
import { explain, useT } from "../i18n";
import { CircleAlert } from "../icons";
import { perform } from "../refactoring";
import { projectId, type TablePlace, useStore } from "../state";
import { CodeView } from "./CodeView";
import { FileIcon } from "./common";
import { Modal } from "./Modal";
import "./entity-files.css";

const mappings: readonly EntityMapping[] = ["mybatisPlus", "jakarta", "javax", "none"];

function mapperOf(pkg: string): string {
  const parts = pkg.split(".").filter(Boolean);
  if (["entity", "entities", "model", "domain", "bean", "beans", "po", "pojo", "dataobject"].includes(parts.at(-1) ?? "")) parts.pop();
  if (parts.at(-1) !== "mapper") parts.push("mapper");
  return parts.join(".");
}

/** Preview and create the exact same group. The editor can undo it in one step. */
export default function EntityDialog({ place }: { place: TablePlace }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const [defaults, setDefaults] = useState<EntityDefaults | null>(null);
  const [style, setStyle] = useState<EntityStyle | null>(null);
  const [folder, setFolder] = useState("");
  const [mapper, include] = useState(false);
  const [customPackage, changePackage] = useState<string>();
  const [customDir, changeDir] = useState<string>();
  const [xmlRoot, chooseRoot] = useState("");
  const [preview, show] = useState<{ request: EntityRequest; files: EntityDraft[] }>();
  const [selected, select] = useState(0);
  const [trouble, setTrouble] = useState("");
  const [busy, pending] = useState(false);
  const [version, refresh] = useState(0);
  const { source, schema, name } = place;
  useEffect(() => {
    void call("database.entityDefaults", { project: projectId(), source, table: name }).then((found) => {
      setDefaults(found);
      setStyle(found.style);
      setFolder(found.folder);
    }, (e) => setTrouble(explain(e)));
  }, [source, name]);

  const info = defaults?.folders.find((f) => f.path === folder);
  const resources = info?.resources.includes(xmlRoot) ? xmlRoot : info?.resources[0] ?? "";
  const pkg = customPackage ?? mapperOf(style?.package ?? "");
  const directory = customDir ?? pkg.replaceAll(".", "/");
  const request = useMemo<EntityRequest | null>(() => style && folder ? {
    source, schema, table: name, style, folder,
    ...(mapper && { mapper: { package: pkg, directory, resources } }),
  } : null, [source, schema, name, style, folder, mapper, pkg, directory, resources, version]);

  useEffect(() => {
    if (!request) return;
    let alive = true;
    const job = setTimeout(() => {
      void call("database.entityFiles", { project: projectId(), ...request }).then((files) => {
        if (!alive) return;
        show({ request, files });
        setTrouble("");
      }, (e) => {
        if (!alive) return;
        show(undefined);
        setTrouble(e instanceof HostFailure && e.code === "invalid" ? t("database.badFields") : explain(e));
      });
    }, 100);
    return () => { alive = false; clearTimeout(job); };
  }, [request]);

  const change = (patch: Partial<EntityStyle>) => setStyle((s) => s && { ...s, ...patch });
  const names: Record<EntityMapping, string> = { mybatisPlus: "MyBatis-Plus", jakarta: "JPA (jakarta)", javax: "JPA (javax)", none: t("database.noMapping") };
  const files = preview?.files ?? [];
  const draft = files[selected] ?? files[0];
  const exists = files.some((file) => file.exists);
  const valid = request && preview?.request === request && !exists && !!draft && !busy;
  const accept = async () => {
    if (!valid || !request || !draft) return;
    pending(true);
    const project = projectId();
    try {
      await perform(() => call("database.createEntityFiles", { project, ...request, expected: files }),
        (done) => t("database.generated", { count: done.files.length }), async () => {
          if (project !== projectId()) return;
          closeDialog();
          await open({ path: draft.path, libraryType: null });
        });
    } catch (e) {
      if (e instanceof HostFailure && e.code === "conflict") {
        setTrouble(t("database.changedFiles"));
        refresh((n) => n + 1);
      } else setTrouble(explain(e));
    } finally { pending(false); }
  };
  return <Modal title={t(mapper ? "database.mapperTitle" : "database.entityTitle", { name })} wide="extra"
    onClose={() => !busy && closeDialog()}
    footer={<>
      <button type="button" className="button" onClick={closeDialog} disabled={busy}>{t("prompt.cancel")}</button>
      <button type="button" className="button primary" disabled={!valid} onClick={() => void accept()}>
        {busy ? t("database.generating") : mapper ? t("database.entityGroup", { count: 3 }) : t("database.create")}
      </button>
    </>}>
    {style && <div className="db-entity entity-files">
      <fieldset disabled={busy}>
        <label className="form-field"><span>{t("database.className")}</span><input className="text mono" autoFocus value={style.name} spellCheck={false} onChange={(e) => change({ name: e.target.value.trim() })} /></label>
        <label className="form-field"><span>{t("database.package")}</span>
          <input className="text mono" list="packages" value={style.package} spellCheck={false} onChange={(e) => change({ package: e.target.value.trim() })} />
          <datalist id="packages">{info?.packages.filter(Boolean).map((p) => <option key={p} value={p} />)}</datalist>
        </label>
        {(defaults?.folders.length ?? 0) > 1 && <label className="form-field"><span>{t("database.folder")}</span>
          <select className="text" value={folder} onChange={(e) => {
            const chosen = e.target.value;
            setFolder(chosen);
            if (!defaults?.folders.find((f) => f.path === chosen)?.resources.length) { include(false); select(0); }
          }}>{defaults?.folders.map((f) => <option key={f.path} value={f.path}>{f.name}</option>)}</select>
        </label>}
        <label className="form-field"><span>{t("database.mapping")}</span>
          <select className="text" value={style.mapping} onChange={(e) => change({ mapping: e.target.value as EntityMapping })}>{mappings.map((m) => <option key={m} value={m}>{names[m]}</option>)}</select>
        </label>
        <label className="check"><input type="checkbox" checked={style.lombok} onChange={(e) => change({ lombok: e.target.checked })} /> {t("database.lombok")}</label>
        <label className="check" title={!resources ? t("database.noResources") : undefined}>
          <input type="checkbox" disabled={!resources} checked={mapper} onChange={(e) => { include(e.target.checked); select(0); }} /> {t("database.mapperFiles")}
        </label>
        {mapper && <>
          <label className="form-field"><span>{t("database.mapperPackage")}</span>
            <input className="text mono" list="packages" value={pkg} spellCheck={false} onChange={(e) => changePackage(e.target.value.trim())} />
          </label>
          {(info?.resources.length ?? 0) > 1 && <label className="form-field"><span>{t("database.resourceFolder")}</span>
            <select className="text" value={resources} onChange={(e) => chooseRoot(e.target.value)}>{info?.resources.map((path) => <option key={path} value={path}>{relativePath(root, path)}</option>)}</select>
          </label>}
          <label className="form-field"><span>{t("database.xmlDirectory")}</span>
            <input className="text mono" value={directory} spellCheck={false} onChange={(e) => changeDir(e.target.value.trim().replaceAll("\\", "/"))} />
          </label>
          <small>{t("database.mapperHint")}</small>
        </>}
      </fieldset>
      <div className="db-code" aria-busy={preview?.request !== request}>
        {files.length > 1 && <div className="entity-files-list">
          {files.map((file, index) => <button type="button" className={file.exists ? "bad" : ""} key={file.path} title={file.path} onClick={() => select(index)} aria-pressed={index === selected}>
            <FileIcon name={baseName(file.path)} /><span>{baseName(file.path)}</span>{file.exists && <CircleAlert />}
          </button>)}
        </div>}
        {draft && <div className="db-path" title={draft.path}><span>{relativePath(root, draft.path)}</span>{draft.exists && <span className="bad">{t("database.fileExists")}</span>}</div>}
        <CodeView text={draft?.text ?? ""} name={draft ? baseName(draft.path) : "Entity.java"} />
      </div>
    </div>}
    {(trouble || (exists && mapper)) && <p className="reason bad"><CircleAlert /><span>{trouble || t("database.existsGroup")}</span></p>}
  </Modal>;
}
