// The panel with the databases of the project: what is in them, and the
// consoles one has written for them.

import {
  Bolt, ChevronDown, ChevronRight, CircleAlert, ColumnNode, Console, Database, Filter, type Icon, Info, Key, Link, Lock, Plug, Plus, Refresh, SchemaNode, Spinner, TableNode, ViewNode, X,
} from "../icons";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import type { DatabaseSource } from "../bindings/DatabaseSource";
import { databaseMenu, consoleMenu, openRows, queryTable, schemaMenu, tableMenu } from "../databaseMenus";
import { expand, openConsole, openSchema, openSource, readAllTables, readTable, refreshDatabases, refreshSource, showHidden, useDatabase } from "../database";
import { pieces, type TreeRow, treeRows } from "../databaseTree";
import { open } from "../editor/documents";
import { useT } from "../i18n";
import { type MenuItem, report, set, useStore } from "../state";
import { Empty, IconButton, Menu, Rows } from "./common";
import { Hide } from "./Hide";
import { PanelHeader } from "./PanelHeader";

/** The name of a thing, with what one looks for marked in it. */
function Name({ text, filter, className = "" }: { text: string; filter: string; className?: string }) {
  return <span className={`name ${className}`}>{pieces(text, filter).map((piece, i) => (i % 2 ? <mark key={i}>{piece}</mark> : piece))}</span>;
}

const sourceIn = (row: TreeRow | undefined): string | null => {
  if (!row) return null;
  if ("place" in row) return row.place.source;
  return "source" in row && row.source ? row.source.id : null;
};

const schemaIn = (row: TreeRow | undefined): string => (!row ? "" : "place" in row ? row.place.schema : row.kind === "schema" ? row.schema.name : "");

