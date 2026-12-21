// The rows of a table in a tab of their own.

import { Console, Database, Filter, Log, X } from "../icons";
import { useEffect } from "react";
import { queryTable, showDefinition } from "../databaseMenus";
import { sourceOf, useDatabase } from "../database";
import { useT } from "../i18n";
import { filterSheet, prepareTable, useSheets } from "../sheets";
import { report, type TablePlace } from "../state";
import { tableId } from "../editor/documents";
import { Empty, IconButton, keepFocus } from "./common";
import { Grid } from "./Grid";
import { EditTools, ExportButton, focusGrid, GridStatus, GridTrouble, Pages, RefreshButton } from "./GridTools";
import { WhereField } from "./WhereField";

export default function TableView({ place }: { place: TablePlace }) {
  const t = useT();
  const id = tableId(place);
  const source = useDatabase((s) => sourceOf(place.source, s));
  const hasFields = useSheets((all) => (all[id]?.fields.length ?? 0) > 0);
  const isReading = useSheets((all) => all[id]?.isReading ?? true);
  const comment = useSheets((all) => all[id]?.detail?.table.comment ?? "");
  const filter = useSheets((all) => all[id]?.filter ?? "");
  useEffect(() => prepareTable(place), [id]);
  return (
    <section className={`table-view ${source?.color ? `tint-${source.color}` : ""}`}>
      <header className="grid-bar" onMouseDown={keepFocus}>
        <RefreshButton id={id} />
        <Pages id={id} />
        <EditTools id={id} />
        <span className="space" />
        <span className="grid-place" title={[source?.name, place.schema, place.name, comment].filter(Boolean).join("\n")}><Database /> {source?.name}{place.schema && <> <i>›</i> {place.schema}</>}</span>
        <IconButton icon={Log} label={t("database.definition")} onClick={() => void showDefinition(place).catch(report)} />
        <IconButton icon={Console} label={t("database.query")} onClick={() => void queryTable(place).catch(report)} />
        <ExportButton id={id} />
      </header>
      <div className="grid-filter">
        <Filter /> <b>WHERE</b>
        <WhereField key={id} id={id} onLeave={focusGrid} />
        {filter && <IconButton icon={X} label={t("database.clearFilter")} onClick={() => filterSheet(id, "")} />}
      </div>
      <GridTrouble id={id} />
      {hasFields ? <Grid key={id} id={id} autoFocus /> : <div className="grid">{isReading ? null : <Empty icon={Database}>{t("grid.nothing")}</Empty>}</div>}
      <GridStatus id={id} />
    </section>
  );
}
