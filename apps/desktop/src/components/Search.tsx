import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Command, Plus, Search as SearchIcon } from "lucide-react";
import type { Hit } from "../bindings/Hit";
import type { Location } from "../bindings/Location";
import type { SearchScope } from "../bindings/SearchScope";
import { type Action, actions, perform, shortcut } from "../actions";
import { activate, activeTab, closeDialog, open, openLocation, reveal } from "../editor/documents";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { type Key, useT } from "../i18n";
import { projectId, report, useStore } from "../state";
import { FileIcon, KindBadge, Rows } from "./common";
import { useOutline } from "./Structure";

interface Choice {
  key: string;
  icon: ReactNode;
  label: string;
  detail?: string;
  hint?: string;
  depth?: number;
  pick: () => unknown;
}

/** A list to choose from with the keyboard. */
function Picker({ placeholder, query, onQuery, choices, header, empty, start = 0, isWaiting = false }: {
  placeholder: string;
  query: string;
  onQuery: (query: string) => void;
  choices: Choice[];
  header?: ReactNode;
  empty?: ReactNode;
  start?: number;
  /** Whether the choices are still those of an earlier query. */
  isWaiting?: boolean;
}) {
  const [index, setIndex] = useState(start);
  const input = useRef<HTMLInputElement>(null);
  // Enter before the answer means the first of the new choices, not one of the old.
  const wanted = useRef<string | null>(null);
  useEffect(() => setIndex(query === "" ? start : 0), [query, start]);
  useEffect(() => {
    // The last query is still there. Typing replaces it.
    input.current?.focus();
    input.current?.select();
  }, []);
  const pick = (choice: Choice | undefined) => {
    if (!choice) return;
    closeDialog();
    Promise.resolve(choice.pick()).catch(report);
  };
  const selected = Math.min(index, choices.length - 1);
  useEffect(() => {
    if (isWaiting || wanted.current !== query) return;
    wanted.current = null;
    pick(choices[selected]);
  });
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && closeDialog()}>
      <div
        className="picker" role="dialog" onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === "ArrowDown") setIndex(Math.min(selected + 1, choices.length - 1));
          else if (e.key === "ArrowUp") setIndex(Math.max(selected - 1, 0));
          else if (e.key === "PageDown") setIndex(Math.min(selected + 10, choices.length - 1));
          else if (e.key === "PageUp") setIndex(Math.max(selected - 10, 0));
          else if (e.key === "Enter") {
            if (isWaiting) wanted.current = query;
            else pick(choices[selected]);
          }
          else if (e.key === "Escape") closeDialog();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      >
        {header}
        <label className="picker-input">
          <SearchIcon size={16} />
          <input ref={input} value={query} onChange={(e) => onQuery(e.target.value)} placeholder={placeholder} spellCheck={false} />
        </label>
        <Rows
          items={choices} selected={selected} height={28} className="picker-rows" empty={empty}
          render={(c, i, style) => (
            <div key={c.key} className={`row ${i === selected ? "selected" : ""}`} style={{ ...style, paddingLeft: 14 + (c.depth ?? 0) * 15 }} onMouseMove={() => i !== selected && setIndex(i)} onClick={() => pick(c)}>
              {c.icon}<span className="name">{c.label}</span>
              {c.detail && <span className="detail">{c.detail}</span>}
              {c.hint && <kbd>{c.hint}</kbd>}
            </div>
          )}
        />
      </div>
    </div>
  );
}

const matches = (query: string, label: string) => label.toLowerCase().includes(query.trim().toLowerCase());

const scopes: { scope: SearchScope | "actions"; title: Key }[] = [
  { scope: "all", title: "search.all" }, { scope: "types", title: "search.types" }, { scope: "files", title: "search.files" },
  { scope: "members", title: "search.members" }, { scope: "endpoints", title: "search.endpoints" }, { scope: "actions", title: "search.actions" },
];

let lastQuery = "";

