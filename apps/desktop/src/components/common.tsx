import { type CSSProperties, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Folder, FolderExcluded, FolderModule, FolderOpened, FolderPackage, FolderResources, FolderSources, FolderTestResources, FolderTests, type Icon } from "../icons";
import type { FolderRole } from "../bindings/FolderRole";
import type { HitKind } from "../bindings/HitKind";
import { fileSign, type Sign, signs } from "../signs";
import type { MenuItem } from "../state";

/** What a panel says while it has nothing to show, in the middle of it. */
export function Empty({ icon: Icon, spin, action, children }: { icon: Icon; spin?: boolean; action?: ReactNode; children: ReactNode }) {
  return (
    <div className="empty middle">
      <span className="empty-icon"><Icon className={spin ? "spin" : ""} size={22} /></span>
      <p>{children}</p>
      {action}
    </div>
  );
}

/** The sign of a kind of declaration. */
export function KindBadge({ kind, size }: { kind: Sign | "file"; size?: number }) {
  const Sign = kind === "file" ? null : signs[kind];
  return <span className="sign">{Sign && <Sign size={size} />}</span>;
}

export function FileIcon({ name, kind, size }: { name: string; kind?: HitKind | null; size?: number }) {
  if (kind) return <KindBadge kind={kind} size={size} />;
  const Sign = fileSign(name);
  return <span className="sign"><Sign size={size} /></span>;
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

const roleIcons: Record<FolderRole, Icon> = { module: FolderModule, sources: FolderSources, tests: FolderTests, resources: FolderResources, testResources: FolderTestResources };

export function FolderIcon({ open, excluded, role, isPackage }: { open: boolean; excluded?: boolean; role?: FolderRole | null; isPackage?: boolean }) {
  const Icon = excluded ? FolderExcluded : role ? roleIcons[role] : isPackage ? FolderPackage : open ? FolderOpened : Folder;
  return <span className="sign"><Icon /></span>;
}

/** Colours that projects are known by. A name always gets the same one. */
export const toneOf = (name: string) => `var(--project-${[...name].reduce((sum, c) => (sum * 31 + (c.codePointAt(0) ?? 0)) % 997, 7) % 8})`;

/** A project is known by its first letter, in a colour of its own. */
export function Monogram({ name, small }: { name: string; small?: boolean }) {
  const words = name.split(/[^\p{L}\p{N}]+|(?<=\p{Ll})(?=\p{Lu})/u).filter(Boolean);
  const letters = words.slice(0, small ? 1 : 2).map((word) => [...word][0]?.toUpperCase()).join("") || "?";
  return <span className={`monogram ${small ? "small" : ""}`} style={{ "--tone": toneOf(name) } as CSSProperties}>{letters}</span>;
}

export function IconButton({ icon: Icon, label, onClick, active, disabled }: {
  icon: Icon;
  label: string;
  onClick: (e: React.MouseEvent) => void;
  active?: boolean;
  disabled?: boolean;
}) {
  return (
    <button type="button" className={`icon-button ${active ? "active" : ""}`} title={label} aria-label={label} onClick={onClick} disabled={disabled}>
      <Icon />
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

/** For bars with buttons: after a click on one, the keys still go where they went before. */
export const keepFocus = (e: React.MouseEvent) => {
  if (!(e.target as Element).closest("input, label, select, textarea")) e.preventDefault();
};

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
      <path className="logo-roof" d="M15.500 33.500C16 24.500 21.500 20 32 20S48 24.500 48.500 33.500C43.500 34.400 38 34.700 32 34.700S20.500 34.400 15.500 33.500Z" />
      <path className="logo-ribs" d="M23.400 21.500C22.300 25.500 21.900 29.800 21.900 34M32 20V34.700M40.600 21.500C41.700 25.500 42.100 29.800 42.100 34" />
      <path className="logo-hull" d="M4.500 30C9 34.200 17.500 36 32 36s23-1.800 27.500-6C58 41.500 48.500 47.500 32 47.500S6 41.500 4.500 30Z" />
      <path className="logo-water" d="M12 54.500c3.300-1.800 6.700-1.800 10 0s6.700 1.800 10 0 6.700-1.800 10 0 6.700 1.800 10 0" />
    </svg>
  );
}
