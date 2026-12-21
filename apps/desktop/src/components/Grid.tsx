// Draws rows, and lets one move through them, choose and change them. Only what
// can be seen is created, in both directions.

import { ArrowDown, ArrowUp, ArrowUpDown, ArrowUpRight, Key } from "../icons";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Cell } from "../bindings/Cell";
import { editor } from "../editor/documents";
import { boundsOf, choicesOf, columnsBetween, edgesOf, moved, NARROWEST, type Selection, shownText, stepped, widthFor } from "../grid";
import { isMac } from "../host/platform";
import { useT } from "../i18n";
import { combination } from "../keys";
import {
  cellAt, changeEditing, changeSheet, chosenCells, clearCells, cloneRows, columnOf, commitEditing, copyText, insertRow, openRelated, paste, pickRelated, readAgain, redo, relatedTo, removeRows, restore, setNull, type Sheet, showValue, sortByColumn,
  startEditing, stopEditing, submit, undo, useSheets, write,
} from "../sheets";
import { report } from "../state";
import { gridMenu } from "./gridMenu";

const ROW = 26;
const LOW = 28;
/** With what the columns are for below their names. */
const TALL = 42;

/** Where each grid was scrolled to, for when one comes back to it. */
const places = new Map<string, { left: number; top: number }>();

/** What is the same for all cells of a column. */
interface Look {
  isNumber: boolean;
  isForeign: boolean;
  /** What a new row has here if nobody writes anything. */
  hint: string;
}

interface RowProps {
  index: number;
  number: number;
  cells: readonly Cell[] | undefined;
  values: ReadonlyMap<number, string | null> | undefined;
  state: "" | "added" | "deleted" | "changed";
  first: number;
  last: number;
  edges: readonly number[];
  looks: readonly Look[];
  /** The chosen columns, or -1. */
  left: number;
  right: number;
  /** Where one is in this row, or -1. */
  head: number;
  margin: number;
}

const GridRow = memo(function GridRow({ index, number, cells, values, state, first, last, edges, looks, left, right, head, margin }: RowProps) {
  const t = useT();
  const shown = [];
  for (let i = first; i < last; i++) {
    const look = looks[i];
    const isChanged = values?.has(i) === true;
    const cell = isChanged ? values.get(i) : cells?.[i];
    const isOther = cell === undefined;
    const kind = isOther ? "unset" : cell === null ? "nothing" : typeof cell === "object" && "error" in cell ? "bad" : typeof cell === "object" && "hex" in cell ? "binary" : "";
    const isChosen = i >= left && i <= right;
    shown.push(
      <div
        key={i} role="gridcell" data-column={i} aria-selected={isChosen}
        className={`grid-cell ${kind} ${look?.isNumber ? "number" : ""} ${isChanged && state !== "added" ? "changed" : ""} ${isChosen ? "chosen" : ""} ${i === head ? "head" : ""}`}
        style={{ left: margin + (edges[i] ?? 0), width: (edges[i + 1] ?? 0) - (edges[i] ?? 0) }}
      >
        <span>{isOther ? look?.hint : shownText(cell ?? null)}</span>
        {look?.isForeign && cell !== null && !isOther && <button type="button" className="grid-go" tabIndex={-1} title={t("grid.goTo")} aria-label={t("grid.goTo")}><ArrowUpRight /></button>}
      </div>,
    );
  }
  return (
    <div role="row" aria-rowindex={number} className={`grid-row ${state} ${index % 2 ? "odd" : ""}`} style={{ transform: `translateY(${index * ROW}px)`, height: ROW }}>
      <div className={`grid-number ${left >= 0 ? "chosen" : ""}`} role="rowheader" style={{ width: margin }}>{state === "added" ? "+" : number}</div>
      {shown}
    </div>
  );
});

export function Grid({ id, autoFocus }: { id: string; autoFocus?: boolean }) {
  const sheet = useSheets((all) => all[id]);
  return sheet ? <Rows key={id} sheet={sheet} autoFocus={autoFocus} /> : null;
}

