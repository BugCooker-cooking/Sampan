import { useEffect, useRef, useState } from "react";
import type { LiveTemplate } from "../bindings/LiveTemplate";
import { call } from "../host/api";
import { useT } from "../i18n";
import { Plus, RotateCcw, Trash } from "../icons";
import { report, set, toast, useStore } from "../state";
import { IconButton } from "./common";
import { Segments } from "./Modal";

const blank: LiveTemplate = { key: "", statement: true, body: "" };

export type TemplateDraft = { selected: string; template: LiveTemplate };

export default function Templates({ draft, onChange }: {
  draft?: TemplateDraft;
  onChange: (next?: TemplateDraft) => void;
}) {
  const t = useT();
  const saved = useStore((s) => s.settings.templates);
  const [builtIns, defaults] = useState<LiveTemplate[]>([]);
  const [selected, select] = useState(draft?.selected ?? "sout");
  const [saving, busy] = useState(false);
  const keyField = useRef<HTMLInputElement>(null);
  useEffect(() => { void call("java.templates", {}).then(defaults, report); }, []);
  const original = builtIns.find((item) => item.key === selected);
  const custom = saved.find((item) => item.key === selected);
  const current = custom ?? original ?? blank;
  const template = draft?.template ?? current;
  const items = [...saved, ...builtIns.filter((b) => !saved.some((s) => s.key === b.key))].sort((a,b) => a.key.localeCompare(b.key));
  const dirty = !!draft;
  const change = (next?: LiveTemplate) => {
    const modified = next && (next.body !== current.body || next.key !== current.key || next.statement !== current.statement);
    onChange(modified ? { selected, template: next } : undefined);
  };
  const error = template.key && !/^[a-zA-Z][a-zA-Z0-9_]{0,31}$/.test(template.key) ? t("templates.invalid")
    : items.some((s) => s.key !== selected && s.key === template.key) ? t("templates.conflict")
    : new TextEncoder().encode(template.body).length > 4096 ? t("templates.large") : null;
  const save = async (remove = false) => {
    if (saving || (!remove && (!dirty || error || !template.key || !template.body.trim()))) return;
    busy(true);
    try {
      const templates = saved.filter((x) => x.key !== selected);
      if (!remove) templates.push(template);
      const settings = await call("settings.templates", { templates });
      set((s) => ({ settings: { ...s.settings, templates: settings.templates } }));
      change(undefined);
      select(remove ? original?.key ?? "sout" : template.key);
      keyField.current?.focus({ preventScroll: true });
      toast(t("templates.saved"));
    } finally { busy(false); }
  };
  const pick = (key: string) => {
    if (dirty || saving) return;
    select(key);
    change(undefined);
    if (!key) requestAnimationFrame(() => keyField.current?.focus());
  };
  return <div className="templates">
    <div className="templates-left">
      <div className="tools">
        <IconButton icon={Plus} label={t("templates.new")} disabled={dirty || saving || saved.length >= 100} onClick={() => pick("")} />
        {custom && <IconButton icon={original ? RotateCcw : Trash} label={t(original ? "templates.reset" : "templates.remove")}
          disabled={dirty || saving} onClick={() => void save(true).catch(report)} />}
      </div>
      <div className="template-list" role="listbox" aria-label={t("templates.title")}>
        {items.map((item) => <button type="button" role="option" key={item.key} disabled={dirty || saving}
          aria-selected={selected === item.key} onClick={() => pick(item.key)} title={item.body}>
          <code>{item.key}</code>{saved.includes(item) && <i title={t("templates.custom")} />}
        </button>)}
      </div>
    </div>
    <div className="template-form" onKeyDown={(e) => {
      if ((e.metaKey || e.ctrlKey) && e.code === "KeyS" && !e.nativeEvent.isComposing) {
        e.preventDefault();
        e.stopPropagation();
        void save().catch(report);
      }
    }}>
      <label>{t("templates.key")}
        <input className="text" onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            e.currentTarget.closest(".template-form")?.querySelector("textarea")?.focus();
          }
        }} value={template.key} ref={keyField} readOnly={!!original || saving || !builtIns.length}
          title={original ? t("templates.existing") : undefined} maxLength={32} spellCheck={false}
          onChange={(e) => change({ ...template, key: e.currentTarget.value })} />
        <small>{!selected ? t("templates.new") : custom ? t("templates.custom") : t("templates.builtIn")}</small>
      </label>
      <Segments label={t("templates.scope")} value={template.statement ? "statement" : "member"}
        choices={[["statement", t("templates.statement")], ["member", t("templates.member")]]}
        onChange={(v) => !saving && change({ ...template, statement: v === "statement" })} />
      <textarea className="text mono" aria-label={t("templates.body")} readOnly={saving || !builtIns.length} spellCheck={false} rows={7} value={template.body}
        onChange={(e) => change({ ...template, body: e.currentTarget.value })} />
      <p className={error ? "bad" : "settings-note"}>{error ?? t("templates.hint")}</p>
      <div className="tools">
        {dirty && <button type="button" className="button small" disabled={saving} onClick={() => { change(undefined); if (!selected) select("sout"); }}>{t("templates.discard")}</button>}
        <button type="button" className="button primary small" disabled={saving || !dirty || !!error || !template.key || !template.body.trim()}
          onClick={() => void save().catch(report)}>{t("run.save")}</button>
      </div>
    </div>
  </div>;
}
