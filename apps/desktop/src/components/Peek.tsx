// A declaration, shown over the code one is in: ⌥Space, and ⌥⌘I for what
// implements it.

import { lineNumbers } from "@codemirror/view";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Excerpt } from "../bindings/Excerpt";
import { closeDialog, openLocation } from "../editor/documents";
import { baseName } from "../host/platform";
import { useT } from "../i18n";
import { ArrowUpRight, ChevronLeft, ChevronRight } from "../icons";
import { report } from "../state";
import { CodeView } from "./CodeView";
import { FileIcon, IconButton } from "./common";

export function Peek({ x, y, excerpts }: { x: number; y: number; excerpts: Excerpt[] }) {
  const t = useT();
  const [index, setIndex] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const shown = excerpts[index];
  const [at, setAt] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const place = () => {
      const { width, height } = element.getBoundingClientRect();
      const isLow = y + height > innerHeight - 8;
      setAt({ left: Math.max(8, Math.min(x - 8, innerWidth - width - 8)), top: isLow ? Math.max(8, y - height - 26) : y });
    };
    const observer = new ResizeObserver(place);
    observer.observe(element);
    place();
    return () => observer.disconnect();
  }, [x, y]);
  useEffect(() => {
    box.current?.focus();
    const close = (e: MouseEvent) => void (box.current?.contains(e.target as Node) || closeDialog());
    window.addEventListener("mousedown", close, true);
    return () => window.removeEventListener("mousedown", close, true);
  }, []);
  if (!shown) return null;
  const { location, text, firstLine } = shown;
  const step = (by: number) => setIndex((i) => (i + by + excerpts.length) % excerpts.length);
  const go = () => {
    closeDialog();
    void openLocation(location).catch(report);
  };
  const keyDown = (e: React.KeyboardEvent) => {
    const inSearch = e.target instanceof HTMLInputElement;
    if (e.key === "Escape") closeDialog();
    else if (e.key === "F4" || e.key === "Enter" && !inSearch) go();
    else if (excerpts.length > 1 && !inSearch && e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) step(e.key === "ArrowLeft" ? -1 : 1);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const name = location.libraryType ? `${location.libraryType.split(".").pop()}.java` : baseName(location.path);
  return (
    <div ref={box} className="popover peek" role="dialog" aria-label={t("actions.quickDefinition")} tabIndex={-1} style={at} onKeyDown={keyDown}>
      <header>
        <FileIcon name={name} kind={name.endsWith(".java") ? "class" : null} />
        <b>{location.title}</b>
        <span className="detail">{location.container || name}</span>
        <span className="space" />
        {excerpts.length > 1 && (
          <>
            <span className="count">{index + 1}/{excerpts.length}</span>
            <IconButton icon={ChevronLeft} label={t("peek.previous")} onClick={() => step(-1)} />
            <IconButton icon={ChevronRight} label={t("peek.next")} onClick={() => step(1)} />
          </>
        )}
        <IconButton icon={ArrowUpRight} label={`${t("peek.open")} ⏎`} onClick={go} />
      </header>
      <CodeView text={text} name={name} extra={lineNumbers({ formatNumber: (n) => String(n + firstLine) })} />
    </div>
  );
}
