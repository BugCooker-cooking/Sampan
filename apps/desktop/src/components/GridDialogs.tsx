// Dialogs for rows: a value with room for long ones, and a file for all of them.

import { Copy, OpenFolder, Spinner, TriangleAlert } from "../icons";
import { useEffect, useMemo, useState } from "react";
import type { Cell } from "../bindings/Cell";
import type { ExportFormat } from "../bindings/ExportFormat";
import { useDatabase } from "../database";
import { closeDialog } from "../editor/documents";
import { call, HostFailure, inDesktopApp } from "../host/api";
import { baseName, extensionOf, folderOf, joinPath, pickNewFile } from "../host/platform";
import { explain, useT } from "../i18n";
import { compactJson, holdsJson, prettyJson } from "../json";
import { columnOf, isCancelled, sheetOf, useExported, useSheets, wholeOf, wholeValue, whyNot, write } from "../sheets";
import { projectId, report, toast } from "../state";
import { CodeView } from "./CodeView";
import { counted } from "./GridTools";
import { Modal, Segments } from "./Modal";

/** So many bytes are shown of one that is no text. */
const MOST_BYTES = 16_384;

const signatures: readonly (readonly [string, string])[] = [["89504e47", "png"], ["ffd8ff", "jpeg"], ["47494638", "gif"], ["52494646", "webp"]];

const bytesOf = (hex: string) => (hex.match(/../g) ?? []).map((pair) => parseInt(pair, 16));

/** An address with the picture in it, if the bytes are one. */
function pictureOf({ hex, size }: { hex: string; size: number }): string | null {
  const type = signatures.find(([start]) => hex.toLowerCase().startsWith(start))?.[1];
  if (!type || hex.length < size * 2) return null;
  const bytes = bytesOf(hex);
  let text = "";
  for (let i = 0; i < bytes.length; i += 4096) text += String.fromCharCode(...bytes.slice(i, i + 4096));
  return `data:image/${type};base64,${btoa(text)}`;
}

/** Sixteen bytes in a line, with what they are as letters. */
function dump(hex: string): string {
  const bytes = bytesOf(hex.slice(0, MOST_BYTES * 2));
  const lines: string[] = [];
  for (let i = 0; i < bytes.length; i += 16) {
    const part = bytes.slice(i, i + 16);
    const codes = part.map((byte) => byte.toString(16).padStart(2, "0")).join(" ");
    lines.push(`${i.toString(16).padStart(6, "0")}  ${codes.padEnd(47)}  ${part.map((byte) => (byte > 31 && byte < 127 ? String.fromCharCode(byte) : "·")).join("")}`);
  }
  return lines.join("\n");
}