export function SearchEverywhere({ scope: initial }: { scope: SearchScope | "actions" }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const filesVersion = useStore((s) => s.filesVersion);
  const [scope, setScope] = useState(initial);
  const [query, setQuery] = useState(lastQuery);
  const [hits, setHits] = useState<Hit[]>([]);
  const [answered, setAnswered] = useState("");
  useEffect(() => setScope(initial), [initial]);
  useEffect(() => {
    lastQuery = query;
    // `Order:42` goes to a line.
    const text = query.replace(/:\d*$/, "").trim();
    if (scope === "actions" || (text === "" && scope !== "endpoints")) return setHits([]);
    let current = true;
    call("search.everywhere", { project: projectId(), query: text, scope }).then((found) => {
      if (!current) return;
      setHits(found);
      setAnswered(`${scope} ${query}`);
    }, (e: unknown) => {
      if (current) setAnswered(`${scope} ${query}`);
      report(e);
    });
    return () => void (current = false);
  }, [query, scope, filesVersion]);

  const line = /:(\d+)$/.exec(query)?.[1];
  const ofActions = (list: Action[]): Choice[] =>
    list.map((a) => ({ key: `a-${a.id}`, icon: <Command className="icon tone-plain" size={15} />, label: t(a.title), hint: shortcut(a.id), pick: () => perform(a) }));
  const choices: Choice[] = hits.map((h, i) => ({
    key: `${i}-${h.path}-${h.name}`,
    icon: h.kind === "file" ? <FileIcon name={h.name} /> : <KindBadge kind={h.kind} />,
    label: h.name,
    detail: h.libraryType ? `${h.container} · ${h.path.split(/[\\/]/).pop()}` : h.container,
    pick: () => {
      const span = line ? { line: Number(line) - 1, column: 0, endColumn: 0 } : h.kind === "file" ? undefined : h.span;
      return open({ path: h.path, libraryType: h.libraryType, span });
    },
  }));
  if (scope === "all" || scope === "actions") {
    const found = actions.filter((a) => a.id !== "search" && (scope === "actions" || query.trim().length > 1) && matches(query, t(a.title)));
    choices.push(...ofActions(found));
  }
  const header = (
    <div className="picker-tabs" role="tablist">
      {scopes.map((s) => (
        <button key={s.scope} type="button" role="tab" aria-selected={s.scope === scope} className={s.scope === scope ? "active" : ""} onMouseDown={(e) => e.preventDefault()} onClick={() => setScope(s.scope)}>{t(s.title)}</button>
      ))}
    </div>
  );
  // What is shown is the answer to this.
  const isAnswered = answered === `${scope} ${query}`;
  const nothing = query.trim() !== "" && isAnswered;
  const asks = scope === "endpoints" || (scope !== "actions" && query.replace(/:\d*$/, "").trim() !== "");
  return (
    <div
      onKeyDownCapture={(e) => {
        if (e.key !== "Tab") return;
        e.preventDefault();
        const at = scopes.findIndex((s) => s.scope === scope);
        setScope(scopes[(at + (e.shiftKey ? scopes.length - 1 : 1)) % scopes.length]?.scope ?? "all");
      }}
      data-root={root}
    >
      <Picker
        placeholder={t("search.placeholder")} query={query} onQuery={setQuery} choices={choices} header={header} isWaiting={asks && !isAnswered}
        empty={<p className="empty">{t(nothing ? "search.nothing" : "search.hint")}</p>}
      />
    </div>
  );
}

export function RecentFiles() {
  const t = useT();
  const [query, setQuery] = useState("");
  const { tabs, recentTabs, project } = useStore();
  const choices = recentTabs.flatMap((id): Choice[] => {
    const tab = tabs.find((x) => x.id === id);
    if (!tab || !matches(query, tab.title)) return [];
    const detail = tab.libraryType ?? relativePath(project?.root ?? "", tab.path);
    return [{ key: id, icon: <FileIcon name={tab.title} kind={/\.java$/.test(tab.title) ? "class" : null} />, label: tab.title, detail, pick: () => activate(id) }];
  });
  // The second entry is the file one was in before.
  return <Picker placeholder={t("actions.recentFiles")} query={query} onQuery={setQuery} choices={choices} start={Math.min(1, choices.length - 1)} />;
}

export function StructurePicker() {
  const t = useT();
  const [query, setQuery] = useState("");
  const items = useOutline();
  const line = useStore((s) => s.cursor.line);
  const start = useMemo(() => Math.max(0, items.findLastIndex((i) => i.span.line < line)), [items, line]);
  const choices = items.filter((i) => matches(query, i.name)).map((i, n): Choice => ({
    key: String(n), icon: <KindBadge kind={i.kind} />, label: i.name, detail: i.detail, depth: i.depth, pick: () => reveal(i.span),
  }));
  return <Picker placeholder={activeTab()?.title ?? t("actions.structure")} query={query} onQuery={setQuery} choices={choices} start={start} />;
}

export function Locations({ title, locations, extra }: { title: string; locations: Location[]; extra?: { label: string; run: () => void } }) {
  const [query, setQuery] = useState("");
  const choices = locations.filter((l) => matches(query, `${l.container} ${l.title}`)).map((l, i): Choice => ({
    key: String(i), icon: l.path.endsWith(".xml") ? <FileIcon name={l.path} /> : <KindBadge kind={l.title.includes("(") ? "method" : "class"} />,
    label: l.title, detail: l.container, pick: () => openLocation(l),
  }));
  if (extra && matches(query, extra.label)) choices.push({ key: "extra", icon: <Plus className="icon" size={14} />, label: extra.label, detail: "", pick: extra.run });
  return <Picker placeholder={title} query={query} onQuery={setQuery} choices={choices} />;
}
