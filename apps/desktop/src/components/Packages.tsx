// The build file is the source of truth. Keep resolved dependencies separate
// from editable declarations and apply the preview as one undoable edit.
import { useEffect, useMemo, useState } from "react";
import { ArrowLeft, Box, CodePage, FolderTree, Pencil, Plus, Search, Trash } from "../icons";
import type { CodeChange } from "../bindings/CodeChange";
import type { ModuleView } from "../bindings/ModuleView";
import type { PackageCatalog } from "../bindings/PackageCatalog";
import type { PackageEntry } from "../bindings/PackageEntry";
import type { PackageFile } from "../bindings/PackageFile";
import { applyChange } from "../coding";
import { activeTab, closeDialog, editor, open, save, saveAll } from "../editor/documents";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { explain, useT } from "../i18n";
import { previewLines } from "../patch";
import { get, projectId, report, useStore } from "../state";
import { Empty, IconButton, Rows } from "./common";
import { Modal, Segments } from "./Modal";
import { colouredLines } from "./Pick";

type Section = "direct" | "repositories" | "resolved";
interface Draft {
  index: number | null;
  entry: PackageEntry;
  preview?: CodeChange;
  remove?: boolean;
}

const scopes = {
  maven: ["compile", "test", "provided", "runtime"],
  gradle: ["implementation", "api", "compileOnly", "runtimeOnly", "annotationProcessor", "testImplementation", "testCompileOnly", "testRuntimeOnly", "testAnnotationProcessor"],
};

