import { type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import { Command, Console, Play, Plus, Prompt, Search, Table } from "../icons";
import type { Hit } from "../bindings/Hit";
import type { Location } from "../bindings/Location";
import type { SearchScope } from "../bindings/SearchScope";
import { type Action, actions, perform } from "../actions";
import { inWorkbench } from "../companion";
import { shortcut } from "../shortcuts";
import { inputMethodKey } from "../keys";
import { focusTerminal, newTerminal } from "../consoles";
import { runChoices, runFile } from "../runChoices";
import { runConfiguration, runGradle, runMaven, runTarget } from "../running";
import { ConfigIcon, kinds } from "./ConfigIcon";
import { consoleOf, sourceOf } from "../database";
import { activate, activeTab, closeDialog, open, openLocation, reveal } from "../editor/documents";
import type { Pane } from "../editor/panes";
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
  keepOpen?: boolean;
}

/** An open tab as a choice. Tables and consoles say which database they belong to. */
function tabChoice(tab: Tab, root: string, pane?: Pane): Choice {
  const console = consoleOf(tab.path);
  const of = tab.table ?? console?.target;
  return {
    key: tab.id,
    icon: tab.table ? <Table className="icon tone-blue" />
      : console ? <Console className="icon tone-blue" />
        : <FileIcon name={tab.title} kind={/\.java$/.test(tab.title) ? "class" : null} />,
    label: console?.name ?? tab.title,
    detail: of ? [sourceOf(of.source)?.name, of.schema].filter(Boolean).join(" › ") : (tab.libraryType ?? relativePath(root, tab.path)),
    pick: () => inWorkbench(() => activate(tab.id, false, pane)),
  };
}

const choiceHeight = 32;

