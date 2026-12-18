// The files of a resource bundle side by side: every key with its text in
// each language, what is missing marked, and all of it editable in place.

import { type KeyboardEvent, useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, CheckCircle2, FileText, Languages, Plus, Search, Table2, X } from "lucide-react";
import type { Bundle } from "../bindings/Bundle";
import type { BundleKey } from "../bindings/BundleKey";
import { activeTab, onDiskChange, open, reloadFiles, reveal, saveAll, showBundle } from "../editor/documents";
import { call } from "../host/api";
import { baseName, folderOf } from "../host/platform";
import { languageOf, useT } from "../i18n";
import { type MenuItem, projectId, report, set, type Tab, useStore } from "../state";
import { IconButton } from "./common";

export const isProperties = (tab: Tab) => !tab.libraryType && !tab.comparison && tab.path.endsWith(".properties");

/** Host calls about bundles, one after the other, so that each sees what the one before did. */
let queue: Promise<unknown> = Promise.resolve();
function inTurn<T>(job: () => Promise<T>): Promise<T> {
  const next = queue.then(job);
  queue = next.catch(() => {});
  return next;
}

/** The bundles last read, so that a tab shows its own at once when it comes back. */
const known = new Map<string, Bundle | null>();

const sameFolder = (folder: string, paths: string[]) =>
  paths.some((p) => p === folder || folder.startsWith(`${p}/`) || folder.startsWith(`${p}\\`) || folderOf(p) === folder);

/** The switch between the text of a `.properties` file and its bundle, with the bundle when it is shown. */
export function BundleModes({ tab }: { tab: Tab }) {
  const t = useT();
  // `undefined` until it is known whether there is a bundle.
  const [bundle, setKnown] = useState<Bundle | null | undefined>(known.get(tab.path));
  const setBundle = (next: Bundle | null) => {
    known.set(tab.path, next);
    setKnown(next);
  };
  const read = () => inTurn(() => call("bundle.read", { project: projectId(), path: tab.path })).then(setBundle, report);
  useEffect(() => {
    void read();
    return onDiskChange((paths) => sameFolder(folderOf(tab.path), paths) && void read());
    // A file saved from its text changes the bundle as well.
  }, [tab.path, tab.version]);
  useEffect(() => {
    if (bundle === null && tab.bundle) void showBundle(tab.id, false);
  }, [bundle, tab.bundle]);
  if (!bundle) return null;
  const change = (job: () => Promise<Bundle>) =>
    inTurn(async () => {
      await saveAll();
      const next = await job();
      setBundle(next);
      await reloadFiles(next.files.map((f) => f.path));
    }).catch(report);
  return (
    <>
      {tab.bundle && <BundleTable bundle={bundle} change={change} tab={tab} />}
      <div className="mode-bar">
        <div className="segments" role="tablist">
          <button type="button" role="tab" aria-selected={!tab.bundle} className={tab.bundle ? "" : "active"} onClick={() => void showBundle(tab.id, false)}>
            <FileText size={12} />
            {t("bundle.text")}
          </button>
          <button type="button" role="tab" aria-selected={tab.bundle === true} className={tab.bundle ? "active" : ""} onClick={() => void showBundle(tab.id, true)}>
            <Table2 size={12} />
            {t("bundle.table")}
          </button>
        </div>
        <span>{t("bundle.of", { count: bundle.files.length, name: bundle.name })}</span>
      </div>
    </>
  );
}

/** What a locale is called in the language of the window. */
function useLocaleName(): (locale: string) => string {
  const t = useT();
  const language = languageOf(useStore((s) => s.settings.language));
  return useMemo(() => {
    const names = new Intl.DisplayNames([language === "zh" ? "zh-CN" : "en"], { type: "language", fallback: "none" });
    return (locale: string) => {
      if (!locale) return t("bundle.default");
      try {
        return names.of(locale.replace(/_/g, "-")) ?? locale;
      } catch {
        return locale;
      }
    };
  }, [language]);
}