export function ValueDialog({ sheet: id, row, column }: { sheet: string; row: number; column: number }) {
  const t = useT();
  const sheet = useSheets((all) => all[id]);
  const [cell, setCell] = useState<Cell | undefined>(undefined);
  const [text, setText] = useState<string | null>(null);
  const [before, setBefore] = useState<string | null>(null);
  const [name, setName] = useState("value.txt");
  const field = sheet?.fields[column];
  useEffect(() => {
    void wholeValue(id, row, column).then((value) => {
      const whole = value === null ? null : typeof value === "string" ? value : "text" in value ? value.text : null;
      const isJson = whole !== null && (field?.sense === "json" || holdsJson(whole));
      // A column for JSON does not care how it is written.
      const shown = field?.sense === "json" && whole !== null ? (prettyJson(whole) ?? whole) : whole;
      setName(isJson ? "value.json" : whole?.trimStart().startsWith("<") ? "value.xml" : "value.txt");
      setBefore(shown);
      setText(shown);
      setCell(value);
    }, (e: unknown) => {
      report(e);
      closeDialog();
    });
  }, []);
  if (!sheet || !field) return null;
  const info = columnOf(sheet, column);
  const isBinary = cell !== null && typeof cell === "object" && "hex" in cell;
  const isCut = cell !== null && typeof cell === "object" && "text" in cell;
  const target = sheet.order[row];
  const why = whyNot(sheet, column);
  const canWrite = !why && !isCut && !isBinary && cell !== undefined && target !== undefined && !sheet.changes.deleted.has(target);
  const picture = isBinary ? pictureOf(cell) : null;
  const shownBytes = isBinary ? Math.min(cell.hex.length / 2, MOST_BYTES) : 0;
  const accept = () => {
    closeDialog();
    if (canWrite && text !== before) write(id, [{ row, column, value: text }]);
  };
  const reshape = (shape: (text: string) => string | null) => () => {
    const next = text === null ? null : shape(text);
    if (next === null) toast(t("grid.noJson"));
    else setText(next);
  };
  const size = isBinary ? t("grid.bytes", { count: counted(cell.size) }) : text === null ? "" : t("grid.characters", { count: counted(isCut && typeof cell === "object" && cell && "text" in cell && cell.length !== null ? Number(cell.length) : text.length) });
  return (
    <div
      className="contents"
      onKeyDown={(e) => {
        if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey)) return;
        e.preventDefault();
        e.stopPropagation();
        accept();
      }}
    >
      <Modal
        title={info?.comment ? `${field.label}  ${info.comment}` : field.label} wide="extra"
        footer={
          <>
            <span className="value-size">{size}</span>
            {name === "value.json" && text !== null && canWrite && <button type="button" className="button" onClick={reshape((s) => prettyJson(s))}>{t("grid.pretty")}</button>}
            {name === "value.json" && text !== null && canWrite && <button type="button" className="button" onClick={reshape(compactJson)}>{t("grid.compact")}</button>}
            {canWrite && info?.nullable !== false && <button type="button" className="button" disabled={text === null} onClick={() => setText(null)}>{t("grid.setNull")}</button>}
            {text !== null && <button type="button" className="button" onClick={() => void navigator.clipboard.writeText(text)}><Copy /> {t("text.copy")}</button>}
            {canWrite
              ? <><button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button><button type="button" className="button primary" onClick={accept}>{t("prompt.ok")}</button></>
              : <button key={cell === undefined ? "soon" : "now"} type="button" className="button primary" autoFocus={cell !== undefined} onClick={closeDialog}>{t("settings.close")}</button>}
          </>
        }
      >
        {isCut && <p className="reason"><TriangleAlert /> {t("grid.valueCut", { count: counted(text?.length ?? 0) })}</p>}
        {isBinary && !picture && cell.size > shownBytes && <p className="reason"><TriangleAlert /> {t("grid.bytesCut", { count: counted(shownBytes) })}</p>}
        {cell !== null && typeof cell === "object" && "error" in cell && <p className="reason bad"><TriangleAlert /> {cell.error}</p>}
        {cell === undefined ? <div className="value-text middle"><Spinner className="spin" size={18} /></div>
        : isBinary ? (picture ? <div className="value-text value-picture"><img src={picture} alt={field.label} /></div> : <pre className="value-text whole-text mono">{dump(cell.hex)}</pre>)
        : text === null ? <button type="button" className="value-text value-null" autoFocus={canWrite} disabled={!canWrite} onClick={() => setText("")}>NULL{canWrite && <small>{t("grid.writeHere")}</small>}</button>
        : <CodeView text={text} name={name} className="value-text" wrap autoFocus onChange={canWrite ? setText : undefined} />}
      </Modal>
    </div>
  );
}

const formats: readonly (readonly [ExportFormat, string, string])[] = [
  ["csv", "CSV", "csv"], ["xlsx", "Excel", "xlsx"], ["json", "JSON", "json"], ["insert", "SQL", "sql"], ["markdown", "Markdown", "md"], ["tsv", "TSV", "tsv"],
];
const extensionFor = (format: ExportFormat) => formats.find(([id]) => id === format)?.[2] ?? "txt";
const LAST_FORMAT = "grid.export";
const LAST_FOLDER = "grid.exportFolder";