export default function Databases() {
  const t = useT();
  const state = useDatabase();
  const { list, selected } = state;
  const loading = useStore((s) => s.project?.loading);
  const active = useStore((s) => s.active);
  const [filter, setFilter] = useState("");
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const field = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!loading) void refreshDatabases().catch(report);
  }, [loading]);

  const looked = filter.trim();
  // One can only find what is known.
  useEffect(() => {
    if (looked) void readAllTables().catch(report);
  }, [looked !== ""]);
  const rows = useMemo(() => treeRows(state, looked), [state, looked]);
  const index = rows.findIndex((row) => row.key === selected);
  const row = rows[index];
  const choose = (key: string | null) => useDatabase.setState({ selected: key });
  const source = sourceIn(row) ?? (list?.sources.length === 1 ? list.sources[0]?.id : null) ?? null;

  /** While one looks for something, everything around it stays open. */
  const canFold = (row: TreeRow) => "isOpen" in row && (!looked || row.kind === "table" || row.kind === "group");

  const toggle = (row: TreeRow, wanted?: boolean) => {
    if (!("isOpen" in row) || !canFold(row)) return;
    const opens = wanted ?? !row.isOpen;
    if (!opens) return expand(row.key, false);
    if (row.kind === "source") return void openSource(row.source.id).catch(report);
    if (row.kind === "schema") return void openSchema(row.source.id, row.schema.name).catch(report);
    expand(row.key, true);
    if (row.kind === "table" && !state.inside[row.place.source]?.details[row.key]) void readTable(row.place).catch(report);
  };

  /** What a double click or the Enter key does. */
  const enter = (row: TreeRow) => {
    if (row.kind === "table") openRows(row.place);
    else if (row.kind === "column" || row.kind === "index") openRows(row.place);
    else if (row.kind === "foreign") openRows({ source: row.place.source, schema: row.link.schema, name: row.link.table });
    else if (row.kind === "console") void open({ path: row.console.path, libraryType: null }).catch(report);
    else if (row.kind === "trouble") set({ dialog: { kind: "source", source: row.source, trouble: row.text } });
    else toggle(row);
  };

  const itemsFor = (row: TreeRow | undefined): MenuItem[] => {
    const add = { label: t("database.add"), separated: row !== undefined, run: () => set({ dialog: { kind: "source", source: null } }) };
    switch (row?.kind) {
      case "source":
      case "trouble":
      case "inMemory":
        return [...databaseMenu(row.source), add];
      case "schema":
        return schemaMenu(row.source, row.schema.name);
      case "table":
        return tableMenu(row.place);
      case "column":
        return [{ label: t("database.copyName"), run: () => void navigator.clipboard.writeText(row.column.name) }, ...tableMenu(row.place).map((item, i) => ({ ...item, separated: i === 0 || item.separated }))];
      case "index":
      case "foreign":
      case "group":
        return tableMenu(row.place);
      case "console":
        return consoleMenu(row.console);
      default:
        return list?.hidden ? [add, { label: t("database.showHidden", { count: list.hidden }), run: () => void showHidden().catch(report) }] : [add];
    }
  };

  const keyDown = (e: React.KeyboardEvent) => {
    const move = (to: number) => choose(rows[Math.min(rows.length - 1, Math.max(0, to))]?.key ?? null);
    if (e.key === "ArrowDown") move(index + 1);
    else if (e.key === "ArrowUp") move(index - 1);
    else if (e.key === "ArrowRight" && row && "isOpen" in row) row.isOpen ? move(index + 1) : toggle(row, true);
    else if (e.key === "ArrowLeft" && row) {
      if ("isOpen" in row && row.isOpen && canFold(row)) toggle(row, false);
      else move(rows.slice(0, index).findLastIndex((r) => r.depth < row.depth));
    } else if ((e.key === "Enter" || e.key === "F4") && row) enter(row);
    // As in IDEA, one just types what one looks for.
    else if (e.key.length === 1 && /\S/.test(e.key) && !e.metaKey && !e.ctrlKey && !e.altKey) {
      field.current?.focus();
      return;
    } else return;
    e.preventDefault();
  };

  const refresh = async () => {
    await refreshDatabases();
    const id = sourceIn(row);
    if (id && useDatabase.getState().inside[id]) await refreshSource(id);
  };

  const render = (row: TreeRow, _: number, style: React.CSSProperties) => {
    const chevron = "isOpen" in row
      ? row.isBusy ? <Spinner className="spin" size={14} /> : row.kind === "source" && !row.source.connection ? null : row.isOpen ? <ChevronDown /> : <ChevronRight />
      : null;
    return (
      <div
        key={row.key} role="treeitem" aria-selected={row.key === selected} aria-expanded={"isOpen" in row ? row.isOpen : undefined} data-kind={row.kind}
        className={`row db-${row.kind} ${row.key === selected ? "selected" : ""} ${row.kind === "console" && row.console.path === active ? "current" : ""} ${"source" in row && row.source?.color ? `tint-${row.source.color}` : ""}`}
        style={{ ...style, paddingLeft: 8 + row.depth * 15 }} title={titleOf(row)}
        onClick={(e) => {
          choose(row.key);
          if (row.kind === "group" || row.kind === "consoles" || (e.target as Element).closest(".chevron")) toggle(row);
          if (row.kind === "hidden") void showHidden().catch(report);
        }}
        onDoubleClick={(e) => !(e.target as Element).closest(".chevron, button") && row.kind !== "group" && row.kind !== "consoles" && enter(row)}
        onContextMenu={(e) => {
          e.preventDefault();
          choose(row.key);
          setMenu({ x: e.clientX, y: e.clientY, items: itemsFor(row) });
        }}
      >
        <span className="chevron">{chevron}</span>
        <Content row={row} filter={looked} />
      </div>
    );
  };

  return (
    <section className="panel databases">
      <PanelHeader title={t("tools.database")}>
        <IconButton icon={Plus} label={t("database.add")} onClick={() => set({ dialog: { kind: "source", source: null } })} />
        <IconButton icon={Console} label={t("database.console")} disabled={!source} onClick={() => source && void openConsole(source, schemaIn(row)).catch(report)} />
        <IconButton icon={Refresh} label={t("tree.refresh")} onClick={() => void refresh().catch(report)} />
        <Hide side="right" />
      </PanelHeader>
      {(list?.sources.length ?? 0) > 0 && (
        <div className="db-filter">
          <Filter />
          <input
            ref={field} value={filter} placeholder={t("database.filter")} spellCheck={false} onChange={(e) => setFilter(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setFilter("");
              else if (e.key === "ArrowDown") {
                const first = rows.find((r) => r.kind === "table") ?? rows[0];
                choose(first?.key ?? null);
                document.querySelector<HTMLElement>(".databases .rows")?.focus();
              } else if (e.key === "Enter") {
                const first = rows.find((r) => r.kind === "table");
                if (first) enter(first);
              } else return;
              e.preventDefault();
            }}
          />
          {filter && <IconButton icon={X} label={t("database.clearFilter")} onClick={() => setFilter("")} />}
        </div>
      )}
      <div className="tree" onContextMenu={(e) => {
        e.preventDefault();
        if (!(e.target as Element).closest(".row")) setMenu({ x: e.clientX, y: e.clientY, items: itemsFor(undefined) });
      }}>
        <Rows items={rows} selected={index} tabIndex={0} onKeyDown={keyDown} role="tree" render={render} empty={list && (looked ? <p className="empty">{t("database.noMatch")}</p> : <NoDatabase hidden={list.hidden} />)} />
      </div>
      {menu && <Menu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </section>
  );
}