interface Spot {
  key: string;
  file: number;
}

async function showText(path: string, line: number | null): Promise<void> {
  await open({ path, libraryType: null });
  const tab = activeTab();
  if (tab?.bundle) await showBundle(tab.id, false);
  if (line !== null) reveal({ line, column: 0, endColumn: 0 });
}

function BundleTable({ bundle, change, tab }: { bundle: Bundle; change: (job: () => Promise<Bundle>) => Promise<void>; tab: Tab }) {
  const t = useT();
  const localeName = useLocaleName();
  const [query, setQuery] = useState("");
  const [missingOnly, setMissingOnly] = useState(false);
  const [editing, setEditing] = useState<Spot | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const { files, keys } = bundle;
  const at = { project: projectId(), path: tab.path };
  const isMissing = (k: BundleKey) => k.values.some((v) => v === null);
  const missing = keys.filter(isMissing).length;
  const missingIn = files.map((_, i) => keys.filter((k) => k.values[i] === null).length);
  const wanted = query.trim().toLowerCase();
  const shown = keys.filter(
    (k) => (!missingOnly || isMissing(k)) && (!wanted || k.key.toLowerCase().includes(wanted) || k.values.some((v) => v?.toLowerCase().includes(wanted))),
  );
  useEffect(() => {
    if (missing === 0) setMissingOnly(false);
  }, [missing]);
  const columns = { gridTemplateColumns: `minmax(190px, 280px) repeat(${files.length}, minmax(210px, 1fr))`, minWidth: 190 + files.length * 210 };

  const setValue = (key: string, file: number, value: string | null) =>
    change(() => call("bundle.set", { ...at, key, locale: files[file]?.locale ?? "", value }));
  const commit = (spot: Spot, text: string, then: Spot | null) => {
    const before = keys.find((k) => k.key === spot.key)?.values[spot.file] ?? null;
    setEditing(then);
    // Leaving a missing text empty adds nothing.
    if (text === before || (before === null && text === "")) return;
    void setValue(spot.key, spot.file, text);
  };
  /** The cell after or before one, in reading order, among those shown. */
  const step = (spot: Spot, by: 1 | -1): Spot | null => {
    const row = shown.findIndex((k) => k.key === spot.key);
    const index = row * files.length + spot.file + by;
    if (row < 0 || index < 0 || index >= shown.length * files.length) return null;
    const next = shown[Math.floor(index / files.length)];
    return next ? { key: next.key, file: index % files.length } : null;
  };

  const menu = (k: BundleKey, file: number | null, x: number, y: number) => {
    const items: MenuItem[] = [
      { label: t("bundle.rename"), hint: "⇧F6", run: () => setRenaming(k.key) },
      { label: t("bundle.copyKey"), run: () => void navigator.clipboard.writeText(k.key) },
    ];
    files.forEach((f, i) => {
      const line = k.lines[i] ?? null;
      if (line !== null) items.push({ label: t("bundle.showText", { file: baseName(f.path) }), separated: items.length === 2, run: () => void showText(f.path, line).catch(report) });
    });
    const here = file === null ? undefined : files[file];
    if (file !== null && here && k.values[file] !== null) {
      items.push({ label: t("bundle.removeHere", { file: baseName(here.path) }), separated: true, run: () => void setValue(k.key, file, null) });
    }
    items.push({ label: t("bundle.remove"), separated: file === null || k.values[file] === null, run: () => void change(() => call("bundle.remove", { ...at, key: k.key })) });
    set({ dialog: { kind: "menu", x, y, items } });
  };

  return (
    <div className="bundle">
      <div className="bundle-bar">
        <Languages size={15} className="icon tone-blue" />
        <b>{bundle.name}</b>
        <span className="bundle-count">{t("bundle.keys", { count: keys.length })}</span>
        {files.some((f) => f.escapes) && <span className="tag" title={t("bundle.escapedHint")}>{t("bundle.escaped")}</span>}
        <label className="field bundle-search">
          <Search size={13} />
          <input value={query} placeholder={t("bundle.search")} aria-label={t("bundle.search")} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setQuery("")} />
          {query && <IconButton icon={X} label={t("bundle.clear")} onClick={() => setQuery("")} />}
        </label>
        <button
          type="button" className={`bundle-filter ${missing ? "warn" : "good"} ${missingOnly ? "active" : ""}`} aria-pressed={missingOnly}
          title={t("bundle.missingOnly")} disabled={missing === 0} onClick={() => setMissingOnly(!missingOnly)}
        >
          {missing ? <AlertTriangle size={13} /> : <CheckCircle2 size={13} />}
          {missing ? t("bundle.missingCount", { count: missing }) : t("bundle.complete")}
        </button>
        <button type="button" className="button" onClick={() => { setAdding(true); setEditing(null); }}>
          <Plus size={14} />
          {t("bundle.addKey")}
        </button>
      </div>
      <div className="bundle-grid" role="grid" aria-rowcount={shown.length + 1}>
        <div className="bundle-row bundle-head" role="row" style={columns}>
          <div className="bundle-key" role="columnheader">{t("bundle.key")}</div>
          {files.map((f, i) => (
            <div key={f.path} className="bundle-locale" role="columnheader" title={baseName(f.path)}>
              <span className="bundle-language">{localeName(f.locale)}</span>
              {f.locale && <code>{f.locale}</code>}
              {(missingIn[i] ?? 0) > 0 && <span className="tag warn">{t("bundle.missingIn", { count: missingIn[i] ?? 0 })}</span>}
              <span className="bundle-spacer" />
              <IconButton icon={FileText} label={t("bundle.openFile", { file: baseName(f.path) })} onClick={() => void showText(f.path, null).catch(report)} />
            </div>
          ))}
        </div>
        {adding && (
          <NewKey
            columns={columns} files={files.length} taken={(key) => keys.some((k) => k.key === key)}
            onDone={(key) => {
              setAdding(false);
              if (!key) return;
              setQuery("");
              setMissingOnly(false);
              void setValue(key, 0, "").then(() => setEditing({ key, file: 0 }));
            }}
          />
        )}
        {shown.map((k) => (
          <div key={k.key} className={`bundle-row ${isMissing(k) ? "lacking" : ""}`} role="row" style={columns} onContextMenu={(e) => {
            e.preventDefault();
            const cell = (e.target as Element).closest("[data-file]");
            menu(k, cell ? Number(cell.getAttribute("data-file")) : null, e.clientX, e.clientY);
          }}>
            <KeyCell
              name={k.key} renaming={renaming === k.key} taken={(key) => keys.some((other) => other.key === key)}
              onRename={() => setRenaming(k.key)}
              onRenamed={(to) => {
                setRenaming(null);
                if (to && to !== k.key) void change(() => call("bundle.rename", { ...at, key: k.key, to }));
              }}
            />
            {files.map((f, i) => {
              const value = k.values[i] ?? null;
              const spot = { key: k.key, file: i };
              const isEditing = editing?.key === k.key && editing.file === i;
              return isEditing ? (
                <EditedCell key={f.path} file={i} value={value} onCommit={(text, by) => commit(spot, text, by ? step(spot, by) : null)} onCancel={() => setEditing(null)} />
              ) : (
                <div
                  key={f.path} role="gridcell" tabIndex={0} data-file={i} className={`bundle-cell ${value === null ? "missing" : value === "" ? "blank" : ""}`}
                  onClick={() => setEditing(spot)}
                  onKeyDown={(e) => (e.key === "Enter" || e.key === "F2") && (e.preventDefault(), setEditing(spot))}
                >
                  {value === null ? t("bundle.missing") : value === "" ? t("bundle.empty") : value}
                </div>
              );
            })}
          </div>
        ))}
        {shown.length === 0 && !adding && <p className="bundle-nothing">{t(keys.length ? "bundle.noMatch" : "bundle.none")}</p>}
      </div>
    </div>
  );
}

