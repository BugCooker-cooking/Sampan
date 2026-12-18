import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArrowRight, ChevronRight, CircleHelp, LoaderCircle, TriangleAlert } from "lucide-react";
import type { Conflict } from "../bindings/Conflict";
import type { ExtraKind } from "../bindings/ExtraKind";
import type { RenamePlan } from "../bindings/RenamePlan";
import type { RenameStart } from "../bindings/RenameStart";
import type { TextMatch } from "../bindings/TextMatch";
import { closeDialog } from "../editor/documents";
import { call } from "../host/api";
import { baseName } from "../host/platform";
import { useT } from "../i18n";
import { applyRename } from "../refactoring";
import { projectId, report } from "../state";
import { FileIcon, Rows } from "./common";

const DELAY = 90;
const SHOWN_CONFLICTS = 4;

type Row = { file: string; count: number } | { match: TextMatch; unsure: boolean };

const inFiles = (matches: TextMatch[], unsure: boolean): Row[] => {
  const groups = new Map<string, TextMatch[]>();
  for (const match of matches) {
    const group = groups.get(match.path);
    if (group) group.push(match);
    else groups.set(match.path, [match]);
  }
  return [...groups].flatMap(([file, found]) => [{ file, count: found.length }, ...found.map((match) => ({ match, unsure }))]);
};