export function Packages({ initial }: { initial?: number | null }) {
  const t = useT();
  const project = useStore((s) => s.project)!;
  const [modules, setModules] = useState<ModuleView[] | null>(null);
  const [module, setModule] = useState<ModuleView>();
  const [model, setModel] = useState<PackageFile>();
  const [catalog, setCatalog] = useState<PackageCatalog>();
  const [section, setSection] = useState<Section>("direct");
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState<Draft>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const path = module?.pom;
  const entry = draft?.entry;
  const preview = draft?.preview;
  const repository = section === "repositories";
  const resolved = section === "resolved";
  const filter = query.toLowerCase().trim();

  useEffect(() => {
    let live = true;
    void saveAll().then(() => call("maven.modules", { project: project.id })).then((all) => {
      if (!live) return;
      const current = activeTab()?.path ?? "";
      const near = all.filter((m) => current.startsWith(m.pom.replace(/[^\\/]+$/, ""))).sort((a, b) => b.pom.length - a.pom.length)[0];
      setModules(all);
      setModule(all.find((m) => m.id === initial) ?? near ?? all[0]);
    }, report);
    void call("packages.catalog", { project: project.id }).then((items) => live && setCatalog(items), report);
    return () => void (live = false);
  }, [initial, project.id]);

  useEffect(() => {
    if (!path) return;
    let live = true;
    setError("");
    setModel(undefined);
    void call("packages.read", { project: project.id, path }).then((file) => live && setModel(file), (e) => live && setError(explain(e)));
    return () => void (live = false);
  }, [path, project.id]);

  const reset = (next: Section = section) => {
    setDraft(undefined);
    setSection(next);
    setQuery("");
    if (model) setError("");
  };
  const edit = (index: number | null) => {
    if (!model) return;
    const fresh: PackageEntry = { name: "", value: "", scope: repository ? "" : model.gradle ? "implementation" : "compile", repository };
    setDraft({ index, entry: index !== null ? model.entries[index] ?? fresh : fresh });
    setError("");
    setQuery("");
  };
  const change = (patch: Partial<PackageEntry>) => {
    if (draft) setDraft({ index: draft.index, entry: { ...draft.entry, ...patch } });
    setError("");
  };
  const plan = async (remove: boolean) => {
    if (!draft || !model || !path) return;
    setBusy(true);
    try {
      const { index, entry } = draft;
      const next = await call("packages.change", {
        project: project.id, path, index, version: model.file.version, remove,
        entry: { ...entry, name: entry.name.trim(), value: entry.value.trim() },
      });
      if (next.edits.every((e) => model.file.text.slice(e.from, e.to) === e.text)) return setError(t("packages.noChange"));
      setDraft({ ...draft, preview: next, remove });
      setError("");
    } catch (e) { setError(explain(e)); } finally { setBusy(false); }
  };
  const apply = async () => {
    if (!model || !preview || !path || projectId() !== project.id) return;
    setBusy(true);
    try {
      await open({ path, libraryType: null }, { calm: true });
      const tab = activeTab();
      const view = editor();
      if (!view || !tab || tab.path !== path || tab.readOnly || tab.trouble || tab.version !== model.file.version ||
          view.state.doc.toString() !== model.file.text) throw new Error(t("code.changed"));
      closeDialog();
      await applyChange(preview, tab, view);
      await save(tab.id);
      if (get().tabs.find((item) => item.id === tab.id)?.dirty) throw new Error(t("code.changed"));
    } finally { setBusy(false); }
  };
  const openBuild = () => {
    if (!path) return;
    closeDialog();
    void open({ path, libraryType: null }).catch(report);
  };

  const entries = model?.entries.map((item, index) => ({ item, index })).filter(({ item }) =>
    item.repository === repository && [item.name, item.value, item.scope].some((s) => s.toLowerCase().includes(filter))) ?? [];
  const library = useMemo(() => catalog?.coordinates.filter((s) => s.toLowerCase().includes(filter)).slice(0, 60) ?? [], [catalog, filter]);
  const deps = module?.dependencies.filter((d) => [d.name, d.version, d.scope].some((s) => s.toLowerCase().includes(filter))) ?? [];
  const search = (placeholder: string) => <label className="tool-search"><Search /><input type="search" aria-label={placeholder} value={query} placeholder={placeholder} spellCheck={false} onChange={(e) => setQuery(e.target.value)} /></label>;
  const footer = (
    <>
      {path && <button type="button" className="link" onClick={openBuild}><CodePage /> {t("packages.editBuild")}</button>}
      <span className="space" />
      {draft?.index != null && !preview && <button type="button" className="button danger" disabled={busy} onClick={() => void plan(true)}><Trash /> {t("packages.remove")}</button>}
      <button type="button" className="button" disabled={busy} onClick={() => preview ? change({}) : draft ? reset() : closeDialog()}>
        {t(preview ? "packages.back" : draft ? "prompt.cancel" : "settings.close")}
      </button>
      {draft && <button type="button" className={`button ${preview && draft.remove ? "danger" : "primary"}`} disabled={busy || !entry?.name.trim() || (entry.repository && !entry.value.trim())}
        onClick={() => preview ? void apply().catch(report) : void plan(false)}>{t(preview ? "packages.apply" : "packages.preview")}</button>}
    </>
  );
  return (
    <Modal title={t("packages.title")} wide="extra" footer={footer}>
      <div className="configs packages">
        <aside>
          <div className="tool-heading"><FolderTree /> {t("packages.modules")} <span className="space" />{modules?.length}</div>
          <div className="tool-list">
            {modules?.map((m) => <button type="button" key={m.id} disabled={busy} className={m.id === module?.id ? "active" : ""} onClick={() => { setModule(m); reset(); }}>
              <Box className="tone-blue" /><span>{m.name}<small>{relativePath(project.root, m.pom)}</small></span>
            </button>)}
          </div>
        </aside>
        <section className="package-body">
          {!modules || (!model && !error && path) ? <p className="hint">{t("status.loading")}</p> :
            !module ? <Empty icon={Box}>{t("packages.noModules")}</Empty> :
            !draft ? <>
              <Segments label={t("packages.short")} value={section} choices={[["direct", t("packages.direct")], ["repositories", t("packages.repositories")], ["resolved", t("packages.resolved")]]} onChange={reset} />
              <div className="tool-row">
                {search(t("packages.filter"))}
                {!resolved && <button type="button" className="button" disabled={!model || model.file.readOnly} onClick={() => edit(null)}>
                  <Plus />{t(repository ? "packages.addRepo" : "packages.add")}
                </button>}
              </div>
              {resolved ? (
                <Rows items={deps} empty={<p className="empty">{t(filter ? "packages.noMatch" : "packages.noResolved")}</p>} render={(d, i, style) => (
                  <div key={i} className="row" style={{ ...style, paddingLeft: 8 + (filter ? 0 : d.depth * 15) }} title={d.name}>
                    <Box className={d.missing ? "warn" : "tone-blue"} /><span className="name">{d.name}</span>
                    <span className="detail">{d.version} · {d.scope}</span>{d.missing && <span className="warn">{t("packages.missing")}</span>}
                  </div>)} />
              ) : <>
                <div className="tool-list package-entries">
                  {entries.map(({ item, index }) => <button type="button" key={index} disabled={model?.file.readOnly} onClick={() => edit(index)}>
                    <span>{item.name}<small>{item.value || t("packages.managed")}</small></span>{item.scope && <em className="tag">{item.scope}</em>}
                    <Pencil aria-label={t("packages.edit")} />
                  </button>)}
                  {!entries.length && !error && <Empty icon={Box}>{t(filter ? "packages.noMatch" : "packages.empty")}</Empty>}
                </div>
                {!!model?.skipped && <p className="hint">{t("packages.skipped", { count: model.skipped })}</p>}
                <p className="hint">{t(repository ? "packages.repoNote" : "packages.scopeHint")}</p>
              </>}
            </> : entry && model && <>
              <div className="tool-heading">
                <IconButton icon={ArrowLeft} label={t("prompt.cancel")} disabled={busy} onClick={() => reset()} />
                {t(preview ? "packages.preview" : draft.index != null ? "packages.edit" : repository ? "packages.addRepo" : "packages.add")}
                <span className="space" /><small>{relativePath(project.root, model.file.path)}</small>
              </div>
              {preview ? <div className="pick-preview package-preview"><pre className="mono">
                {colouredLines(previewLines(model.file.text, preview.edits, 3), false)}
              </pre></div> : <>
                <div>
                  <label className="form-row"><span>{t(repository ? "packages.repoId" : "packages.name")}</span>
                    <input autoFocus className="text mono" value={entry.name} placeholder={repository ? "company" : "org.example:library"} spellCheck={false}
                      onChange={(e) => {
                        const raw = e.target.value;
                        const [g, a, v, ...rest] = raw.split(":");
                        change(!repository && g && a && v && !rest.length ? { name: g + ":" + a, value: v } : { name: raw });
                      }} />
                  </label>
                  <label className="form-row"><span>{t(repository ? "packages.address" : "packages.version")}</span>
                    <input className="text mono" value={entry.value} placeholder={repository ? "https://repo.example.org/maven/" : t("packages.managedHint")} spellCheck={false} onChange={(e) => change({ value: e.target.value })} />
                  </label>
                  {!repository && <label className="form-row"><span>{t("packages.scope")}</span>
                    <select className="text" value={entry.scope} onChange={(e) => change({ scope: e.target.value })}>
                      {scopes[model.gradle ? "gradle" : "maven"].map((s) => <option key={s}>{s}</option>)}
                    </select>
                  </label>}
                </div>
                {repository ? <p className="hint">{t("packages.repoHint")}</p> : <>
                  <div className="tool-row"><strong>{t("packages.local")}</strong>{search(t("packages.localHint"))}</div>
                  <div className="package-catalog">
                    {library.map((c) => <button key={c} type="button" onClick={() => change({ name: c.slice(0, c.lastIndexOf(":")), value: c.slice(c.lastIndexOf(":") + 1) })}>{c}</button>)}
                    {library.length === 0 && <p className="hint">{t(catalog ? "packages.noCache" : "status.loading")}</p>}
                  </div>
                  {catalog?.truncated && <p className="hint">{t("packages.catalogCut")}</p>}
                </>}
              </>}
            </>}
          {error && <p className="bad" role="alert">{error}</p>}
        </section>
      </div>
    </Modal>
  );
}
