import { type CSSProperties, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Braces, Database, FileCode2, FileCog, FileText, Folder, FolderCheck, FolderCode, FolderCog, FolderDot, FolderOpen, Globe, Image, type LucideIcon, Package, Palette, Settings2, SquareTerminal,
} from "lucide-react";
import type { FolderRole } from "../bindings/FolderRole";
import type { HitKind } from "../bindings/HitKind";
import { extensionOf } from "../host/platform";
import type { MenuItem } from "../state";

const letters: Partial<Record<HitKind, string>> = {
  class: "C", interface: "I", enum: "E", record: "R", annotation: "@", method: "m", field: "f", endpoint: "/",
};

/** What a panel says while it has nothing to show, in the middle of it. */
export function Empty({ icon: Icon, spin, children }: { icon: LucideIcon; spin?: boolean; children: ReactNode }) {
  return (
    <div className="empty middle">
      <Icon className={spin ? "spin" : ""} size={20} strokeWidth={1.6} />
      <p>{children}</p>
    </div>
  );
}

/** The round letter that stands for a kind of declaration, as in IDEA. */
export function KindBadge({ kind }: { kind: HitKind }) {
  return <span className={`badge badge-${kind}`}>{letters[kind]}</span>;
}

const fileIcons: Record<string, [LucideIcon, string]> = {
  xml: [FileCode2, "orange"], html: [FileCode2, "orange"], vue: [FileCode2, "green"],
  yml: [Settings2, "purple"], yaml: [Settings2, "purple"], properties: [Settings2, "purple"], toml: [Settings2, "purple"], conf: [Settings2, "purple"],
  json: [Braces, "yellow"], sql: [Database, "blue"], md: [FileText, "blue"],
  js: [FileCode2, "yellow"], mjs: [FileCode2, "yellow"], ts: [FileCode2, "blue"], tsx: [FileCode2, "blue"], jsx: [FileCode2, "yellow"],
  css: [Palette, "blue"], scss: [Palette, "purple"], less: [Palette, "purple"],
  sh: [SquareTerminal, "green"], bat: [SquareTerminal, "green"], cmd: [SquareTerminal, "green"], png: [Image, "purple"], jpg: [Image, "purple"], svg: [Image, "purple"], gif: [Image, "purple"],
  jar: [Package, "orange"], http: [Globe, "blue"], gradle: [FileCode2, "green"], groovy: [FileCode2, "green"], kts: [FileCode2, "purple"], kt: [FileCode2, "purple"],
};

/** Files that are known by their whole name. */
const namedIcons: Record<string, [LucideIcon, string]> = {
  "pom.xml": [Package, "blue"], "build.gradle": [Package, "blue"], "build.gradle.kts": [Package, "blue"],
  "settings.gradle": [FileCog, "blue"], "settings.gradle.kts": [FileCog, "blue"],
  gradlew: [SquareTerminal, "green"], mvnw: [SquareTerminal, "green"],
};

export function FileIcon({ name, kind }: { name: string; kind?: HitKind | null }) {
  if (kind) return <KindBadge kind={kind} />;
  const [Icon, tone] = namedIcons[name] ?? fileIcons[extensionOf(name)] ?? [FileText, "plain"];
  return <Icon className={`icon tone-${tone}`} size={15} strokeWidth={1.75} />;
}

