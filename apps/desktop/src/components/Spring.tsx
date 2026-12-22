import { useEffect, useMemo, useRef, useState } from "react";
import type { SpringBean } from "../bindings/SpringBean";
import type { SpringProperty } from "../bindings/SpringProperty";
import type { SpringQuery } from "../bindings/SpringQuery";
import type { SpringReport } from "../bindings/SpringReport";
import type { SpringRoute } from "../bindings/SpringRoute";
import { activeTab, open, textOf } from "../editor/documents";
import { call } from "../host/api";
import { baseName, relativePath } from "../host/platform";
import { explain, useT } from "../i18n";
import { ArrowUpRight, Gear, Leaf, Refresh, RotateCcw, Search, Spinner, TriangleAlert } from "../icons";
import type { SpringFocus, SpringPage } from "../spring";
import { localUrl } from "../springHttp";
import { projectId, report, set, useStore } from "../state";
import { Empty, IconButton, Rows } from "./common";
import { Segments } from "./Modal";
import { BeanDetails, PropertyDetails } from "./SpringDetails";
import type { RequestDrafts } from "./SpringHttp";
import { onDemand } from "./onDemand";
import "./spring.css";

const Http = onDemand(() => import("./SpringHttp"));
const routeId = (r: SpringRoute) => [r.method, r.url, r.path, r.handler, r.span.line].join("#");
const beanId = (b: SpringBean) => [b.path, b.owner, b.name, b.factory].join("#");
type Item = { id: string; title: string; detail: string; route?: SpringRoute; bean?: SpringBean; property?: SpringProperty };
type Choice = Partial<Record<SpringPage,string>>;

function rows(data: SpringReport | undefined, page: SpringPage): Item[] {
  if (!data) return [];
  if (page === "routes") return data.routes.map((route) => ({ id: routeId(route), route,
    title: route.url, detail: route.handler }));
  if (page === "beans") return data.beans.map((bean) => ({ id: beanId(bean), bean,
    title: bean.name, detail: "@" + bean.stereotype + " · " + bean.ty }));
  if (page === "properties") return data.environment.properties.map((property) => {
    const path = property.sources[0]?.path;
    return { id: property.name, property, title: property.name, detail: path ? baseName(path) : property.sources[0]?.key ?? "" };
  });
  return [];
}

function focusRow(items: Item[], focus: SpringFocus) {
  const source = (item: Item) => item.route ?? item.bean;
  const inFile = items.filter((item) => source(item)?.path === focus.path ||
    item.property?.sources.some((s) => s.path === focus.path && s.line === focus.line));
  if (focus.route) return inFile.find((item) => item.route && item.route.span.line === focus.line &&
    item.route.method + " " + item.route.url === focus.route);
  const match = inFile.find((item) => {
    const line = source(item)?.span.line;
    return line !== undefined && line >= (focus.line ?? 0) && line <= (focus.endLine ?? focus.line ?? 0);
  });
  return match ?? (inFile.length === 1 ? inFile[0] : undefined);
}

function currentPath() {
  const tab = activeTab();
  return tab && !tab.libraryType && !tab.table && !tab.comparison && /\.(java|properties|ya?ml)$/i.test(tab.path) ? tab.path : null;
}