function NoDatabase({ hidden }: { hidden: number }) {
  const t = useT();
  return (
    <Empty icon={Database}>
      {t("database.none")}
      <span className="db-start">
        <button type="button" className="button" onClick={() => set({ dialog: { kind: "source", source: null } })}><Plus /> {t("database.add")}</button>
        {hidden > 0 && <button type="button" className="link" onClick={() => void showHidden().catch(report)}>{t("database.showHidden", { count: hidden })}</button>}
      </span>
    </Empty>
  );
}

const Icon = ({ of: Shape, tone }: { of: Icon; tone?: string }) => <Shape className={tone ? `icon tone-${tone}` : "icon"} />;

function SourceContent({ source, shown, schemas, filter }: { source: DatabaseSource; shown: number; schemas: number; filter: string }) {
  const t = useT();
  const connecting = useDatabase((s) => s.connecting.includes(source.id));
  const download = useStore((s) => s.download);
  const { connection, origin } = source;
  const stop = (act: () => Promise<unknown>) => (e: React.MouseEvent) => {
    e.stopPropagation();
    void act().catch(report);
  };
  const percent = download?.total ? ` ${Math.round((100 * download.received) / download.total)}%` : "";
  const detail = connecting ? (download ? `${t("database.downloading")}${percent}` : t("database.connecting")) : connection ? `${connection.product} ${connection.version}` : source.product;
  return (
    <>
      <span className={`db-icon ${connection ? "on" : ""}`}><Icon of={Database} tone={connection ? "accent" : "plain"} /></span>
      <Name text={source.name} filter={filter} />
      {source.readOnly && <Lock className="icon tone-plain" size={12} aria-label={t("database.readOnly")} />}
      <span className="detail">{detail}</span>
      {origin?.isForTests && <span className="tag">{t("database.tests")}</span>}
      <span className="db-actions">
        {connection && schemas > 1 && (
          <button type="button" className="db-count" title={t("database.chooseSchemas")} onClick={(e) => { e.stopPropagation(); set({ dialog: { kind: "schemas", source } }); }}>{shown}/{schemas}</button>
        )}
        {!connection && !connecting && <button type="button" className="db-action" title={t("database.connect")} aria-label={t("database.connect")} onClick={stop(() => openSource(source.id))}><Plug /></button>}
        {connection && <button type="button" className="db-action" title={t("database.console")} aria-label={t("database.console")} onClick={stop(() => openConsole(source.id))}><Console /></button>}
      </span>
    </>
  );
}