/** What may stand in the name of a file on every system. */
const fileNameFor = (title: string) => title.replace(/[\\/:*?"<>|\s]+/g, "_").slice(0, 80) || "result";

export function ExportDialog({ sheet: id }: { sheet: string }) {
  const t = useT();
  const sheet = useMemo(() => sheetOf(id), [id]);
  const downloads = useDatabase((s) => s.list?.downloads ?? "");
  const written = useExported();
  const [format, setFormat] = useState<ExportFormat>(() => formats.find(([f]) => f === localStorage.getItem(LAST_FORMAT))?.[0] ?? "csv");
  const [withNames, setWithNames] = useState(true);
  const [target, setTarget] = useState(sheet?.place?.name ?? "");
  const [path, setPath] = useState(() => joinPath(localStorage.getItem(LAST_FOLDER) || downloads, `${fileNameFor(sheet?.place?.name ?? "result")}.${extensionFor(format)}`));
  const [replaces, setReplaces] = useState(false);
  const [exists, setExists] = useState(false);
  const [task, setTask] = useState<number | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  if (!sheet) return null;
  const changePath = (next: string, isChosen = false) => {
    setPath(next);
    setExists(false);
    // The system has asked already.
    setReplaces(isChosen);
    setTrouble(null);
  };
  const choose = (next: ExportFormat) => {
    setFormat(next);
    localStorage.setItem(LAST_FORMAT, next);
    const end = `.${extensionFor(format)}`;
    if (path.endsWith(end)) changePath(path.slice(0, -end.length) + `.${extensionFor(next)}`);
  };
  const browse = async () => {
    const picked = await pickNewFile(t("grid.export"), path, extensionFor(format));
    if (picked) changePath(extensionOf(picked) ? picked : `${picked}.${extensionFor(format)}`, true);
  };
  const cancel = (task: number) => void call("database.cancelExport", { project: projectId(), source: sheet.source, console: sheet.console, task }).catch(report);
  const go = async () => {
    const number = Math.floor(Math.random() * 2 ** 31);
    setTask(number);
    setTrouble(null);
    try {
      const done = await call("database.export", {
        project: projectId(), task: number, rows: wholeOf(sheet), sql: sheet.isTable ? "" : sheet.sql, console: sheet.console, format, withNames,
        target: target.trim() || "table_name", path, overwrite: replaces || exists,
      });
      localStorage.setItem(LAST_FOLDER, folderOf(done.path));
      closeDialog();
      toast(t("grid.exported", { count: done.rows, file: baseName(done.path) }) + (done.isCut ? t("grid.exportCut") : ""), false, { label: t("tree.copyPath"), run: () => void navigator.clipboard.writeText(done.path) });
    } catch (e) {
      if (e instanceof HostFailure && e.code === "exists") setExists(true);
      else if (!isCancelled(e)) setTrouble(explain(e));
    } finally {
      setTask(null);
    }
  };
  const isBusy = task !== null;
  const changes = sheet.changes.cells.size + sheet.changes.deleted.size;
  const isLocal = !sheet.isTable && (sheet.filter !== "" || sheet.sort.length > 0);
  const canGo = !isBusy && baseName(path).trim() !== "" && (format !== "insert" || target.trim() !== "");
  return (
    <Modal
      title={t("grid.exportTitle", { name: sheet.place?.name ?? t("grid.thisResult") })} wide onClose={() => !isBusy && closeDialog()}
      footer={
        <>
          {isBusy && <span className="value-size"><Spinner className="spin" /> {t("grid.written", { count: counted(written.task === task ? written.rows : 0) })}</span>}
          <button type="button" className="button" onClick={() => (task !== null ? cancel(task) : closeDialog())}>{t(isBusy ? "sql.stop" : "prompt.cancel")}</button>
          <button type="button" className={`button ${exists ? "danger" : "primary"}`} disabled={!canGo} onClick={() => void go()}>{t(exists ? "grid.replace" : "grid.export")}</button>
        </>
      }
    >
      <div className="db-form">
        <div className="form-row"><span>{t("grid.format")}</span><Segments label={t("grid.format")} value={format} choices={formats.map(([f, name]) => [f, name] as const)} onChange={choose} /></div>
        {(format === "csv" || format === "tsv" || format === "xlsx") && (
          <div className="form-row"><span /><label className="check"><input type="checkbox" checked={withNames} onChange={(e) => setWithNames(e.target.checked)} /> {t("grid.withNames")}</label></div>
        )}
        {format === "insert" && <div className="form-row"><span>{t("grid.targetTable")}</span><input className="text" value={target} spellCheck={false} onChange={(e) => setTarget(e.target.value)} /></div>}
        <div className="form-row">
          <span>{t("grid.saveTo")}</span>
          <div className="db-field">
            <input className="text" value={path} spellCheck={false} onChange={(e) => changePath(e.target.value)} />
            {inDesktopApp && <button type="button" className="button" onClick={() => void browse().catch(report)}><OpenFolder /> {t("grid.browse")}</button>}
          </div>
        </div>
        {changes > 0 && <p className="reason"><TriangleAlert /> {t("grid.exportUnsent")}</p>}
        {isLocal && <p className="reason"><TriangleAlert /> {t("grid.exportAll")}</p>}
        {exists && <p className="reason"><TriangleAlert /> {t("grid.exists", { name: baseName(path) })}</p>}
        {trouble && <p className="reason bad"><TriangleAlert /> {trouble}</p>}
      </div>
    </Modal>
  );
}