function Rows({ sheet, autoFocus }: { sheet: Sheet; autoFocus?: boolean }) {
  const t = useT();
  const { id, fields, comments, rows, order, changes, selection, editing, widths, offset, detail } = sheet;
  const box = useRef<HTMLDivElement>(null);
  // All keys go into this field, also those of an input method. It lies over
  // the cell one is in, and can only be seen while one types.
  const field = useRef<HTMLInputElement>(null);
  const [view, setView] = useState({ left: 0, top: 0, width: 900, height: 600, ...places.get(id) });
  const [hasFocus, setHasFocus] = useState(false);
  const byMouse = useRef(false);
  const [choice, setChoice] = useState(-1);

  const size = { rows: order.length, columns: fields.length };
  const edges = useMemo(() => edgesOf(widths), [widths]);
  const height = comments.some(Boolean) ? TALL : LOW;
  const margin = Math.max(44, String(offset + order.length).length * 8 + 22);
  const { head } = selection;
  const bounds = boundsOf(selection);
  const hasSeveral = bounds.top !== bounds.bottom || bounds.left !== bounds.right;

  const looks = useMemo(() => fields.map((found, i): Look => {
    const column = columnOf(sheet, i);
    const hint = !column ? "" : column.counts ? t("grid.auto") : column.default ?? (column.nullable ? "NULL" : t("grid.needed"));
    return { isNumber: found.sense === "number", isForeign: detail?.keys.foreign.some((link) => link.columns.includes(found.name)) === true && column !== undefined, hint };
  }), [fields, detail, t]);

  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const before = places.get(id);
    if (before) element.scrollTo(before);
    // A new picture is only needed every few rows.
    const step = (value: number, by: number) => Math.floor(value / by) * by;
    const measure = () => {
      places.set(id, { left: element.scrollLeft, top: element.scrollTop });
      const next = { left: step(element.scrollLeft, 40), top: step(element.scrollTop, ROW * 2), width: element.clientWidth, height: element.clientHeight };
      setView((now) => (now.left === next.left && now.top === next.top && now.width === next.width && now.height === next.height ? now : next));
    };
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    element.addEventListener("scroll", measure, { passive: true });
    measure();
    return () => {
      observer.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, [id]);

  const focus = () => field.current?.focus({ preventScroll: true });
  useEffect(() => {
    if (autoFocus) focus();
  }, [autoFocus]);

  // Something chosen makes the system offer to copy, and typing replaces it.
  useLayoutEffect(() => {
    if (!editing && document.activeElement === field.current) field.current?.select();
  });
  useLayoutEffect(() => {
    if (editing && !editing.isTyped) field.current?.select();
  }, [editing !== null]);

  const reveal = (row: number, column: number) => {
    const element = box.current;
    if (!element) return;
    const [top, left, right] = [row * ROW, edges[column] ?? 0, edges[column + 1] ?? 0];
    const [room, across] = [element.clientHeight - height, element.clientWidth - margin];
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + ROW > element.scrollTop + room) element.scrollTop = top + ROW - room;
    if (left < element.scrollLeft || right - left > across) element.scrollLeft = left;
    else if (right > element.scrollLeft + across) element.scrollLeft = right - across;
  };
  useLayoutEffect(() => {
    if (!byMouse.current) reveal(head.row, head.column);
    byMouse.current = false;
  }, [head.row, head.column, order.length]);

  const select = (next: Selection) => changeSheet(id, { selection: next });

  // ---- the mouse ----

  /** The cell at a place on the screen, or the nearest one. */
  const spotAt = (x: number, y: number) => {
    const element = box.current;
    if (!element) return { row: 0, column: 0 };
    const frame = element.getBoundingClientRect();
    const across = x - frame.left + element.scrollLeft - margin;
    const row = Math.floor((y - frame.top + element.scrollTop - height) / ROW);
    const column = edges.findIndex((edge, i) => i > 0 && edge > across) - 1;
    return { row: Math.max(0, Math.min(size.rows - 1, row)), column: column < 0 ? (across < 0 ? 0 : size.columns - 1) : column };
  };

  const pointerDown = (e: React.PointerEvent) => {
    const target = e.target as Element;
    if (e.button !== 0 || target === field.current || size.columns === 0 || target.closest(".grid-choices")) return;
    const element = box.current;
    if (!element || target === element) return;
    e.preventDefault();
    commitEditing(id);
    focus();
    byMouse.current = true;
    const spot = spotAt(e.clientX, e.clientY);
    const isHead = target.closest(".grid-head") !== null;
    const isNumber = target.closest(".grid-number") !== null;
    if (target.closest(".grid-corner")) return select({ anchor: { row: size.rows - 1, column: size.columns - 1 }, head: { row: 0, column: 0 } });
    if (!isHead && !isNumber && (target.closest(".grid-go") || (isMac ? e.metaKey : e.ctrlKey))) {
      const [related] = relatedTo({ ...sheet, selection: { anchor: spot, head: spot } }, spot.column);
      if (related) return void openRelated(id, related).catch(report);
    }
    // Whole rows or columns are chosen from their far end, so that one is at their start.
    const from = e.shiftKey ? (isHead || isNumber ? { row: isHead ? 0 : head.row, column: isNumber ? 0 : head.column } : selection.anchor) : spot;
    const choose = (to: { row: number; column: number }) => {
      byMouse.current = true;
      if (isHead) select({ anchor: { row: size.rows - 1, column: to.column }, head: { row: 0, column: from.column } });
      else if (isNumber) select({ anchor: { row: to.row, column: size.columns - 1 }, head: { row: from.row, column: 0 } });
      else select({ anchor: from, head: to });
    };
    choose(spot);
    // Further rows come into view as long as the mouse is outside.
    let [x, y] = [e.clientX, e.clientY];
    let frame = 0;
    const follow = () => {
      const { left, right, top, bottom } = element.getBoundingClientRect();
      const beyond = (at: number, low: number, high: number) => (at < low ? at - low : at > high ? at - high : 0);
      const [dx, dy] = [beyond(x, left + margin, right), beyond(y, top + height, bottom)];
      if (!isNumber) element.scrollLeft += dx / 3;
      if (!isHead) element.scrollTop += dy / 3;
      choose(spotAt(x, y));
      frame = dx || dy ? requestAnimationFrame(follow) : 0;
    };
    const move = (m: PointerEvent) => {
      [x, y] = [m.clientX, m.clientY];
      if (!frame) follow();
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", stop);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", stop);
  };

  const contextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    if (size.columns === 0 || (e.target as Element).closest(".grid-input.typing")) return;
    const spot = spotAt(e.clientX, e.clientY);
    const isHead = (e.target as Element).closest(".grid-head") !== null;
    const isInside = spot.column >= bounds.left && spot.column <= bounds.right && (isHead || (spot.row >= bounds.top && spot.row <= bounds.bottom));
    byMouse.current = true;
    focus();
    if (!isInside) select(isHead ? { anchor: { row: size.rows - 1, column: spot.column }, head: { row: 0, column: spot.column } } : { anchor: spot, head: spot });
    gridMenu(id, e.clientX, e.clientY);
  };

  // ---- the keys ----

  const column = columnOf(sheet, head.column);
  const sense = fields[head.column]?.sense ?? "text";
  const options = useMemo(() => {
    if (!editing || !column) return [];
    const all = choicesOf(column.typeName, sense);
    if (all.length === 0) return [];
    const typed = editing.text !== editing.before || editing.isTyped ? editing.text.toLowerCase() : "";
    const fitting = all.filter((value) => value.toLowerCase().startsWith(typed));
    return column.nullable && !typed ? [...fitting, null] : fitting;
  }, [editing, column, sense]);
  useEffect(() => setChoice(editing && !editing.isTyped ? options.indexOf(editing.before) : options.length > 0 ? 0 : -1), [editing !== null, options.length]);

  const take = (value: string | null) => {
    stopEditing(id);
    write(id, [{ row: head.row, column: head.column, value }]);
  };
  /** Takes over what was typed, or the chosen one of the values that fit. */
  const accept = () => {
    const chosen = options[choice];
    if (chosen === undefined) commitEditing(id);
    else take(chosen);
  };

  const typing = (e: React.KeyboardEvent, keys: string) => {
    const go = (rowsDown: number) => {
      accept();
      select(moved(selection, rowsDown, 0, size, false));
    };
    if (keys === "Enter" || keys === "NumpadEnter") go(1);
    else if (keys === "Shift+Enter") go(-1);
    else if (keys === "Tab" || keys === "Shift+Tab") {
      accept();
      select(stepped(selection, keys === "Tab" ? 1 : -1, size));
    } else if (keys === "Escape") stopEditing(id);
    else if (keys === "ArrowDown" || keys === "ArrowUp") {
      const by = keys === "ArrowDown" ? 1 : -1;
      if (options.length > 0) setChoice((choice + by + options.length) % options.length);
      else go(by);
    } else if (keys === "Mod+Enter") {
      accept();
      void submit(id).catch(report);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const keyDown = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    const keys = combination(e.nativeEvent);
    if (editing) return typing(e, keys);
    const page = Math.max(1, Math.floor(((box.current?.clientHeight ?? 0) - height) / ROW) - 1);
    const go = (down: number, right: number) => () => select(moved(selection, down, right, size, e.shiftKey));
    const far = 1e9;
    const here = field.current?.getBoundingClientRect();
    const moves: Record<string, () => void> = {
      ArrowDown: go(1, 0), ArrowUp: go(-1, 0), ArrowRight: go(0, 1), ArrowLeft: go(0, -1),
      "Mod+ArrowDown": go(far, 0), "Mod+ArrowUp": go(-far, 0), "Mod+ArrowRight": go(0, far), "Mod+ArrowLeft": go(0, -far),
      PageDown: go(page, 0), PageUp: go(-page, 0), Home: go(0, -far), End: go(0, far), "Mod+Home": go(-far, -far), "Mod+End": go(far, far),
    };
    const others: Record<string, () => unknown> = {
      Tab: () => select(stepped(selection, 1, size)), "Shift+Tab": () => select(stepped(selection, -1, size)),
      Enter: () => startEditing(id), NumpadEnter: () => startEditing(id), F2: () => startEditing(id), "Shift+Enter": () => showValue(id),
      // From a result, one goes back to its statement.
      Escape: () => (hasSeveral || sheet.isTable ? select({ anchor: head, head }) : editor()?.focus()),
      Backspace: () => clearCells(id), Delete: () => clearCells(id),
      "Mod+A": () => select({ anchor: { row: size.rows - 1, column: size.columns - 1 }, head: { row: 0, column: 0 } }),
      "Mod+Z": () => undo(id), "Mod+Shift+Z": () => redo(id),
      "Mod+D": () => cloneRows(id), "Mod+Enter": () => submit(id), "Mod+Alt+N": () => setNull(id), "Mod+Alt+Z": () => restore(id),
      "Mod+B": () => pickRelated(id, here?.left ?? 0, here?.bottom ?? 0), F4: () => pickRelated(id, here?.left ?? 0, here?.bottom ?? 0),
      "Mod+F": () => document.querySelector<HTMLElement>(".grid-filter .cm-content, .grid-filter input")?.focus(),
      ...(isMac
        ? { "Mod+N": () => insertRow(id), "Mod+Backspace": () => removeRows(id), "Mod+R": () => readAgain(id) }
        : { "Alt+Insert": () => insertRow(id), "Mod+Y": () => removeRows(id), "Mod+F5": () => readAgain(id) }),
    };
    const act = moves[keys.replace("Shift+", "")] ?? others[keys];
    if (!act) return;
    e.preventDefault();
    e.stopPropagation();
    byMouse.current = keys === "Mod+A";
    void Promise.resolve(act()).catch(report);
  };

  const type = (text: string) => {
    if (editing) return changeEditing(id, text);
    startEditing(id, text.replace(/^ /, ""));
    // If nothing can be changed here, the next letter is for the same cell.
    requestAnimationFrame(() => {
      if (!useSheets.getState()[id]?.editing) field.current?.select();
    });
  };

  // ---- the picture ----

  const from = Math.max(0, view.top / ROW - 2);
  const to = Math.min(order.length, Math.ceil((view.top + view.height) / ROW) + 4);
  const [first, last] = columnsBetween(edges, view.left, view.left + view.width + 40);
  const visible = [];
  for (let i = from; i < to; i++) {
    const row = order[i];
    if (row === undefined) continue;
    const isIn = i >= bounds.top && i <= bounds.bottom;
    const values = changes.cells.get(row);
    visible.push(
      <GridRow
        key={row} index={i} number={offset + (row >= 0 && !sheet.isTable ? row : i) + 1} cells={rows[row]} values={values} state={row < 0 ? "added" : changes.deleted.has(row) ? "deleted" : values ? "changed" : ""}
        first={first} last={last} edges={edges} looks={looks} left={isIn ? bounds.left : -1} right={isIn ? bounds.right : -2} head={i === head.row ? head.column : -1} margin={margin}
      />,
    );
  }
  const total = edges.at(-1) ?? 0;
  const spot = { left: margin + (edges[head.column] ?? 0), top: height + head.row * ROW, width: (edges[head.column + 1] ?? 0) - (edges[head.column] ?? 0) };
  const isLow = spot.top + ROW + options.length * 24 + 12 > view.top + view.height && head.row * ROW - view.top > options.length * 24;

  return (
    <div className={`grid ${hasFocus ? "focused" : ""} ${sheet.isReading || sheet.isSending ? "busy" : ""}`}>
      <div
        ref={box} className="grid-box" role="grid" aria-rowcount={order.length} aria-colcount={fields.length} onPointerDown={pointerDown} onContextMenu={contextMenu}
        onDoubleClick={(e) => (e.target as Element).closest(".grid-cell") && !(e.target as Element).closest(".grid-go") && startEditing(id)}
      >
        <div className="grid-size" style={{ width: margin + total, height: height + order.length * ROW }}>
          <div className="grid-head" role="row" style={{ height, width: margin + total }}>
            <div className="grid-corner" style={{ width: margin }} />
            {fields.slice(first, last).map((_, i) => <Head key={first + i} sheet={sheet} index={first + i} left={margin + (edges[first + i] ?? 0)} isChosen={first + i >= bounds.left && first + i <= bounds.right} />)}
          </div>
          <div className="grid-rows" style={{ top: height }}>{visible}</div>
          {fields.length > 0 && (
            <input
              ref={field} className={`grid-input ${editing ? "typing" : ""} ${sense === "number" ? "number" : ""}`} style={{ ...spot, height: ROW }} value={editing ? editing.text : " "} spellCheck={false} autoComplete="off"
              aria-label={fields[head.column]?.label} onKeyDown={keyDown} onChange={(e) => type(e.target.value)}
              onFocus={() => setHasFocus(true)}
              onBlur={() => {
                setHasFocus(false);
                commitEditing(id);
              }}
              onCopy={(e) => {
                if (editing) return;
                e.preventDefault();
                if (order.length > 0) e.clipboardData.setData("text/plain", copyText(id));
              }}
              onCut={(e) => {
                if (editing) return;
                e.preventDefault();
                if (order.length > 0) e.clipboardData.setData("text/plain", copyText(id));
                clearCells(id);
              }}
              onPaste={(e) => {
                if (editing) return;
                e.preventDefault();
                paste(id, e.clipboardData.getData("text/plain"));
              }}
            />
          )}
          {editing && options.length > 0 && (
            <ul className="grid-choices" role="listbox" style={{ left: spot.left, minWidth: spot.width, ...(isLow ? { bottom: order.length * ROW - head.row * ROW + 2 } : { top: spot.top + ROW + 2 }) }}>
              {options.map((value, i) => (
                <li
                  key={value ?? "\0"} role="option" aria-selected={i === choice} className={`${i === choice ? "chosen" : ""} ${value === null ? "nothing" : ""}`}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    take(value);
                  }}
                >
                  {value ?? "NULL"}
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
      {order.length === 0 && fields.length > 0 && !sheet.isReading && <p className="grid-empty">{t(sheet.filter ? "grid.noMatch" : "grid.noRows")}</p>}
    </div>
  );
}

function Head({ sheet, index, left, isChosen }: { sheet: Sheet; index: number; left: number; isChosen: boolean }) {
  const t = useT();
  const { id, fields, comments, widths, sort } = sheet;
  const field = fields[index];
  const column = columnOf(sheet, index);
  const at = sort.findIndex((s) => s.column === index);
  const sorted = sort[at];
  const Arrow = !sorted ? ArrowUpDown : sorted.descending ? ArrowDown : ArrowUp;
  const resize = (e: React.PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const [origin, width] = [e.clientX, widths[index] ?? 100];
    const move = (m: PointerEvent) => changeSheet(id, (s) => ({ isSized: true, widths: s.widths.map((w, i) => (i === index ? Math.max(NARROWEST - 12, width + m.clientX - origin) : w)) }));
    const stop = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", stop);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", stop);
  };
  const fit = () => changeSheet(id, (s) => ({ isSized: true, widths: s.widths.map((w, i) => (i === index ? widthFor(field?.label ?? "", comments[i] ?? "", s.rows.slice(0, 500).map((row) => row[i] ?? null), 900) : w)) }));
  const type = column?.typeName ?? field?.typeName ?? "";
  return (
    <div className={`grid-name ${isChosen ? "chosen" : ""} ${sorted ? "sorted" : ""}`} role="columnheader" aria-sort={!sorted ? "none" : sorted.descending ? "descending" : "ascending"} data-column={index} style={{ left, width: widths[index] }}
      title={[`${field?.label} ${type}${column && !column.nullable ? " NOT NULL" : ""}`, comments[index]].filter(Boolean).join("\n")}>
      <span className="grid-label">{column?.key && <Key className="tone-yellow" size={12} />}<b>{field?.label}</b></span>
      {comments[index] && <small>{comments[index]}</small>}
      <button type="button" className="grid-sort" tabIndex={-1} title={t("grid.sort")} aria-label={t("grid.sort")} onPointerDown={(e) => e.stopPropagation()} onClick={(e) => sortByColumn(id, index, e.altKey || e.shiftKey)}>
        <Arrow size={12} />{sorted && sort.length > 1 && <i>{at + 1}</i>}
      </button>
      <i className="grid-edge" onPointerDown={resize} onDoubleClick={fit} />
    </div>
  );
}

/** Whether the cells one has chosen hold anything that can be emptied. */
export const hasValues = (sheet: Sheet) => chosenCells(sheet).some(({ row, column }) => cellAt(sheet, row, column) !== null);
