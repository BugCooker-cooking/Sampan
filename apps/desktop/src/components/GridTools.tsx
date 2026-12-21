// What stands above and below rows: the buttons that change them, and what is
// to be said about them.

import { ChevronFirst, ChevronLast, ChevronLeft, ChevronRight, CodePage, Download, Lock, Minus, Plus, Refresh, Spinner, TriangleAlert, Undo, Upload } from "../icons";
import { useState } from "react";
import { countChanges } from "../grid";
import { isMac } from "../host/platform";
import { useT } from "../i18n";
import { changeSheet, columnOf, countRows, insertRow, limits, limitSheet, preview, readAgain, readRows, removeRows, restoreAll, type Sheet, submit, summaryOf, useSheets } from "../sheets";
import { canRepeat, readMore } from "../sqlRuns";
import { report, set } from "../state";
import { durationOf } from "../statements";
import { IconButton, keepFocus, Menu } from "./common";

export const counted = (n: number) => n.toLocaleString("en-US");
const keys = (mac: string, other: string) => (isMac ? mac : other);

/** There is never more than one grid to be seen. */
export const focusGrid = () => document.querySelector<HTMLElement>(".grid-input")?.focus({ preventScroll: true });

/** Buttons to add and remove rows, and for what to do with changes. */
export function EditTools({ id }: { id: string }) {
  const t = useT();
  const sheet = useSheets((all) => all[id]);
  if (!sheet || sheet.locked) return null;
  const count = countChanges(sheet.changes);
  const isBusy = sheet.isSending || sheet.isReading;
  return (
    <span className="grid-edit">
      <IconButton icon={Plus} label={`${t("grid.insertRow")} ${keys("⌘N", "Alt+Insert")}`} disabled={isBusy} onClick={() => { insertRow(id); focusGrid(); }} />
      <IconButton icon={Minus} label={`${t("grid.deleteRows", { count: 1 })} ${keys("⌘⌫", "Ctrl+Y")}`} disabled={isBusy || sheet.order.length === 0} onClick={() => removeRows(id)} />
      {count > 0 && (
        <>
          <i className="bar" />
          <IconButton icon={Undo} label={t("grid.restoreAll")} disabled={isBusy} onClick={() => restoreAll(id)} />
          <IconButton icon={CodePage} label={t("grid.preview")} disabled={isBusy} onClick={() => void preview(id).catch(report)} />
          <button type="button" className="button primary small" title={keys("⌘⏎", "Ctrl+Enter")} disabled={isBusy} onClick={() => void submit(id).catch(report)}>
            {sheet.isSending ? <Spinner className="spin" /> : <Upload />} {t("grid.submitCount", { count })}
          </button>
        </>
      )}
    </span>
  );
}

export function RefreshButton({ id }: { id: string }) {
  const t = useT();
  const isReading = useSheets((all) => all[id]?.isReading ?? false);
  return <IconButton icon={Refresh} label={`${t("tree.refresh")} ${keys("⌘R", "Ctrl+F5")}`} disabled={isReading} onClick={() => void readAgain(id).catch(report)} />;
}

export function ExportButton({ id }: { id: string }) {
  const t = useT();
  const isEmpty = useSheets((all) => (all[id]?.fields.length ?? 0) === 0);
  return <IconButton icon={Download} label={t("grid.exportDots")} disabled={isEmpty} onClick={() => set({ dialog: { kind: "export", sheet: id } })} />;
}