function KeyCell({ name, renaming, taken, onRename, onRenamed }: {
  name: string;
  renaming: boolean;
  taken: (key: string) => boolean;
  onRename: () => void;
  onRenamed: (to: string | null) => void;
}) {
  const t = useT();
  const [text, setText] = useState(name);
  useEffect(() => setText(name), [renaming, name]);
  if (!renaming) {
    return (
      <div className="bundle-key" role="rowheader" tabIndex={0} title={name} onDoubleClick={onRename} onKeyDown={(e) => e.key === "F6" && e.shiftKey && (e.preventDefault(), onRename())}>
        {name}
      </div>
    );
  }
  const clash = text.trim() !== name && taken(text.trim());
  return (
    <div className="bundle-key editing" role="rowheader">
      <input
        autoFocus value={text} aria-label={t("bundle.rename")} aria-invalid={clash} spellCheck={false}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => onRenamed(clash ? null : text.trim() || null)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.nativeEvent.isComposing) return;
          if (e.key === "Enter" && !clash) onRenamed(text.trim() || null);
          if (e.key === "Escape") onRenamed(null);
        }}
      />
      {clash && <small>{t("bundle.keyTaken", { key: text.trim() })}</small>}
    </div>
  );
}

function NewKey({ columns, files, taken, onDone }: { columns: object; files: number; taken: (key: string) => boolean; onDone: (key: string | null) => void }) {
  const t = useT();
  const [text, setText] = useState("");
  const clash = taken(text.trim());
  return (
    <div className="bundle-row bundle-new" role="row" style={columns}>
      <div className="bundle-key editing">
        <input
          autoFocus value={text} placeholder={t("bundle.newKey")} aria-label={t("bundle.addKey")} aria-invalid={clash} spellCheck={false}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => !text.trim() && onDone(null)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Enter" && !clash) onDone(text.trim() || null);
            if (e.key === "Escape") onDone(null);
          }}
        />
        {clash && <small>{t("bundle.keyTaken", { key: text.trim() })}</small>}
      </div>
      <div className="bundle-hint" style={{ gridColumn: `span ${files}` }}>{t("bundle.editHint")}</div>
    </div>
  );
}

