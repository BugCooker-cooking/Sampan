import type { Access } from "../bindings/Access";
import type { OutlineItem } from "../bindings/OutlineItem";
import { reveal } from "../editor/documents";
import { useT } from "../i18n";
import { type Icon, PackageMark, PrivateMark, ProtectedMark, PublicMark, StructureTool } from "../icons";
import { useOutline } from "../outline";
import { useStore } from "../state";
import { Empty, Rows } from "./common";
import { TypeSign } from "./EntryIcon";
import { Hide } from "./Hide";
import { PanelHeader } from "./PanelHeader";

const marks: Record<Access, Icon> = { public: PublicMark, protected: ProtectedMark, package: PackageMark, private: PrivateMark };

/** The sign of a declaration, and beside it who may use it. */
export function DeclarationSign({ item, withAccess = false }: { item: OutlineItem; withAccess?: boolean }) {
  const Mark = marks[item.access];
  return (
    <>
      <span className={`declaration ${item.isStatic ? "is-static" : ""}`}><TypeSign kind={item.kind} nature={item.nature ?? null} /></span>
      {withAccess && <Mark className="access" size={12} />}
    </>
  );
}

export function Structure() {
  const t = useT();
  const items = useOutline();
  const line = useStore((s) => s.cursor.line);
  const inside = items.findLastIndex((item) => item.span.line < line);
  return (
    <section className="panel">
      <PanelHeader title={t("panel.structure")}><Hide side="left" /></PanelHeader>
      <Rows
        items={items} selected={inside} empty={<Empty icon={StructureTool}>{t("structure.none")}</Empty>}
        render={(item, i, style) => (
          <div key={i} className={`row ${i === inside ? "selected" : ""}`} style={{ ...style, paddingLeft: 10 + item.depth * 15 }} onClick={() => reveal(item.span)}>
            <DeclarationSign item={item} withAccess />
            <span className={`name ${item.isDeprecated ? "deprecated" : ""}`}>{item.name}</span>
            <span className="detail">{item.detail}</span>
          </div>
        )}
      />
    </section>
  );
}