/** Goes through the rows of a table, some hundreds at a time. */
export function Pages({ id }: { id: string }) {
  const t = useT();
  const sheet = useSheets((all) => all[id]);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  if (!sheet) return null;
  const { offset, limit, rows, total, more, isReading, isCounting } = sheet;
  const go = (to: number) => void readRows(id, { offset: Math.max(0, to) }).catch(report);
  const last = async () => {
    if (total === null) await countRows(id);
    const now = useSheets.getState()[id]?.total;
    if (now) go(Math.floor((now - 1) / limit) * limit);
  };
  const isPaged = limit > 0 && (offset > 0 || more);
  const range = rows.length === 0 ? "0" : `${counted(offset + 1)}–${counted(offset + rows.length)}`;
  return (
    <span className="grid-pages">
      {isPaged && <IconButton icon={ChevronFirst} label={t("grid.firstPage")} disabled={isReading || offset === 0} onClick={() => go(0)} />}
      {isPaged && <IconButton icon={ChevronLeft} label={t("grid.previousPage")} disabled={isReading || offset === 0} onClick={() => go(offset - limit)} />}
      <button
        type="button" className="grid-range" title={t("grid.pageSize")}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom + 4 });
        }}
      >
        {total !== null && !isPaged ? t("grid.rows", { count: total }) : range}
      </button>
      {isPaged && (
        <button type="button" className="grid-total" title={t("grid.count")} disabled={isCounting || total !== null} onClick={() => void countRows(id).catch(report)}>
          {isCounting ? <Spinner className="spin" size={14} /> : total === null ? t("grid.ofMore", { count: counted(offset + rows.length) }) : t("grid.of", { count: counted(total) })}
        </button>
      )}
      {isPaged && <IconButton icon={ChevronRight} label={t("grid.nextPage")} disabled={isReading || !more} onClick={() => go(offset + limit)} />}
      {isPaged && <IconButton icon={ChevronLast} label={t("grid.lastPage")} disabled={isReading || !more} onClick={() => void last().catch(report)} />}
      {menu && (
        <Menu x={menu.x} y={menu.y} onClose={() => setMenu(null)} items={limits.map((n) => ({ label: t("grid.perPage", { count: n }), checked: n === limit, run: () => limitSheet(id, n) }))} />
      )}
    </span>
  );
}

/** Why something has not worked. It goes with the next attempt. */
export function GridTrouble({ id }: { id: string }) {
  const t = useT();
  const trouble = useSheets((all) => all[id]?.trouble ?? null);
  if (!trouble) return null;
  return (
    <div className="grid-trouble" role="alert">
      <TriangleAlert /> <span>{trouble}</span>
      <button type="button" className="link" onMouseDown={keepFocus} onClick={() => changeSheet(id, { trouble: null })}>{t("grid.dismiss")}</button>
    </div>
  );
}

function Rowcount({ sheet }: { sheet: Sheet }) {
  const t = useT();
  const { id, rows, order, more, total, filter, changes, isTable, isCounting } = sheet;
  if (isTable) return null;
  const shown = order.length - changes.added.length;
  return (
    <>
      <span>{filter && shown !== rows.length ? t("grid.filtered", { count: counted(shown), total: counted(rows.length) }) : t("grid.rows", { count: rows.length })}{total !== null && total > rows.length ? ` ${t("grid.of", { count: counted(total) })}` : ""}</span>
      {more && canRepeat(id) && (
        <>
          <button type="button" className="link" onClick={() => void readMore(id).catch(report)}>{t("grid.readMore")}</button>
          {total === null && <button type="button" className="link" disabled={isCounting} onClick={() => void countRows(id).catch(report)}>{isCounting ? <Spinner className="spin" size={12} /> : t("grid.count")}</button>}
        </>
      )}
      {more && !canRepeat(id) && <span className="warn">{t("grid.isMore")}</span>}
    </>
  );
}

/** Nobody expects to change these, or it is not clear yet. */
const isPlain = (why: string) => why === "grid.locked.plan" || why === "grid.locked.unknown";

/** One line below the rows: how many there are, what is chosen, and why nothing can be changed. */
export function GridStatus({ id }: { id: string }) {
  const t = useT();
  const sheet = useSheets((all) => all[id]);
  if (!sheet) return null;
  const { micros, locked, detail, isReading, fields, selection, order } = sheet;
  const summary = summaryOf(sheet);
  const field = fields[selection.head.column];
  const type = columnOf(sheet, selection.head.column)?.typeName ?? field?.typeName;
  return (
    <footer className="grid-status">
      {isReading ? <span><Spinner className="spin" size={12} /> {t("grid.reading")}</span> : <Rowcount sheet={sheet} />}
      {!isReading && micros > 0 && <span className="faint">{durationOf(micros)}</span>}
      {locked && fields.length > 0 && !isPlain(locked) && <span className="faint grid-lock" title={t(locked)}><Lock size={12} /> {t(locked)}</span>}
      {!locked && detail && !detail.isUnique && <span className="warn grid-lock" title={t("grid.noKeyText")}><TriangleAlert size={12} /> {t("grid.noKey")}</span>}
      <span className="space" />
      {summary && (
        <span className="grid-sum">
          {t("grid.chosen", { count: summary.count })}
          {summary.sum !== null && <> <b>{t("grid.sum")}</b> {summary.sum} <b>{t("grid.average")}</b> {summary.average}</>}
        </span>
      )}
      {field && order.length > 0 && !summary && <code>{field.name || field.label} <i>{type}</i></code>}
    </footer>
  );
}
