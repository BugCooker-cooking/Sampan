import { useEffect, useState } from "react";
import type { OutlineItem } from "../bindings/OutlineItem";
import { activeTab, reveal, textOf } from "../editor/documents";
import { isJava } from "../editor/languages";
import { call } from "../host/api";
import { useT } from "../i18n";
import { useStore } from "../state";
import { KindBadge, Rows } from "./common";
import { PanelHeader } from "./PanelHeader";

/** What the active file declares. It follows the text with a short delay. */
export function useOutline(): OutlineItem[] {
  const active = useStore((s) => s.active);
  // The syntax is checked after every change, which makes a good signal.
  const checked = useStore((s) => (s.active ? s.syntax[s.active] : undefined));
  const [items, setItems] = useState<OutlineItem[]>([]);
  useEffect(() => {
    const tab = activeTab();
    const text = tab && isJava(tab.path, tab.libraryType) ? textOf(tab.id) : undefined;
    if (text === undefined) return setItems([]);
    let current = true;
    void call("java.outline", { text }).then((found) => current && setItems(found), () => {});
    return () => void (current = false);
  }, [active, checked]);
  return items;
}

export function Structure() {
  const t = useT();
  const items = useOutline();
  const line = useStore((s) => s.cursor.line);
  const inside = items.findLastIndex((item) => item.span.line < line);
  return (
    <section className="panel">
      <PanelHeader title={t("panel.structure")} />
      <Rows
        items={items} selected={inside}
        render={(item, i, style) => (
          <div key={i} className={`row ${i === inside ? "selected" : ""}`} style={{ ...style, paddingLeft: 10 + item.depth * 15 }} onClick={() => reveal(item.span)}>
            <KindBadge kind={item.kind} />
            <span className="name">{item.name}</span>
            <span className="detail">{item.detail}</span>
          </div>
        )}
      />
    </section>
  );
}