function EditedCell({ file, value, onCommit, onCancel }: {
  file: number;
  value: string | null;
  onCommit: (text: string, then: 1 | -1 | null) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const box = useRef<HTMLTextAreaElement>(null);
  const done = useRef(false);
  const fit = () => {
    const area = box.current;
    if (!area) return;
    area.style.height = "auto";
    area.style.height = `${area.scrollHeight}px`;
  };
  useEffect(fit, []);
  const finish = (then: 1 | -1 | null) => {
    if (done.current || !box.current) return;
    done.current = true;
    onCommit(box.current.value, then);
  };
  const keys = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    e.stopPropagation();
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Enter" && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      finish(null);
    } else if (e.key === "Tab") {
      e.preventDefault();
      finish(e.shiftKey ? -1 : 1);
    } else if (e.key === "Escape") {
      done.current = true;
      onCancel();
    }
  };
  return (
    <div className="bundle-cell editing" role="gridcell" data-file={file}>
      <textarea
        ref={box} autoFocus rows={1} defaultValue={value ?? ""} spellCheck={false} aria-label={t("bundle.editHint")} title={t("bundle.editHint")}
        placeholder={value === null ? t("bundle.missing") : ""}
        onFocus={(e) => e.target.setSelectionRange(e.target.value.length, e.target.value.length)}
        onInput={fit} onKeyDown={keys} onBlur={() => finish(null)}
      />
    </div>
  );
}

