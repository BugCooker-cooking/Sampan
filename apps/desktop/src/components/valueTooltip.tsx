import type { Text } from "@codemirror/state";
import type { Tooltip } from "@codemirror/view";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import type { Cursor } from "../bindings/Cursor";
import { position } from "../debugging";
import { call } from "../host/api";
import { Values } from "./Values";

/** The value of what the mouse points at, if a program has stopped there. */
export async function valueTooltip(doc: Text, cursor: Cursor): Promise<Tooltip | null> {
  const at = position();
  if (!at) return null;
  const found = await call("debug.hover", { ...at, ...cursor }).catch(() => null);
  if (!found) return null;
  const line = doc.line(Math.min(found.span.line + 1, doc.lines));
  return {
    pos: line.from + found.span.column,
    end: Math.min(line.from + found.span.endColumn, line.to),
    create: () => {
      const dom = document.createElement("div");
      dom.className = "hover-value";
      const root = createRoot(dom);
      const roots = [{ key: "?", value: found.value, expression: found.expression }];
      flushSync(() => root.render(<Values roots={roots} at={at} where="" fit={12} />));
      // It may be taken away while something else is being drawn.
      return { dom, destroy: () => queueMicrotask(() => root.unmount()) };
    },
  };
}