export default function Spring() {
  const t = useT();
  const active = useStore((s) => s.tool === "spring");
  const project = useStore((s) => s.project);
  const version = useStore((s) => s.filesVersion);
  const configs = useStore((s) => s.configurations);
  const available = useMemo(() => configs.list.filter((c) => (c.kind === "springBoot" || c.kind === "application")
    && (!c.temporary || c.id === configs.selected)), [configs]);
  const focus = useStore((s) => s.springFocus);
  const [page, changePage] = useState<SpringPage>(focus?.page ?? (focus?.url ? "http" : "routes"));
  const [base, request] = useState(focus?.url);
  const [manual, reopen] = useState(0);
  const [drafts] = useState<RequestDrafts>(() => new Map());
  const [query, update] = useState<SpringQuery>(() => ({
    config: available.find((c) => c.id === configs.selected)?.id ?? null,
    path: focus?.path ?? currentPath(), module: null, profiles: null,
  }));
  const [preview, draft] = useState("");
  const [warning, warn] = useState("");
  const [snapshot, loaded] = useState<{ query: SpringQuery; data: SpringReport }>();
  const data = snapshot?.data;
  const [busy, loading] = useState(false);
  const [error, fail] = useState("");
  const [selected, choose] = useState<Choice>({});
  const [filter, search] = useState("");
  const pending = useRef<SpringFocus | undefined>(undefined);
  const runs = useStore((s) => s.runs);
  const running = runs.find((run) => query.config && run.config === query.config && run.state === "running")?.endpoint;
  const syncing = useRef(configs.selected);
  const explorer = page !== "http";
  const switchTo = (next: SpringPage) => {
    search("");
    warn("");
    pending.current = undefined;
    changePage(next);
  };
  useEffect(() => {
    if (!active || !focus) return;
    set({ springFocus: undefined });
    const target = focus.page ?? (focus.url ? "http" : "routes");
    switchTo(target);
    if (focus.url) {
      request(focus.url);
      reopen((i) => i + 1);
    }
    if (focus.path) {
      pending.current = focus;
      update((q) => ({ ...q, path: focus.path!, module: null }));
    }
  }, [active, focus]);
  useEffect(() => {
    if (!active || !explorer || project?.loading || !project) return;
    if (syncing.current !== configs.selected) {
      syncing.current = configs.selected;
      const launch = available.find((c) => c.id === configs.selected);
      if (launch && launch.id !== query.config) {
        draft("");
        update((q) => ({ ...q, config: launch.id, module: null, profiles: null }));
        return;
      }
    }
    if (query.config && !available.some((c) => c.id === query.config)) {
      warn(t("spring.invalidConfig"));
      update((q) => ({ ...q, config: null }));
      return;
    }
    let live = true;
    const timer = setTimeout(() => {
      loading(true);
      fail("");
      const tab = activeTab();
      const text = tab?.dirty && tab.path === query.path && tab.path.endsWith(".java") ? textOf(tab.id) : undefined;
      void call("spring.inspect", { project: project.id, ...query, text }).then((response) => {
        if (!live || projectId() !== project.id) return;
        loaded({ query, data: response });
        const target = pending.current;
        if (target?.page) {
          const item = focusRow(rows(response, target.page), target);
          choose((c) => ({ ...c, [target.page!]: item?.id ?? "" }));
          pending.current = undefined;
        }
      }, (e) => live && fail(explain(e))).finally(() => live && loading(false));
    }, data ? 130 : 0);
    return () => { live = false; clearTimeout(timer); };
  }, [active, explorer, project?.loading, project?.id, version, query, available]);
  const all = useMemo(() => rows(data, page), [data, page]);
  const shown = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    return !needle ? all : all.filter((item) => [item.title, item.detail, item.route?.method, item.bean?.owner]
      .some((s) => s?.toLowerCase().includes(needle)));
  }, [all, filter]);
  const index = selected[page] === "" && !filter ? -1 : Math.max(0, shown.findIndex((row) => row.id === selected[page]));
  const row = shown[index];
  const select = (id: string) => {
    choose((c) => ({ ...c, [page]: id }));
    warn("");
  };
  const reset = () => {
    draft("");
    warn("");
    update((q) => ({ ...q, profiles: null }));
  };
  const apply = () => {
    if (!preview.trim()) return reset();
    const names = preview.split(",").map((v) => v.trim());
    if (!names.every((s) => /^[\p{L}\p{N}_.+@-]{1,128}$/u.test(s))) return warn(t("spring.invalidProfile"));
    warn("");
    update((q) => ({ ...q, profiles: names.join(",") }));
  };
  const needsModule = data && data.modules.length > 1 && !data.selectedModule;
  const choices: [SpringPage, string][] = [["routes", t("spring.routes")], ["beans", t("spring.beans")],
    ["properties", t("spring.properties")], ["http", t("spring.http")]];
  const uri = (!query.profiles ? running : undefined) ?? localUrl(data?.environment);
  const current = data?.environment.profiles.join(", ") ?? "";
  const requestKey = JSON.stringify([row?.id, uri, query.config, data?.selectedModule, current, row?.route?.inputs]);
  const manualKey = "manual-" + manual;
  return <section className="spring-work">
    <div className="work-toolbar">
      <Leaf /><Segments label={t("tools.spring")} choices={choices} value={page} onChange={switchTo} />
      <span className="space" />
      {explorer && !!available.length && <>
        <select className="text" value={query.config ?? ""} aria-label={t("configs.title")} onChange={(e) => {
          const config = e.target.value || null;
          draft(""); warn("");
          update((q) => ({ ...q, config, module: null, profiles: null }));
        }}>
          <option value="">{t("spring.auto")}</option>
          {available.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
        </select>
        {query.config && <IconButton icon={Gear} label={t("spring.settings")} onClick={() => set({ dialog: { kind: "configurations", focus: query.config } })} />}
      </>}
      {explorer && <IconButton icon={Refresh} label={t("spring.reload")} disabled={busy} onClick={() => update({ ...query })} />}
    </div>
    {page !== "http" && <div className="spring-environment">
      {data && data.modules.length > 1 && <select className="text spring-module" aria-label={t("spring.module")}
        value={data.selectedModule ?? ""} onChange={(e) => {
          warn("");
          update({ ...query, config: null, module: e.target.value || null });
        }}>
        <option value="">{t("spring.selectModule")}</option>
        {data.modules.map((module) => <option key={module.dir} value={module.dir} title={relativePath(project?.root ?? "", module.dir)}>{module.name}</option>)}
      </select>}
      <label>{t("spring.profile")}
        <input className="text" list="spring-profiles" aria-label={t("spring.preview")} value={preview} title={t("spring.previewHint")}
          placeholder={current || t("spring.auto")} onChange={(e) => draft(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter") apply(); if (e.key === "Escape") reset(); }} />
      </label>
      <datalist id="spring-profiles">{data?.environment.knownProfiles.map((name) => <option key={name} value={name} />)}</datalist>
      {(query.profiles || preview) && <IconButton icon={RotateCcw} label={t("spring.reset")} onClick={reset} />}
      {preview.trim() !== (query.profiles ?? "") && <button type="button" className="link" onClick={apply}>{t("spring.preview")}</button>}
      {query.profiles && current && current.replaceAll(" ", "") !== query.profiles && <span className="spring-current" title={current}>{current}</span>}
      <span className="space" />
      {busy && <Spinner className="spin" />}
      {data?.partial && <span title={t("spring.partial")} aria-label={t("spring.partial")} role="img" className="warn"><TriangleAlert size={14} /></span>}
      <small title={t("spring.saved")}>{t(`spring.${page}`)} · {all.length}</small>
    </div>}
    {!!warning && <p className="spring-warning" role="status">{warning}</p>}
    {page === "http" ? <Http key={manualKey} id={manualKey} url={base} drafts={drafts} /> :
      error ? <Empty icon={TriangleAlert}>{error}</Empty> :
      !data ? <Empty icon={Spinner}>{t("spring.discover")}</Empty> :
      needsModule ? <Empty icon={Leaf}>{t("spring.selectModule")}</Empty> :
      !all.length ? <Empty icon={Leaf}>{t(`spring.none.${page}`)}</Empty> :
        <div className="spring-panels">
          <div className="spring-list">
            <label className="spring-filter"><Search size={14} /><input type="search" placeholder={t(`spring.filter.${page}`)}
              aria-label={t(`spring.filter.${page}`)} value={filter} onChange={(e) => search(e.target.value)} /></label>
            <Rows items={shown} className="spring-rows" selected={index} height={45} role="listbox" tabIndex={0}
              onKeyDown={(e) => {
                const i = e.key === "ArrowDown" ? index + 1 : e.key === "ArrowUp" ? index - 1 : -1;
                if (shown[i]) { e.preventDefault(); select(shown[i]!.id); }
              }}
              render={(r, i, style) => <button key={r.id} className="spring-row" type="button" style={style}
                role="option" aria-selected={i === index} title={r.title + " · " + r.detail} onClick={() => select(r.id)}
                onDoubleClick={() => {
                  const item = r.route ?? r.bean;
                  if (item) void open({ path: item.path, libraryType: null, span: item.span }).catch(report);
                }}>
                {r.route && <code className={"spring-method " + r.route.method}>{r.route.method}</code>}
                <span><strong>{r.title}</strong><small>{r.detail}</small></span>
              </button>} />
          </div>
          {!row ? <Empty icon={Search}>{t(index === -1 ? "spring.emptyFocused" : "spring.noMatch")}</Empty> :
            <div className="spring-detail">
              {row.route && <>
                <button className="link spring-jump" type="button" title={t("spring.source")} onClick={() =>
                  void open({ path: row.route!.path, libraryType: null, span: row.route!.span }).catch(report)}>
                  {row.route.handler}<ArrowUpRight size={14} />
                </button>
                {query === snapshot?.query ? <Http key={requestKey} id={requestKey} route={row.route} url={uri} drafts={drafts} /> :
                  <Empty icon={Spinner}>{t("spring.discover")}</Empty>}
              </>}
              {row.bean && <BeanDetails key={row.id} bean={row.bean} beans={data.beans} select={(b) => { search(""); select(beanId(b)); }} />}
              {row.property && <PropertyDetails key={row.id} property={row.property} config={query.config} />}
            </div>}
        </div>}
  </section>;
}
