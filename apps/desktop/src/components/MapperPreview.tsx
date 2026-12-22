import { useEffect, useMemo, useState } from "react";
import type { MapperInput } from "../bindings/MapperInput";
import type { MapperIssue } from "../bindings/MapperIssue";
import type { MapperPreview } from "../bindings/MapperPreview";
import type { MapperStatement } from "../bindings/MapperStatement";
import { consoleOf, openConsole, productOf, refreshDatabases, useDatabase } from "../database";
import { activeTab, closeDialog, editor, openLocation, textOf } from "../editor/documents";
import { sourceIn } from "../editor/sql";
import { call } from "../host/api";
import { baseName } from "../host/platform";
import { explain, useT } from "../i18n";
import { ArrowUpRight, CircleAlert, Copy, Database, Play } from "../icons";
import { mapperProblem } from "../mappers";
import { runSql } from "../sqlRuns";
import { get, projectId, report, toast } from "../state";
import { CodeView } from "./CodeView";
import { IconButton } from "./common";
import { Modal } from "./Modal";
import "./mapper-preview.css";

type Props = { id: string; path: string; offset: number };
const empty: MapperInput = { choices: {}, values: {}, asText: [] };

/** A frozen source buffer, a user-selected branch and data. Preview RPCs
 * never connect. Running goes through the existing console and its guards. */
