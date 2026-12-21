import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Command, Console, Plus, Search, Table } from "../icons";
import type { Hit } from "../bindings/Hit";
import type { Location } from "../bindings/Location";
import type { SearchScope } from "../bindings/SearchScope";
import { type Action, actions, perform } from "../actions";
import { shortcut } from "../shortcuts";
import { consoleOf, sourceOf } from "../database";
import { activate, activeTab, closeDialog, open, openLocation, reveal } from "../editor/documents";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { type Key, useT } from "../i18n";
import { useOutline } from "../outline";
import { projectId, report, type Tab, useStore } from "../state";
import { FileIcon, KindBadge, Rows } from "./common";
import { DeclarationSign } from "./Structure";

interface Choice {
  key: string;
  icon: ReactNode;
  label: string;
  detail?: string;
  hint?: string;
  depth?: number;
  pick: () => unknown;
}

/** An open tab as a choice. Tables and consoles say which database they belong to. */
function tabChoice(tab: Tab, root: string): Choice {
  const console = consoleOf(tab.path);
  const of = tab.table ?? console?.target;
  return {
    key: tab.id,
    icon: tab.table ? <Table className="icon tone-blue" />
      : console ? <Console className="icon tone-blue" />
        : <FileIcon name={tab.title} kind={/\.java$/.test(tab.title) ? "class" : null} />,
    label: console?.name ?? tab.title,
    detail: of ? [sourceOf(of.source)?.name, of.schema].filter(Boolean).join(" › ") : (tab.libraryType ?? relativePath(root, tab.path)),
    pick: () => activate(tab.id),
  };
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
          <Search />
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
let searchLibraries = true;
const positionSuffix = /:(\d+)(?::(\d*))?$/;

export function SearchEverywhere({ scope: initial }: { scope: SearchScope | "actions" }) {
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const filesVersion = useStore((s) => s.filesVersion);
  const [scope, setScope] = useState(initial);
  const [query, setQuery] = useState(lastQuery);
  const [libraries, setLibraries] = useState(searchLibraries);
  const tabs = useStore((s) => s.tabs);
  const recent = useStore((s) => s.recentTabs);
  const question = JSON.stringify([scope, query, libraries]);
  const [hits, setHits] = useState<Hit[]>([]);
  const [answered, setAnswered] = useState("");
  useEffect(() => setScope(initial), [initial]);
  useEffect(() => {
    lastQuery = query;
    // `Order:42` goes to a line.
    const text = query.replace(positionSuffix, "").trim();
    if (scope === "actions" || (text === "" && scope !== "endpoints")) return setHits([]);
    let current = true;
    const timer = setTimeout(() => void call("search.everywhere", { project: projectId(), query: text, scope, includeLibraries: libraries }).then((found) => {
      if (!current) return;
      setHits(found);
      setAnswered(question);
    }, (e: unknown) => {
      if (current) { setHits([]); setAnswered(question); report(e); }
    }), 55);
    return () => { current = false; clearTimeout(timer); };
  }, [query, scope, libraries, question, filesVersion]);

  const position = positionSuffix.exec(query);
  const column = Math.max(0, Number(position?.[2] || 1) - 1);
  const ofActions = (list: Action[]): Choice[] =>
    list.map((a) => ({ key: `a-${a.id}`, icon: <Command className="icon tone-plain" />, label: t(a.title), hint: shortcut(a.id), pick: () => perform(a) }));
  const choices: Choice[] = hits.map((h, i) => ({
    key: `${i}-${h.path}-${h.name}`,
    icon: h.kind === "file" ? <FileIcon name={h.name} /> : <KindBadge kind={h.kind} />,
    label: h.name,
    detail: h.libraryType ? `${h.container} · ${h.path.split(/[\\/]/).pop()}` : h.container,
    pick: () => {
      const span = position ? { line: Math.max(0, Number(position[1]) - 1), column, endColumn: column } : h.kind === "file" ? undefined : h.span;
      return open({ path: h.path, libraryType: h.libraryType, span });
    },
  }));
  if (scope === "all" && !query.trim()) {
    for (const id of recent) {
      const tab = tabs.find((item) => item.id === id);
      if (tab && !tab.comparison && (libraries || !tab.libraryType)) choices.push(tabChoice(tab, root));
    }
  }
  if (scope === "all" || scope === "actions") {
    const found = actions.filter((a) => a.id !== "search" && (!a.title.startsWith("tools.") || (a.when?.() ?? true)) && (scope === "actions" || query.trim().length > 1) && matches(query, t(a.title)));
    choices.push(...ofActions(found));
  }
  const header = (
    <div className="picker-tabs" role="tablist">
      {scopes.map((s) => (
        <button key={s.scope} type="button" role="tab" aria-selected={s.scope === scope} className={s.scope === scope ? "active" : ""} onMouseDown={(e) => e.preventDefault()} onClick={() => setScope(s.scope)}>{t(s.title)}</button>
      ))}
      {(scope === "all" || scope === "types") && <label className="picker-libraries" onMouseDown={(e) => e.preventDefault()}>
        <input type="checkbox" checked={libraries} onChange={(e) => setLibraries(searchLibraries = e.target.checked)} />{t("search.libraries")}
      </label>}
    </div>
  );
  // What is shown is the answer to this.
  const isAnswered = answered === question;
  const nothing = query.trim() !== "" && isAnswered;
  const asks = scope === "endpoints" || (scope !== "actions" && query.replace(positionSuffix, "").trim() !== "");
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
    const choice = tab && tabChoice(tab, project?.root ?? "");
    return choice && matches(query, choice.label) ? [choice] : [];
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
    key: String(n), icon: <DeclarationSign item={i} withAccess />, label: i.name, detail: i.detail, depth: i.depth, pick: () => reveal(i.span),
  }));
  return <Picker placeholder={activeTab()?.title ?? t("actions.structure")} query={query} onQuery={setQuery} choices={choices} start={start} />;
}

export function Locations({ title, locations, extra }: { title: string; locations: Location[]; extra?: { label: string; run: () => void } }) {
  const [query, setQuery] = useState("");
  const choices = locations.filter((l) => matches(query, `${l.container} ${l.title}`)).map((l, i): Choice => ({
    key: String(i), icon: l.path.endsWith(".xml") ? <FileIcon name={l.path} /> : <KindBadge kind={l.title.includes("(") ? "method" : "class"} />,
    label: l.title, detail: l.container, pick: () => openLocation(l),
  }));
  if (extra && matches(query, extra.label)) choices.push({ key: "extra", icon: <Plus className="icon" />, label: extra.label, detail: "", pick: extra.run });
  return <Picker placeholder={title} query={query} onQuery={setQuery} choices={choices} />;
}
