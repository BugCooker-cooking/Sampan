// The menu of a table of rows, on a right click.

import { boundsOf } from "../grid";
import { isMac } from "../host/platform";
import { t } from "../i18n";
import {
  chosenRows, cloneRows, copyText, filterByCell, insertRow, openRelated, paste, pickCopy, pickRelated, relatedTo, removeRows, restore, setNull, sheetOf, showValue, sortSheet, startEditing,
} from "../sheets";
import { type MenuItem, report, set } from "../state";

/** The keys of the grid. They are its own, and not among the actions. */
const key = (mac: string, other: string) => (isMac ? mac : other);

export function gridMenu(id: string, x: number, y: number): void {
  const sheet = sheetOf(id);
  if (!sheet) return;
  const { selection, fields, locked, order, changes, isTable, sort } = sheet;
  const { top, bottom, left, right } = boundsOf(selection);
  const column = selection.head.column;
  const field = fields[column];
  const isOne = top === bottom && left === right;
  const hasRows = order.length > 0;
  const rows = chosenRows(sheet);
  const isChanged = rows.some((row) => row < 0 || changes.deleted.has(row) || changes.cells.has(row));
  const act = (job: () => Promise<unknown>) => () => void job().catch(report);
  const items: MenuItem[] = [];
  const add = (...more: MenuItem[]) => more.forEach((item, i) => items.push({ ...item, separated: i === 0 && items.length > 0 }));

  if (hasRows) {
    add(
      ...(isOne && !locked ? [{ label: t("grid.edit"), hint: key("⏎", "Enter"), run: () => startEditing(id) }] : []),
      ...(isOne ? [{ label: t("grid.showValue"), hint: key("⇧⏎", "Shift+Enter"), run: () => showValue(id) }] : []),
      ...(!locked ? [{ label: t("grid.setNull"), hint: key("⌥⌘N", "Ctrl+Alt+N"), run: () => setNull(id) }] : []),
    );
    add(
      { label: t("editor.copy"), hint: key("⌘C", "Ctrl+C"), run: () => void navigator.clipboard.writeText(copyText(id)) },
      // The menu goes first, and this list comes in its place.
      { label: t("grid.copyAsDots"), run: () => pickCopy(id, x, y) },
      ...(!locked ? [{ label: t("editor.paste"), hint: key("⌘V", "Ctrl+V"), run: () => void navigator.clipboard.readText().then((text) => paste(id, text)).catch(report) }] : []),
    );
  }
  if (!locked) {
    const several = { count: rows.length };
    add(
      { label: t("grid.insertRow"), hint: key("⌘N", "Alt+Insert"), run: () => insertRow(id) },
      { label: t("grid.cloneRows", several), hint: key("⌘D", "Ctrl+D"), disabled: !hasRows, run: () => cloneRows(id) },
      { label: t("grid.deleteRows", several), hint: key("⌘⌫", "Ctrl+Y"), disabled: !hasRows, run: () => removeRows(id) },
      { label: t("grid.restoreRows", several), hint: key("⌥⌘Z", "Ctrl+Alt+Z"), disabled: !isChanged, run: () => restore(id) },
    );
  }
  if (isTable && hasRows && field && isOne) {
    add({ label: t("grid.onlyThis"), run: act(() => filterByCell(id, false)) }, { label: t("grid.notThis"), run: act(() => filterByCell(id, true)) });
  }
  if (field) {
    const now = sort.find((s) => s.column === column);
    add(
      { label: t("grid.ascending"), checked: now?.descending === false, run: () => sortSheet(id, () => [{ column, descending: false }]) },
      { label: t("grid.descending"), checked: now?.descending === true, run: () => sortSheet(id, () => [{ column, descending: true }]) },
      // Only this column, if it is one of several.
      ...(sort.length > 0 ? [{ label: t("grid.unsorted"), checked: false, run: () => sortSheet(id, (all) => (now ? all.filter((s) => s.column !== column) : [])) }] : []),
    );
  }
  const [foreign] = relatedTo(sheet, column);
  const related = relatedTo(sheet);
  if (hasRows && related.length > 0) {
    add(
      ...(foreign ? [{ label: t("grid.openRelated", { name: foreign.link.table }), run: act(() => openRelated(id, foreign)) }] : []),
      { label: t("grid.relatedDots"), hint: key("⌘B", "Ctrl+B"), run: () => pickRelated(id, x, y) },
    );
  }
  add({ label: t("grid.exportDots"), disabled: fields.length === 0, run: () => set({ dialog: { kind: "export", sheet: id } }) });
  set({ dialog: { kind: "menu", x, y, items } });
}