/** A list to choose from with the keyboard. */
function Picker({ placeholder, query, onQuery, choices, header, empty, start = 0, isWaiting = false, runMode = false }: {
  placeholder: string;
  query: string;
  onQuery: (query: string) => void;
  choices: Choice[];
  header?: ReactNode;
  empty?: ReactNode;
  start?: number;
  /** Whether the choices are still those of an earlier query. */
  isWaiting?: boolean;
  runMode?: boolean;
}) {
  const t = useT();
  const list = useId();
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
    if (choice.keepOpen) input.current?.focus();
    else closeDialog();
    Promise.resolve(choice.pick()).catch(report);
  };
  const selected = Math.min(Math.max(0, index), choices.length - 1);
  useEffect(() => {
    if (isWaiting || wanted.current !== query) return;
    wanted.current = null;
    pick(choices[selected]);
  });
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && closeDialog()}>
      <div
        className="picker" role="dialog" aria-label={placeholder} onKeyDown={(e) => {
          if (inputMethodKey(e.nativeEvent)) return;
          if (runMode && e.key === "Tab") {
            if (choices.length) setIndex((selected + (e.shiftKey ? -1 : 1) + choices.length) % choices.length);
          } else if (e.key === "ArrowDown") setIndex(Math.min(selected + 1, choices.length - 1));
          else if (e.key === "ArrowUp") setIndex(Math.max(selected - 1, 0));
          else if (e.key === "PageDown") setIndex(Math.min(selected + 10, choices.length - 1));
          else if (e.key === "PageUp") setIndex(Math.max(selected - 10, 0));
          else if (e.key === "Enter") {
            if (runMode && (e.repeat || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey)) return;
            if (isWaiting) wanted.current = query;
            else pick(choices[selected]);
          } else if (e.key === "Escape") closeDialog();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
      >
        <label className="picker-input">
          {runMode ? <Prompt size={19} /> : <Search size={19} />}
          <input ref={input} autoComplete="off" value={query} onChange={(e) => { wanted.current = null; onQuery(e.target.value); }}
            onPaste={e => { if (runMode && /[\x00-\x1f\x7f\u2028\u2029]/.test(e.clipboardData.getData("text"))) e.preventDefault(); }}
            aria-label={placeholder} role="combobox" aria-expanded="true" aria-controls={list}
            aria-activedescendant={selected >= 0 ? list + "-" + selected : undefined}
            placeholder={placeholder} spellCheck={false} />
          {selected >= 0 && !isWaiting && <span className="picker-position">{selected + 1} / {choices.length}</span>}
        </label>
        {header}
        <div id={list} role="listbox" aria-label={placeholder} style={{ display: "flex", flexDirection: "column", minHeight: 0 }}>
          <Rows
            items={choices} selected={selected} height={choiceHeight} className="picker-rows" empty={empty}
            style={runMode ? { height: `min(44vh, ${12 + choiceHeight * Math.max(choices.length, 3)}px)` } : undefined}
            render={(c, i, style) => (
              <div key={c.key} id={list + "-" + i} role="option" aria-selected={i === selected} className={`row ${i === selected ? "selected" : ""}`} style={{ ...style, paddingLeft: 14 + (c.depth ?? 0) * 15 }} onMouseMove={() => i !== selected && setIndex(i)} onClick={() => pick(c)}>
                {c.icon}<span className="name">{c.label}</span>
                {c.detail && <span className="detail">{c.detail}</span>}
                {c.hint && <kbd>{c.hint}</kbd>}
              </div>
            )}
          />
        </div>
        <div className="picker-keys">
          <span><kbd>↑</kbd><kbd>↓</kbd>{t("search.move")}</span>
          {header && !runMode && <span><kbd>Tab</kbd>{t("search.scope")}</span>}
          <span><kbd>↵</kbd>{t("search.accept")}</span>
          <span><kbd>Esc</kbd>{t("search.dismiss")}</span>
        </div>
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

export function SearchEverywhere({ scope, pane }: { scope: SearchScope | "actions" | "run"; pane?: Pane }) {
  // Never carry over search text or a deferred Enter into the run picker.
  return scope === "run" ? <RunAnything /> : <SearchResults initial={scope} pane={pane} />;
}

/** Prefer saved configurations and IDE build runners. Only the explicitly
 * labelled terminal choice sends the user's single line to a new shell. */
function RunAnything() {
  const t = useT();
  const project = useStore((s) => s.project);
  const tab = useStore(runFile);
  const { targets, configs, target, chosen } = runChoices(useStore((s) => s.configurations), tab);
  const [query, setQuery] = useState("");
  const choices: Choice[] = [];
  const current = t("title.currentFile");
  const run = t("title.run");
  const text = query.trim();
  const command = /^(mvn|maven|gradle)\s+(.+)$/i.exec(text);
  const mavenGoals = project && project.modules > project.gradleModules && /^\s*m(vn|aven)\s+$/i.test(query);
  if (!command) {
    for (const item of targets) {
      if (!matches(query, item.mainClass + " " + item.name)) continue;
      const choice = {
        key: "file-" + item.mainClass, label: item.name, hint: run,
        detail: [current, item.ambiguous && item.module, item.mainClass].filter(Boolean).join(" · "),
        icon: item.springBoot ? <ConfigIcon kind="springBoot" /> : <KindBadge kind="class" />,
        pick: () => runTarget(item),
      };
      if (item === target) choices.unshift(choice);
      else choices.push(choice);
    }
  }
  // The default name of a saved build is itself a command. Keep its module,
  // environment and VM options, and offer the plain command as a separate row.
  const exactNames: Choice[] = [];
  for (const config of configs) {
    const kind = t(kinds[config.kind].title);
    const build = config.kind === "maven" || config.kind === "gradle";
    const scope = build ? config.module || t("configs.wholeProject") : config.mainClass || config.testClass;
    const detail = [kind, scope].filter(Boolean).join(" · ");
    if (!matches(query, command ? config.name : config.name + " " + detail)) continue;
    const debug = config.kind === "remote";
    const choice = {
      key: "config-" + config.id, label: config.name, detail, hint: debug ? t("title.debug") : run,
      icon: <ConfigIcon kind={config.kind} />, pick: () => runConfiguration(config.id, debug),
    };
    const group = config.name === text ? exactNames : choices;
    if (config === chosen) group.unshift(choice);
    else group.push(choice);
  }
  for (const kind of ["maven", "gradle"] as const) {
    const gradle = kind === "gradle";
    if (!project || (gradle ? !project.gradleModules : project.modules <= project.gradleModules)) continue;
    const icon = <ConfigIcon kind={kind} />;
    const prefix = gradle ? "gradle" : "mvn";
    if (command) {
      if (gradle !== (command[1]!.toLowerCase() === "gradle")) continue;
      const args = command[2]!;
      if (/[;&|<>`\r\n]|\$\(/.test(args)) continue;
      choices.unshift({
        key: kind, label: text, detail: t("configs.wholeProject") + " · " + project.name, icon, hint: run,
        pick: () => (gradle ? runGradle : runMaven)(args, null),
      });
    } else if (!mavenGoals && (matches(query, prefix) || matches(query, kind))) {
      const exact = [prefix, kind].includes(text.toLowerCase());
      choices.splice(exact ? 0 : choices.length, 0, {
        key: kind, label: t(kinds[kind].title), detail: t(gradle ? "runAnything.gradle" : "runAnything.maven"),
        icon, hint: t("runAnything.command"), keepOpen: true, pick: () => setQuery(prefix + " "),
      });
    }
  }
  if (!command && matches(query, t("runAnything.terminal") + " terminal")) {
    choices.push({
      key: "terminal", label: t("runAnything.terminal"), icon: <Console className="icon tone-plain" />,
      hint: shortcut("terminal"), pick: () => focusTerminal(),
    });
  }
  const hasBuild = choices.some(item => item.key === "maven" || item.key === "gradle");
  if (project && text && !mavenGoals && !/[\x00-\x1f\x7f\u2028\u2029]/.test(query) && !(command && hasBuild)) {
    const shell: Choice = {
      key: "shell", label: text, detail: project.name, hint: t("runAnything.shell"),
      icon: <Console className="icon tone-green" />, pick: () => newTerminal(project.root, text),
    };
    if (/\s/.test(text) && !hasBuild) choices.unshift(shell);
    else choices.push(shell);
  }
  if (mavenGoals) {
    choices.unshift(...["test", "clean", "clean package", "clean install", "spring-boot:run"].map(goals => ({
      key: "mvn-" + goals, label: "mvn " + goals, hint: run, detail: project.name,
      icon: <ConfigIcon kind="maven" />, pick: () => runMaven(goals, null),
    })));
  }
  choices.unshift(...exactNames);
  return <Picker query={query} onQuery={setQuery} choices={choices} runMode placeholder={t("runAnything.placeholder")}
    header={<div className="picker-tabs">
      <strong style={{ display: "flex", alignItems: "center", gap: 6, paddingLeft: 6 }}><Play className="icon tone-green" />{t("runAnything.title")}</strong>
      <span className="picker-libraries"><kbd>{shortcut("runAnything")}</kbd></span>
    </div>}
    empty={<p className="empty">{t("runAnything.noMatch")}</p>}
  />;
}

function SearchResults({ initial, pane }: { initial: SearchScope | "actions"; pane?: Pane }) {
  const axis = useStore((s) => s.split?.axis);
  const t = useT();
  const root = useStore((s) => s.project?.root ?? "");
  const filesVersion = useStore((s) => s.filesVersion);
  const [scope, setScope] = useState(initial);
  const [query, setQuery] = useState(lastQuery);
  const [libraries, setLibraries] = useState(searchLibraries);
  const tabs = useStore((s) => s.tabs);
  const recent = useStore((s) => s.recentTabs);
  const loading = useStore(s => s.project?.loading);
  const question = JSON.stringify([root, scope, query, libraries, filesVersion, loading]);
  const [hits, setHits] = useState<Hit[]>([]);
  const [answered, setAnswered] = useState("");
  useEffect(() => setScope(initial), [initial]);
  useEffect(() => {
    lastQuery = query;
    // `Order:42` goes to a line.
    const text = query.replace(positionSuffix, "").trim();
    if (scope === "actions" || (text === "" && scope !== "endpoints")) {
      setAnswered("");
      return setHits([]);
    }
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
      return inWorkbench(() => open({ path: h.path, libraryType: h.libraryType, span }, { pane }));
    },
  }));
  if (scope === "all" && !query.trim()) {
    for (const id of recent) {
      const tab = tabs.find((item) => item.id === id);
      if (tab && !tab.comparison && (libraries || !tab.libraryType)) choices.push(tabChoice(tab, root, pane));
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
      {axis && pane && scope !== "actions" && <span className="picker-destination">
        {axis === "right" ? t(pane === "first" ? "search.openLeft" : "search.openRight")
          : t(pane === "first" ? "search.openAbove" : "search.openBelow")}
      </span>}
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
        if (e.key !== "Tab" || inputMethodKey(e.nativeEvent)) return;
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
    key: String(n), icon: <DeclarationSign item={i} withAccess />, label: i.name, detail: i.detail, depth: i.depth, pick: () => inWorkbench(() => reveal(i.span)),
  }));
  return <Picker placeholder={activeTab()?.title ?? t("actions.structure")} query={query} onQuery={setQuery} choices={choices} start={start} />;
}

export function Locations({ title, locations, extra }: { title: string; locations: Location[]; extra?: { label: string; run: () => void } }) {
  const [query, setQuery] = useState("");
  const choices = locations.filter((l) => matches(query, `${l.container} ${l.title}`)).map((l, i): Choice => ({
    key: String(i), icon: l.path.endsWith(".xml") ? <FileIcon name={l.path} /> : <KindBadge kind={l.title.includes("(") ? "method" : "class"} />,
    label: l.title, detail: l.container, pick: () => inWorkbench(() => openLocation(l)),
  }));
  if (extra && matches(query, extra.label)) choices.push({ key: "extra", icon: <Plus className="icon" />, label: extra.label, detail: "", pick: extra.run });
  return <Picker placeholder={title} query={query} onQuery={setQuery} choices={choices} />;
}
