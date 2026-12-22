// Where the tables of a mapper are known from: in the status bar, and above
// the code if nothing is known yet.

import { useEffect, useState } from "react";
import { Database, Eye, Plug, Refresh, RotateCcw, Spinner, X } from "../icons";
import type { MapperTables } from "../bindings/MapperTables";
import { connect, readTables, sourceOf, useDatabase } from "../database";
import { relativePath } from "../host/platform";
import { type Key, useT } from "../i18n";
import { chooseDatabase, previewMapper, readMapper, useMappers } from "../mappers";
import { shortcut } from "../shortcuts";
import { type MenuItem, report, set, type Tab, useStore } from "../state";
import { Menu } from "./common";

type T = ReturnType<typeof useT>;

/** So many scripts are named. */
const MOST = 8;

function explain({ from, name, count, scripts, hasClasses }: MapperTables, root: string, t: T): string {
  if (from !== "project") return t(`mapper.${from}` as Key, { name, count });
  const said = t(scripts.length === 0 ? "mapper.fromClasses" : hasClasses ? "mapper.fromBoth" : "mapper.fromScripts", { count });
  return [said, ...scripts.slice(0, MOST).map((path) => relativePath(root, path)), ...(scripts.length > MOST ? ["…"] : [])].join("\n");
}

function menuOf(tab: Tab, known: MapperTables, t: T): MenuItem[] {
  const { source, schema, from, isChosen } = known;
  const choose = (id: string | null) => () => void chooseDatabase(tab, id).catch(report);
  const items: MenuItem[] = [];
  if (from === "connection") items.push({ label: t("mapper.reread"), icon: <Refresh />, run: () => void readTables(source, schema, true).catch(report) });
  else if (source) items.push({ label: t("mapper.connect", { name: known.name }), icon: <Plug />, run: () => void connect(source).catch(report) });
  const sources = useDatabase.getState().list?.sources ?? [];
  items.push(...sources.map(({ id, name }, i) => ({ label: name, checked: id === source, separated: i === 0, run: choose(id) })));
  if (isChosen) items.push({ label: t("mapper.automatic"), icon: <RotateCcw />, separated: true, run: choose(null) });
  items.push({ label: t("database.add"), separated: true, run: () => set({ dialog: { kind: "source", source: null } }) });
  return items;
}

/** Where they are known from, and how to take them from elsewhere. */
export function MapperStatus({ tab }: { tab: Tab }) {
  const t = useT();
  const known = useMappers((s) => s.tables[tab.path]);
  const version = useMappers((s) => s.version);
  const files = useStore((s) => s.filesVersion);
  const root = useStore((s) => s.project?.root ?? "");
  const list = useDatabase((s) => s.list);
  const isConnecting = useDatabase((s) => known !== undefined && s.connecting.includes(known.source));
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  useEffect(() => void readMapper(tab).catch(() => {}), [tab.id, version, files, list]);
  if (!known) return null;
  const { from, name, scripts } = known;
  const isNamed = isConnecting || from === "connection" || from === "memory";
  const label = isNamed ? name : t(from === "nowhere" ? "mapper.noTables" : scripts.length > 0 ? "mapper.scripts" : "mapper.classes");
  return (
    <>
      <button type="button" className="mapper-open" aria-label={t("mapper.preview")} title={`${t("mapper.preview")} ${shortcut("mapperPreview")}`} onClick={previewMapper}>
        <Eye size={14} /> {t("mapper.previewShort")}
      </button>
      <button
        type="button" className={`mapper-tables ${from === "nowhere" && !isConnecting ? "warn" : from === "connection" ? "open" : ""}`} title={explain(known, root, t)}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.top - 6, items: menuOf(tab, known, t) });
        }}
      >
        {isConnecting ? <Spinner className="spin" size={14} /> : <Database size={14} />} {label}
      </button>
      {menu && <Menu above x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
    </>
  );
}

/** Says why no tables are offered, as long as nobody minds. */
export function NoTables({ tab }: { tab: Tab }) {
  const t = useT();
  const known = useMappers((s) => (s.isQuiet ? undefined : s.tables[tab.path]));
  const sources = useDatabase((s) => s.list?.sources) ?? [];
  const isConnecting = useDatabase((s) => known !== undefined && s.connecting.includes(known.source));
  if (known?.from !== "nowhere" || sources.length === 0) return null;
  const source = sourceOf(known.source) ?? (sources.length === 1 ? sources[0] : undefined);
  const connectTo = (id: string) => void (id === known.source ? connect(id) : chooseDatabase(tab, id)).catch(report);
  const others = sources.filter(({ id }) => id !== source?.id);
  return (
    <div className="banner plain">
      <Database />
      <span>{t("mapper.needsDatabase")}</span>
      {source && <button type="button" className="button" disabled={isConnecting} onClick={() => connectTo(source.id)}>{isConnecting && <Spinner className="spin" size={14} />}{t("mapper.connect", { name: source.name })}</button>}
      {others.length > 0 && (
        <button
          type="button" className="button" disabled={isConnecting}
          onClick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            set({ dialog: { kind: "menu", x: box.left, y: box.bottom + 4, items: others.map(({ id, name }) => ({ label: name, run: () => connectTo(id) })) } });
          }}
        >
          {t(source ? "mapper.others" : "sql.pickSource")}
        </button>
      )}
      <button type="button" className="icon-button" title={t("mapper.quiet")} aria-label={t("mapper.quiet")} onClick={() => useMappers.setState({ isQuiet: true })}><X /></button>
    </div>
  );
}