/** Asks for another name next to the old one, and shows at once what it leads to. */
export function Rename({ start, x, y }: { start: RenameStart; x: number; y: number }) {
  const t = useT();
  const [name, setName] = useState(start.name);
  const [extras, setExtras] = useState<ExtraKind[]>(() => start.extras.filter((extra) => extra.on).map((extra) => extra.kind));
  /** The plan, and what it was made for. */
  const [found, setFound] = useState<{ plan: RenamePlan; key: string } | null>(null);
  const [preview, setPreview] = useState(false);
  const [busy, setBusy] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const key = `${name}/${extras.join()}`;
  const newest = useRef(key);
  newest.current = key;

  const plan = async () => {
    const result = await call("rename.plan", { project: projectId(), id: start.id, name, extras });
    if (newest.current === key) setFound({ plan: result, key });
    return result;
  };
  useEffect(() => {
    const timer = setTimeout(() => void plan().catch(report), found ? DELAY : 0);
    return () => clearTimeout(timer);
  }, [key]);

  useEffect(() => {
    input.current?.select();
    const close = (e: MouseEvent) => void (box.current?.contains(e.target as Node) || closeDialog());
    window.addEventListener("mousedown", close, true);
    return () => window.removeEventListener("mousedown", close, true);
  }, []);

  // Below the name, or above it if there is no room.
  const [at, setAt] = useState({ left: x, top: y + 6 });
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const place = () => {
      const { width, height } = element.getBoundingClientRect();
      const isLow = y + 6 + height > innerHeight - 8;
      setAt({ left: Math.max(8, Math.min(x - 14, innerWidth - width - 8)), top: isLow ? Math.max(8, Math.min(y - height - 26, innerHeight - height - 8)) : y + 6 });
    };
    const observer = new ResizeObserver(place);
    observer.observe(element);
    place();
    return () => observer.disconnect();
  }, [x, y]);

  const isCurrent = found?.key === key;
  const now = found?.plan;
  const isNew = name !== start.name;
  const conflicts = isCurrent && isNew ? (now?.conflicts ?? []) : [];
  const isWrong = isNew && isCurrent && !now?.valid;

  const go = async (evenSo: boolean) => {
    if (!isNew) return closeDialog();
    if (busy) return;
    setBusy(true);
    try {
      // Someone who types fast can be ahead of the last answer.
      const result = isCurrent && now ? now : await plan();
      if (!result.valid || (result.conflicts.length > 0 && !evenSo)) return;
      await applyRename(start, name, extras, result.matches.length);
      closeDialog();
    } catch (e) {
      closeDialog();
      report(e);
    } finally {
      setBusy(false);
    }
  };
  const keyDown = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Escape") closeDialog();
    else if (e.key === "Enter" && !(e.target instanceof HTMLButtonElement)) void go(false);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const toggle = (kind: ExtraKind) => setExtras((all) => (all.includes(kind) ? all.filter((other) => other !== kind) : [...all, kind]));

  const rows = useMemo(() => (now ? [...inFiles(now.matches, false), ...inFiles(now.unsure, true)] : []), [now]);
  const label = (conflict: Conflict) => t(`rename.${conflict.kind}`, { what: conflict.what });
  const where = ({ place }: Conflict) => place && <span className="faint"> {baseName(place.path)}:{place.span.line + 1}</span>;
  const summary = !isCurrent && !now ? "" : t("rename.count", { count: now?.matches.length ?? 0, files: now?.files ?? 0 });

  return (
    <div ref={box} className="popover rename" role="dialog" aria-label={t("rename.title")} style={at} onKeyDown={keyDown}>
      <header><b>{t("rename.title")}</b><code title={start.title}>{start.title}</code></header>
      <input ref={input} autoFocus className={`text mono ${isWrong ? "wrong" : ""}`} value={name} aria-label={t("rename.newName")} spellCheck={false} onChange={(e) => setName(e.target.value.trim())} />
      {start.suggestions.length > 0 && (
        <div className="suggestions">
          {start.suggestions.slice(0, 5).map((s) => <button key={s} type="button" onClick={() => { setName(s); input.current?.focus(); }}>{s}</button>)}
        </div>
      )}
      {isWrong && <p className="said bad">{t("rename.invalid")}</p>}
      {start.extras.length > 0 && (
        <div className="extras">
          {start.extras.map(({ kind, count }) => (
            <label key={kind}><input type="checkbox" checked={extras.includes(kind)} onChange={() => toggle(kind)} /> {t(`rename.${kind}`)} <span className="faint">{count}</span></label>
          ))}
        </div>
      )}
      {isNew && now?.moves.map(([from, to]) => (
        <p key={from} className="move"><FileIcon name={from} kind={from.endsWith(".java") ? "class" : null} /> {baseName(from)} <ArrowRight size={12} /> {baseName(to)}</p>
      ))}
      {conflicts.length > 0 && (
        <ul className="conflicts">
          {conflicts.slice(0, SHOWN_CONFLICTS).map((conflict, i) => <li key={i}><TriangleAlert size={13} /><span>{label(conflict)}{where(conflict)}</span></li>)}
          {conflicts.length > SHOWN_CONFLICTS && <li><i /><span className="faint">{t("rename.moreConflicts", { count: conflicts.length - SHOWN_CONFLICTS })}</span></li>}
        </ul>
      )}
      {isNew && (now?.unsure.length ?? 0) > 0 && <p className="unsure"><CircleHelp size={13} /> {t("rename.unsure", { count: now?.unsure.length ?? 0, name: start.name })}</p>}
      {preview && (
        <Rows
          className="preview" items={rows} height={22} style={{ height: Math.min(242, rows.length * 22 + 2) }}
          render={(row, i, style) => "file" in row ? (
            <div key={i} className="row file" style={{ ...style, paddingLeft: 8 }}><FileIcon name={row.file} kind={row.file.endsWith(".java") ? "class" : null} /><span className="name">{baseName(row.file)}</span><span className="count">{row.count}</span></div>
          ) : (
            <div key={i} className={`row match ${row.unsure ? "unsure" : ""}`} style={{ ...style, paddingLeft: 10 }}>
              <span className="line-number">{row.match.span.line + 1}</span>
              <code>{row.match.lineText.slice(0, row.match.start)}<mark>{row.match.lineText.slice(row.match.start, row.match.end)}</mark>{row.match.lineText.slice(row.match.end)}</code>
            </div>
          )}
        />
      )}
      <footer>
        <button type="button" className={`link fold ${preview ? "open" : ""}`} aria-expanded={preview} onClick={() => setPreview(!preview)}><ChevronRight size={13} /> {summary}</button>
        <span>
          {(busy || !isCurrent) && <LoaderCircle className="spin tone-plain" size={13} />}
          <button type="button" className="button" onClick={closeDialog}>{t("prompt.cancel")}</button>
          {conflicts.length > 0
            ? <button type="button" className="button danger" disabled={busy} onClick={() => void go(true)}>{t("rename.anyway")}</button>
            : <button type="button" className="button primary" disabled={busy || isWrong || !isNew} onClick={() => void go(false)}>{t("rename.go")}</button>}
        </span>
      </footer>
    </div>
  );
}