/** The tabs in a panel's header. They scroll sideways, the chosen one into view. */
export function Subtabs({ active, children }: { active: unknown; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState("");
  // Fades say on which side there are more tabs.
  const measure = () => {
    const el = box.current;
    if (!el) return;
    const left = el.scrollLeft > 1;
    const right = el.scrollLeft + el.clientWidth < el.scrollWidth - 1;
    setEdges(`${left ? " more-left" : ""}${right ? " more-right" : ""}`);
  };
  useLayoutEffect(() => {
    const el = box.current;
    const tab = el?.querySelector(".subtab.active");
    if (el && tab) {
      const outer = el.getBoundingClientRect();
      const inner = tab.getBoundingClientRect();
      if (inner.left < outer.left) el.scrollLeft -= outer.left - inner.left;
      else if (inner.right > outer.right) el.scrollLeft += inner.right - outer.right;
    }
  }, [active]);
  useLayoutEffect(measure);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return <div ref={box} className={`subtabs${edges}`} onScroll={measure}>{children}</div>;
}

const roleTones: Record<FolderRole, string> = { module: "accent", sources: "blue", tests: "green", resources: "purple", testResources: "yellow" };
const roleIcons: Partial<Record<FolderRole, LucideIcon>> = { module: FolderDot, sources: FolderCode, tests: FolderCheck, resources: FolderCog, testResources: FolderCog };

export function FolderIcon({ open, excluded, role }: { open: boolean; excluded?: boolean; role?: FolderRole | null }) {
  const Icon = (role && roleIcons[role]) ?? (open ? FolderOpen : Folder);
  return <Icon className={`icon tone-${excluded ? "orange" : role ? roleTones[role] : "folder"}`} size={15} strokeWidth={1.75} />;
}

export function IconButton({ icon: Icon, label, onClick, active, disabled }: {
  icon: LucideIcon;
  label: string;
  onClick: (e: React.MouseEvent) => void;
  active?: boolean;
  disabled?: boolean;
}) {
  return (
    <button type="button" className={`icon-button ${active ? "active" : ""}`} title={label} aria-label={label} onClick={onClick} disabled={disabled}>
      <Icon size={15} strokeWidth={1.9} />
    </button>
  );
}

const ROW = 24;

/** A list that only creates the rows that can be seen. */
export function Rows<T>({ items, render, selected = -1, className = "", height = ROW, empty, onEnd, ...rest }: {
  items: readonly T[];
  render: (item: T, index: number, style: CSSProperties) => ReactNode;
  /** Scrolled into view when it changes. */
  selected?: number;
  className?: string;
  height?: number;
  empty?: ReactNode;
  /** Called when the last rows can be seen, to get more. */
  onEnd?: () => void;
  tabIndex?: number;
  onKeyDown?: (e: React.KeyboardEvent) => void;
  role?: string;
  style?: CSSProperties;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ top: 0, height: 600 });
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const measure = () => setView({ top: element.scrollTop, height: element.clientHeight });
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    element.addEventListener("scroll", measure, { passive: true });
    measure();
    return () => {
      observer.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, []);
  useLayoutEffect(() => {
    const element = box.current;
    if (!element || selected < 0) return;
    const top = selected * height;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + height > element.scrollTop + element.clientHeight) element.scrollTop = top + height - element.clientHeight;
  }, [selected, height]);

  const from = Math.max(0, Math.floor(view.top / height) - 8);
  const to = Math.min(items.length, Math.ceil((view.top + view.height) / height) + 8);
  useEffect(() => {
    if (to === items.length && to > 0) onEnd?.();
  }, [to, items.length]);
  return (
    <div ref={box} className={`rows ${className}`} {...rest}>
      {items.length === 0 ? empty : (
        <div style={{ height: items.length * height, position: "relative" }}>
          {items.slice(from, to).map((item, i) => render(item, from + i, { position: "absolute", top: (from + i) * height, height, left: 0, right: 0 }))}
        </div>
      )}
    </div>
  );
}