export default function MapperPreviewDialog({ id, path, offset }: Props) {
  const t = useT();
  const [source, pick] = useState<string>();
  const [cursor, jump] = useState<number>();
  const [items, list] = useState<MapperStatement[]>();
  const [input, update] = useState(empty);
  const [project] = useState(projectId);
  const [text] = useState(() => textOf(id) ?? "");
  const base = useMemo(() => ({ project, path, text, libraryType: null }), [project, path, text]);
  const request = useMemo(() => cursor === undefined ? null : { ...base, offset: cursor, source, ...input }, [base, cursor, source, input]);
  const [result, show] = useState<{ request: typeof request; data: MapperPreview }>();
  const [error, fail] = useState("");
  const [busy, opening] = useState(false);
  const sources = useDatabase((s) => s.list?.sources);
  useEffect(() => {
    let active = true;
    if (!useDatabase.getState().list) void refreshDatabases().catch(report);
    void call("mapper.inspect", { ...base, offset, includeXml: true }).then((found) => {
      if (!active) return;
      list(found);
      const selected = found.find((entry) => offset >= entry.from && offset < entry.to) ?? found.find((entry) => !entry.linked) ?? found[0];
      if (selected) jump(selected.from);
    }, (e) => active && fail(explain(e)));
    return () => { active = false; };
  }, [base, offset]);
  useEffect(() => {
    if (!request) return;
    let active = true;
    const timer = setTimeout(() => {
      void call("mapper.preview", request).then((data) => {
        if (!active) return;
        if (data) { show({ request, data }); fail(""); }
        else fail(t("mapper.noStatement"));
      }, (e) => active && fail(explain(e)));
    }, 100);
    return () => { active = false; clearTimeout(timer); };
  }, [request]);
  const data = result?.data;
  const fresh = result?.request === request;
  const target = source ?? data?.source ?? "";
  const chosen = sources?.find((s) => s.id === target);
  const proceed = fresh && !!data?.ready && !!chosen && !busy && !error;
  const linked = data?.statement.linked;
  const changed = () => project !== projectId() || activeTab()?.id !== id || textOf(id) !== text ||
    (linked && get().tabs.some((tab) => tab.path === linked.path && (tab.dirty || tab.trouble)));
  const follow = async (issue?: MapperIssue) => {
    if (changed()) return fail(t("mapper.changed"));
    closeDialog();
    if (linked) await openLocation(linked);
    const view = editor();
    if (!issue || !view || project !== projectId() || activeTab()?.path !== (linked?.path ?? path)) return;
    if (issue.to > view.state.doc.length || view.state.doc.sliceString(issue.from, issue.to) !== issue.name)
      return toast(t("mapper.changed"), true);
    view.dispatch({ selection: { anchor: issue.from, head: issue.to }, scrollIntoView: true });
    view.focus();
  };
  const send = async (execute: boolean) => {
    if (!data || !proceed || !chosen) return;
    if (changed()) return fail(t("mapper.changed"));
    opening(true);
    try {
      // Verify again in case an included file, a datasource or the table
      // catalogue changed between preview and opening the console.
      const latest = request && await call("mapper.preview", request);
      if (changed() || !latest?.ready || latest.sql !== data.sql || latest.source !== target ||
          latest.kind !== data.kind || latest.schema !== data.schema ||
          latest.statement.linked?.path !== linked?.path) return fail(t("mapper.changed"));
      closeDialog();
      await openConsole(target, data.schema, data.sql);
      if (!execute) return;
      const tab = activeTab();
      const view = editor();
      if (project !== projectId() || !tab || !view || consoleOf(tab.path)?.target.source !== target ||
          view.state.doc.toString() !== data.sql) return toast(t("mapper.sourceChanged"), true);
      await runSql(tab, sourceIn(view.state), "all");
    } finally { opening(false); }
  };

  const changeChoice = (key: string, value: number) => update((old) => ({
    ...old, choices: { ...old.choices, [key]: value },
  }));
  const put = (name: string, value: string) => update((old) => ({
    ...old, values: { ...old.values, [name]: value },
  }));
  const type = (name: string, text: boolean) => update((old) => ({
    ...old, asText: text ? [...old.asText, name] : old.asText.filter((key) => key !== name),
    values: text && !Object.hasOwn(old.values, name) ? { ...old.values, [name]: "" } : old.values,
  }));
  return <Modal title={t("mapper.preview")} wide="extra" onClose={() => !busy && closeDialog()}
    footer={<>
      <button type="button" className="button" disabled={busy} onClick={closeDialog}>{t("settings.close")}</button>
      <button type="button" className="button" disabled={!proceed} onClick={() => void send(false).catch(report)}>{t("database.console")}</button>
      <button type="button" className="button primary" disabled={!proceed} onClick={() => void send(true).catch(report)}><Play /> {t("mapper.toConsole")}</button>
    </>}>
    <section className="mapper-preview" onKeyDown={(e) => {
      // Enter in a parameter is never consent to run SQL.
      if (e.key === "Enter" && e.target instanceof HTMLInputElement) e.stopPropagation();
    }}>
      <div className="mapper-toolbar">
        <select className="text mono" aria-label={t("mapper.statement")} value={cursor ?? ""} disabled={!items?.length || busy} onChange={(e) => {
          jump(Number(e.target.value));
          update(empty);
          show(undefined);
          fail("");
        }}>
          {items?.map((s) => <option key={s.from} value={s.from}>{s.verb} · {s.name || baseName(path)}</option>)}
        </select>
        <Database />
        <select className="text" aria-label={t("sql.pickSource")} value={target} disabled={busy} onChange={(e) => pick(e.target.value)}>
          <option value="">{t("sql.pickSource")}</option>
          {sources?.map((s) => <option key={s.id} value={s.id}>{s.name} · {productOf(s.kind)}</option>)}
        </select>
        <IconButton icon={Copy} label={t("text.copy")} disabled={!data?.sql || !fresh} onClick={() => {
          if (data) void navigator.clipboard.writeText(data.sql).then(() => toast(t("mapper.copied")), report);
        }} />
      </div>
      {!data ? <p className={error ? "bad" : ""}>{error || t(items?.length === 0 ? "mapper.noStatement" : "mapper.loading")}</p> :
        <div className="mapper-columns">
          <fieldset disabled={busy}>
            {!!data.choices.length && <>
              <h3>{t("mapper.branches")}</h3>
              <p>{t("mapper.simulate")}</p>
              {data.choices.map((opt) => {
                const value = input.choices[opt.key] ?? opt.value;
                if (opt.kind === "condition") return <label key={opt.key} className="check">
                  <input type="checkbox" checked={value !== 0} onChange={(e) => changeChoice(opt.key, +e.target.checked)} />
                  <code>{opt.label}</code>
                </label>;
                if (opt.kind === "count") return <label key={opt.key} className="mapper-count">
                  <span>{t("mapper.count", { name: opt.label })}</span>
                  <input type="number" className="text" min="0" max="20" value={value} onChange={(e) => changeChoice(opt.key, Math.max(0, Math.min(20, Math.floor(+e.target.value))))} />
                </label>;
                return <select className="text mono" aria-label={t("mapper.branches")} key={opt.key} value={value} onChange={(e) => changeChoice(opt.key, +e.target.value)}>
                  {opt.branches.map((branch, i) => <option key={i} value={i}>{branch || t("mapper.otherwise")}</option>)}
                </select>;
              })}
            </>}
            <h3>{t("sql.values")}</h3>
            <p>{t(data.parameters.length ? "mapper.placeholder" : "mapper.noValues")}</p>
            {data.parameters.map(({ name, ty }) => {
              const asText = input.asText.includes(name);
              const value = Object.hasOwn(input.values, name) ? input.values[name] : undefined;
              return <div key={name} className="mapper-param">
                <label htmlFor={`field-${name}`}><code>{name}</code> <small>{ty}</small></label>
                <div>
                  <input id={`field-${name}`} aria-label={name} className="text mono" value={value ?? ""} spellCheck={false}
                    placeholder={value === undefined ? t("mapper.emptyInput") : "''"} onChange={(e) => put(name, e.target.value)} />
                  <select className="text" value={asText ? "text" : "auto"} aria-label={name + " · " + t("mapper.text")} onChange={(e) => type(name, e.target.value === "text")}>
                    <option value="auto">{t("mapper.auto")}</option><option value="text">{t("mapper.text")}</option>
                  </select>
                </div>
              </div>;
            })}
          </fieldset>
          <div className="mapper-result" aria-busy={!fresh}>
            {linked && <button type="button" className="mapper-linked" title={linked.path} disabled={!fresh || busy}
              onClick={() => void follow().catch(report)}>
              <ArrowUpRight size={14} /> {baseName(linked.path)} · {linked.title}
            </button>}
            <CodeView text={data.sql} name="preview.sql" database={data.kind} wrap />
            {!!data.statement.issues.length && <div className="mapper-warnings">
              {data.statement.issues.map((issue) => <button type="button" disabled={!fresh} key={issue.from} onClick={() => void follow(issue).catch(report)}>
                <CircleAlert size={14} /> {mapperProblem(issue)}
              </button>)}
            </div>}
          </div>
        </div>}
      {data && <p role="status" className={error ? "bad" : data.limit ? "warn" : ""}>
        {error || (data.limit ? t(`mapper.limit.${data.limit}`) : t(chosen ? "mapper.openDetails" : "mapper.noSource"))}
      </p>}
    </section>
  </Modal>;
}
