import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Lightbulb, type LucideIcon, Shapes, Sparkles } from "lucide-react";
import { javaLanguage } from "@codemirror/lang-java";
import { highlightCode } from "@lezer/highlight";
import { shortcut } from "../actions";
import type { CodeChange } from "../bindings/CodeChange";
import { closeDialog, textOf } from "../editor/documents";
import { holdKeys } from "../editor/hold";
import { colours } from "../editor/theme";
import { call } from "../host/api";
import { baseName, extensionOf } from "../host/platform";
import { useT } from "../i18n";
import { dedent, newFileLines, type PreviewLine, previewLines } from "../patch";
import { type Pick, projectId, report } from "../state";

const icons: Record<NonNullable<Pick["icon"]>, LucideIcon> = { fix: Lightbulb, idea: Lightbulb, code: Sparkles, refactor: Shapes };

/** Lines of a preview. More are cut off. */
const MAX_LINES = 16;

/** A list beside the cursor: what can be done there. Typing narrows it down. */
export function PickPopup({ x, y, title, items, base, onClose }: { x: number; y: number; title?: string; items: Pick[]; base?: { path: string; text: string }; onClose?: () => void }) {
  const t = useT();
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  // Typing goes into a field, so that an input method can write there too.
  const field = useRef<HTMLInputElement>(null);
  const shown = useMemo(() => {
    const typed = query.toLowerCase();
    return typed ? items.filter((item) => item.label.toLowerCase().includes(typed)) : items;
  }, [items, query]);
  const chosen = shown[Math.min(index, shown.length - 1)];

  useEffect(() => chosen?.onChoose?.(), [chosen]);
  useEffect(() => {
    field.current?.focus();
    const close = (e: MouseEvent) => void (box.current?.contains(e.target as Node) || closeDialog());
    window.addEventListener("mousedown", close, true);
    return () => {
      window.removeEventListener("mousedown", close, true);
      onClose?.();
    };
  }, []);

  // Below the cursor, or above it if there is no room.
  const [at, setAt] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const place = () => {
      const { width, height } = element.getBoundingClientRect();
      const isLow = y + height > innerHeight - 8;
      setAt({ left: Math.max(8, Math.min(x - 8, innerWidth - width - 8)), top: isLow ? Math.max(8, y - height - 24) : y });
    };
    const observer = new ResizeObserver(place);
    observer.observe(element);
    place();
    return () => observer.disconnect();
  }, [x, y]);

  const run = (item: Pick) => {
    closeDialog();
    void holdKeys(() => item.run()).catch(report);
  };
  const keyDown = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    const count = shown.length;
    const go = (to: number) => setIndex(count === 0 ? 0 : (to + count) % count);
    const current = Math.min(index, count - 1);
    if (e.key === "ArrowDown") go(current + 1);
    else if (e.key === "ArrowUp") go(current - 1);
    else if (e.key === "Home" || e.key === "PageUp") go(0);
    else if (e.key === "End" || e.key === "PageDown") go(count - 1);
    else if (e.key === "Enter" && chosen) run(chosen);
    else if (e.key === "Escape") {
      if (query) setQuery("");
      else closeDialog();
    } else if (e.key !== "Tab") return;
    e.preventDefault();
    e.stopPropagation();
  };
  const type = (text: string) => {
    setQuery(text.trimStart());
    setIndex(0);
  };

  const preview = base && chosen?.change ? <ChangePreview change={chosen.change} base={base} /> : null;
  return (
    <div
      ref={box} className={`popover pick ${preview ? "with-preview" : ""}`} role="dialog" aria-label={title ?? t("actions.showActions")} tabIndex={-1} style={at}
      onKeyDown={keyDown} onMouseDown={(e) => e.target !== field.current && e.preventDefault()}
    >
      <div className="pick-list">
        <input ref={field} className="pick-field" value={query} aria-label={t("members.filter")} spellCheck={false} autoComplete="off" onChange={(e) => type(e.target.value)} />
        {(title || query) && (
          <header>
            {title && <b>{title}</b>}
            {query && <span className="pick-query">{query}</span>}
          </header>
        )}
        <ul role="listbox" aria-activedescendant={chosen ? `pick-${shown.indexOf(chosen)}` : undefined}>
          {shown.map((item, i) => {
            const Icon = item.icon && icons[item.icon];
            return (
              <li
                key={`${i} ${item.label}`} id={`pick-${i}`} role="option" aria-selected={item === chosen}
                className={`${item === chosen ? "chosen" : ""} ${item.separated && !query ? "separated" : ""}`}
                onMouseMove={() => i !== index && setIndex(i)} onClick={() => run(item)}
              >
                {Icon && <Icon className={`pick-icon ${item.icon}`} size={14} strokeWidth={item.icon === "fix" ? 2.2 : 1.9} />}
                <span className={`pick-label ${item.code ? "mono" : ""}`}>{item.label}</span>
                {item.detail && <span className="pick-detail">{item.detail}</span>}
                {item.action && <kbd>{shortcut(item.action)}</kbd>}
              </li>
            );
          })}
          {shown.length === 0 && <li className="pick-none">{t("pick.none")}</li>}
        </ul>
      </div>
      {preview}
    </div>
  );
}

/** What a change does to the lines it touches, with the colours of the code. */
function ChangePreview({ change, base }: { change: CodeChange; base: { path: string; text: string } }) {
  const t = useT();
  const path = change.path ?? base.path;
  const isHere = path === base.path;
  const [other, setOther] = useState<{ path: string; text: string } | null>(null);
  useEffect(() => {
    if (isHere || change.creates) return;
    const open = textOf(path);
    if (open !== undefined) return setOther({ path, text: open });
    let wanted = true;
    call("fs.read", { project: projectId(), path }).then((file) => wanted && setOther({ path, text: file.text }), () => {});
    return () => void (wanted = false);
  }, [path, isHere, change.creates]);

  const lines = useMemo(() => {
    if (change.creates) return newFileLines(change.edits);
    if (isHere) return previewLines(base.text, change.edits);
    return other?.path === path ? previewLines(other.text, change.edits) : null;
  }, [change, base, other, path, isHere]);
  if (!lines) return <div className="pick-preview" />;
  const cut = lines.length > MAX_LINES;
  const kept = dedent(cut ? lines.slice(0, MAX_LINES) : lines);
  return (
    <div className="pick-preview">
      {!isHere && (
        <div className="pick-file">
          <span>{baseName(path)}</span>
          {change.creates && <span className="tag">{t("code.newFile")}</span>}
        </div>
      )}
      <pre className="mono">{colouredLines(kept, extensionOf(path) === "java")}{cut && <div className="line gap">⋯</div>}</pre>
    </div>
  );
}

const signs: Record<PreviewLine["kind"], string> = { same: " ", removed: "−", added: "+", gap: "" };

/** Each line with its sign, and the code in the colours of the editor. */
function colouredLines(lines: PreviewLine[], isJava: boolean): ReactNode[] {
  const parts: ReactNode[][] = lines.map(() => []);
  const code = lines.map((line) => line.text).join("\n");
  if (isJava) {
    let row = 0;
    highlightCode(code, javaLanguage.parser.parse(code), colours, (text, classes) => {
      parts[row]?.push(classes ? <span key={parts[row]?.length} className={classes}>{text}</span> : text);
    }, () => row++);
  } else lines.forEach((line, i) => parts[i]?.push(line.text));
  return lines.map((line, i) => (
    <div key={i} className={`line ${line.kind}`}>
      <i>{signs[line.kind]}</i>
      {line.kind === "gap" ? "⋯" : parts[i]}
    </div>
  ));
}