export function Menu({ x, y, items, above, onClose }: {
  x: number;
  y: number;
  items: MenuItem[];
  /** It ends at `y` instead of starting there. */
  above?: boolean;
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const size = box.current?.getBoundingClientRect();
    if (size) setAt({ left: Math.min(x, innerWidth - size.width - 8), top: above ? Math.max(8, y - size.height) : Math.min(y, innerHeight - size.height - 8) });
  }, [x, y, above]);
  useEffect(() => {
    const before = document.activeElement;
    const close = (e: Event) => void (box.current?.contains(e.target as Node) || onClose());
    // All keys are for the menu while it is open, and not for what it belongs to.
    const keyDown = (e: KeyboardEvent) => {
      const items = [...(box.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
      const at = items.indexOf(document.activeElement as HTMLElement);
      const step = { ArrowDown: 1, Tab: e.shiftKey ? -1 : 1, ArrowUp: -1 }[e.key];
      if (step) items[at < 0 ? (step > 0 ? 0 : items.length - 1) : (at + step + items.length) % items.length]?.focus();
      else if (e.key === "Home" || e.key === "End") items.at(e.key === "Home" ? 0 : -1)?.focus();
      else if ((e.key === "Enter" || e.key === " ") && at >= 0) items[at]?.click();
      else if (e.key === "Escape") onClose();
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("mousedown", close, true);
    window.addEventListener("keydown", keyDown, true);
    window.addEventListener("blur", onClose);
    return () => {
      const hadFocus = document.activeElement === document.body || box.current?.contains(document.activeElement);
      if (hadFocus && before instanceof HTMLElement) before.focus({ preventScroll: true });
      window.removeEventListener("mousedown", close, true);
      window.removeEventListener("keydown", keyDown, true);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);
  // Labels line up when some of the items have an icon.
  const hasIcons = items.some((item) => item.icon || item.checked !== undefined);
  return (
    <div ref={box} className="menu" role="menu" style={at}>
      {items.map((item, i) => (
        <button
          key={`${i}:${item.label}`} type="button" role={item.checked === undefined ? "menuitem" : "menuitemradio"} aria-checked={item.checked}
          className={`${item.separated ? "separated" : ""} ${item.checked ? "checked" : ""}`} disabled={item.disabled}
          onClick={() => {
            onClose();
            item.run();
          }}
        >
          {hasIcons && <span className="menu-icon">{item.icon}</span>}
          <span className="menu-label">{item.label}</span>
          {item.hint && <kbd>{item.hint}</kbd>}
        </button>
      ))}
    </div>
  );
}

/** The size of a panel, which is kept for the next time. */
export function useSize(name: string, initial: number): [number, (size: number) => void] {
  const [size, setSize] = useState(() => Number(localStorage.getItem(`size.${name}`)) || initial);
  return [size, (next) => {
    setSize(next);
    localStorage.setItem(`size.${name}`, String(next));
  }];
}

/** Something that is on or off, which is kept for the next time. */
export function useFlag(name: string, initial: boolean): [boolean, (on: boolean) => void] {
  const [on, setOn] = useState(() => (localStorage.getItem(`flag.${name}`) ?? String(initial)) === "true");
  return [on, (next) => {
    setOn(next);
    localStorage.setItem(`flag.${name}`, String(next));
  }];
}

/** A bar between two panels that can be dragged. */
export function Splitter({ vertical, size, reversed, min, max, onChange }: {
  vertical?: boolean;
  size: number;
  reversed?: boolean;
  min: number;
  max: number;
  onChange: (size: number) => void;
}) {
  const start = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const bar = e.currentTarget;
    bar.setPointerCapture(e.pointerId);
    const origin = vertical ? e.clientY : e.clientX;
    const move = (m: PointerEvent) => {
      const moved = (vertical ? m.clientY : m.clientX) - origin;
      onChange(Math.round(Math.min(max, Math.max(min, size + (reversed ? -moved : moved)))));
    };
    const stop = () => {
      bar.removeEventListener("pointermove", move);
      bar.removeEventListener("pointerup", stop);
    };
    bar.addEventListener("pointermove", move);
    bar.addEventListener("pointerup", stop);
  };
  return <div className={`splitter ${vertical ? "vertical" : ""}`} role="separator" onPointerDown={start} />;
}

export function Logo({ size = 24 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" className="logo">
      <path className="logo-roof" d="M19 36.5C19 25.5 24.5 19 32.5 19S46 25.5 46 36.5Z" />
      <path className="logo-hull" d="M5 33.5C9.5 37.2 18 39 32 39s22.500-1.800 27-5.500C56.500 43.500 47.500 49 32 49S7.500 43.500 5 33.500Z" />
      <path className="logo-water" d="M13 55.500c3.200-1.700 6.300-1.700 9.500 0s6.300 1.700 9.500 0 6.300-1.700 9.500 0 6.300 1.700 9.500 0" />
    </svg>
  );
}