function Content({ row, filter }: { row: TreeRow; filter: string }): ReactNode {
  const t = useT();
  switch (row.kind) {
    case "source":
      return <SourceContent source={row.source} shown={row.shown} schemas={row.schemas} filter={filter} />;
    case "trouble":
      return <><Icon of={CircleAlert} tone="red" /><span className="name bad">{row.text.replace(/\s*\n\s*/g, " ")}</span><button type="button" className="db-action shown" title={t("database.connectAgain")} aria-label={t("database.connectAgain")} onClick={(e) => { e.stopPropagation(); void openSource(row.source.id).catch(report); }}><Refresh size={14} /></button></>;
    case "inMemory":
      return <><Icon of={Info} tone="plain" /><span className="name faint">{t("database.inMemory")}</span></>;
    case "schema":
      return <><Icon of={SchemaNode} tone={row.schema.isHome ? "accent" : undefined} /><Name text={row.schema.name} filter="" />{row.count !== null && <span className="detail">{row.count}</span>}</>;
    case "table": {
      const { table, place } = row;
      return (
        <>
          <Icon of={table.kind === "view" ? ViewNode : TableNode} />
          <Name text={table.name} filter={filter} />
          {table.comment && <span className="detail">{pieces(table.comment, filter).map((piece, i) => (i % 2 ? <mark key={i}>{piece}</mark> : piece))}</span>}
          <button type="button" className="db-action" title={t("database.query")} aria-label={t("database.query")} onClick={(e) => { e.stopPropagation(); void queryTable(place).catch(report); }}><Console /></button>
        </>
      );
    }
    case "column": {
      const { column, leadsTo } = row;
      return (
        <>
          <Icon of={column.key ? Key : leadsTo ? Link : ColumnNode} tone={column.key ? "yellow" : leadsTo ? "blue" : undefined} />
          <span className={`name ${column.nullable ? "" : "db-needed"}`}>{column.name}</span>
          <code className="db-type">{column.typeName}</code>
          {column.comment && <span className="detail">{column.comment}</span>}
        </>
      );
    }
    case "group":
      return <><Icon of={row.group === "foreign" ? Link : Bolt} tone="plain" /><span className="name">{t(`database.${row.group}`)}</span><span className="detail">{row.count}</span></>;
    case "index":
      return <><Icon of={Bolt} tone={row.index.unique ? "yellow" : "plain"} /><span className="name">{row.index.name}</span><span className="detail">{row.index.columns.join(", ")}</span></>;
    case "foreign":
      return <><Icon of={Link} tone="blue" /><span className="name">{row.link.columns.join(", ")}</span><span className="detail">→ {row.link.table}({row.link.to.join(", ")})</span></>;
    case "nothing":
      return <span className="name faint">{t(row.what === "tables" ? "database.noTables" : "database.noSchemas")}</span>;
    case "hidden":
      return <button type="button" className="link">{t("database.showHidden", { count: row.count })}</button>;
    case "consoles":
      return <><Icon of={Console} tone="plain" /><span className="name">{t("database.consoles")}</span><span className="detail">{row.count}</span></>;
    case "console":
      return <><Icon of={Console} tone="blue" /><Name text={row.console.name} filter={filter} />{row.source && row.source.name !== row.console.name && <span className="detail">{row.source.name}</span>}</>;
  }
}

/** Says more when the mouse rests on a row. */
function titleOf(row: TreeRow): string | undefined {
  switch (row.kind) {
    case "source": {
      const { url, user, connection, origin } = row.source;
      const driver = connection && `${connection.driver} ${connection.driverVersion}`;
      return [url, user, driver, origin && `${origin.path}:${origin.line + 1}`].filter(Boolean).join("\n");
    }
    case "trouble":
      return row.text;
    case "table":
      return [row.table.name, row.table.comment].filter(Boolean).join("\n");
    case "column":
      return [`${row.column.name} ${row.column.typeName}${row.column.nullable ? "" : " NOT NULL"}${row.column.default === null ? "" : ` DEFAULT ${row.column.default}`}`, row.column.comment].filter(Boolean).join("\n");
    case "console":
      return row.console.path;
    default:
      return undefined;
  }
}
