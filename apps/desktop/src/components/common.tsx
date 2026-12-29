import { Children, type CSSProperties, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Folder, FolderExcluded, FolderModule, FolderOpened, FolderPackage, FolderResources, FolderSources, FolderTestResources, FolderTests, type Icon } from "../icons";
import type { FolderRole } from "../bindings/FolderRole";
import type { HitKind } from "../bindings/HitKind";
import { fileSign, type Sign, signs } from "../signs";
import type { MenuItem } from "../state";
import { useT } from "../i18n";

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

/** Both tab bars keep the active item visible when their available width
 * changes. Scrolling by hand stays put until the next selection or resize. */
function tabEdges(bar: HTMLDivElement) {
  bar.toggleAttribute("data-more-left", bar.scrollLeft > 1);
  bar.toggleAttribute("data-more-right", bar.scrollLeft + bar.clientWidth < bar.scrollWidth - 1);
}

function revealActive(bar: HTMLDivElement) {
  const chosen = bar.querySelector<HTMLElement>(":scope > .active");
  if (chosen && bar.scrollWidth > bar.clientWidth) {
    const outer = bar.getBoundingClientRect();
    const inner = chosen.getBoundingClientRect();
    const gap = Math.min(18, Math.max(0, (outer.width - inner.width) / 2));
    if (inner.left < outer.left + gap) bar.scrollLeft += inner.left - outer.left - gap;
    else if (inner.right > outer.right - gap) bar.scrollLeft += inner.right - outer.right + gap;
  }
  tabEdges(bar);
}

export function useTabScroll(active: unknown, count: number) {
  const box = useRef<HTMLDivElement>(null);
  const empty = count === 0;
  useLayoutEffect(() => {
    if (box.current && count) revealActive(box.current);
  }, [active, count]);
  useEffect(() => {
    const el = box.current;
    if (!el || empty) return;
    const observer = new ResizeObserver(() => revealActive(el));
    observer.observe(el);
    const scroll = () => tabEdges(el);
    // A mouse with a single wheel should be enough. Keep native horizontal
    // trackpad gestures, shifted scrolling and zoom untouched.
    const wheel = (e: WheelEvent) => {
      if (e.deltaX || !e.deltaY || e.shiftKey || e.ctrlKey || e.metaKey || el.scrollWidth <= el.clientWidth) return;
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? el.clientWidth : 1;
      el.scrollLeft += e.deltaY * unit;
      e.preventDefault();
    };
    el.addEventListener("scroll", scroll);
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      observer.disconnect();
      el.removeEventListener("scroll", scroll);
      el.removeEventListener("wheel", wheel);
    };
  }, [empty]);
  return box;
}

export function Subtabs({ active, children }: { active: unknown; children: ReactNode }) {
  const box = useTabScroll(active, Children.count(children));
  return <div ref={box} className="subtabs">{children}</div>;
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

const ROW = 26;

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

export function Menu({ x, y, items, above, initialFocus, onClose }: {
  x: number;
  y: number;
  items: MenuItem[];
  /** It ends at `y` instead of starting there. */
  above?: boolean;
  initialFocus?: "first" | "last";
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const place = () => {
      // Measure the unscaled box. Origin follows the trigger even near an edge
      // or when the menu opens upwards from the status bar.
      const width = el.offsetWidth, height = el.offsetHeight;
      const left = Math.max(8, Math.min(x, innerWidth - width - 8));
      const top = Math.max(8, Math.min(above ? y - height : y, innerHeight - height - 8));
      const originX = Math.max(0, Math.min(x - left, width));
      const originY = Math.max(0, Math.min(y - top, height));
      el.style.left = `${left}px`;
      el.style.top = `${top}px`;
      el.style.transformOrigin = `${originX}px ${originY}px`;
    };
    place();
    const resize = new ResizeObserver(place);
    resize.observe(el);
    window.addEventListener("resize", place);
    return () => {
      resize.disconnect();
      window.removeEventListener("resize", place);
    };
  }, [x, y, above]);
  useEffect(() => {
    const before = document.activeElement;
    if (initialFocus) {
      const enabled = box.current?.querySelectorAll<HTMLButtonElement>("button:enabled");
      enabled?.[initialFocus === "first" ? 0 : enabled.length - 1]?.focus();
    }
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
  }, [onClose, initialFocus]);
  // Labels line up when some of the items have an icon.
  const hasIcons = items.some((item) => item.icon || item.checked !== undefined);
  return (
    <div ref={box} className="menu" role="menu">
      {items.map((item, i) => (
        <button
          key={`${i}:${item.label}`} type="button" role={item.checked === undefined ? "menuitem" : "menuitemradio"} aria-checked={item.checked}
          className={`${item.separated ? "separated" : ""} ${item.checked ? "checked" : ""}`} disabled={item.disabled}
          title={item.detail}
          onClick={() => {
            onClose();
            item.run();
          }}
        >
          {hasIcons && <span className="menu-icon">{item.icon}</span>}
          <span className="menu-label">{item.label}{item.detail && <small className="menu-detail" dir="rtl"><bdi dir="ltr">{item.detail}</bdi></small>}</span>
          {item.hint && <kbd>{item.hint}</kbd>}
        </button>
      ))}
    </div>
  );
}

/** The size of a panel, which is kept for the next time. */
export function useSize(name: string, initial: number): [number, (size: number) => void] {
  const read = () => {
    try {
      const saved = Number(localStorage.getItem(`size.${name}`));
      return Number.isFinite(saved) && saved > 0 ? saved : initial;
    } catch { return initial; }
  };
  const [stored, setStored] = useState(() => ({ name, size: read() }));
  if (name !== stored.name) setStored({ name, size: read() });
  return [stored.size, (size) => {
    setStored({ name, size });
    try { localStorage.setItem(`size.${name}`, String(size)); } catch { /* Session only. */ }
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
export function Splitter({ vertical, size, reversed, min, max, reset, onChange }: {
  vertical?: boolean;
  size: number;
  reversed?: boolean;
  min: number;
  max: number;
  reset?: number;
  onChange: (size: number) => void;
}) {
  const t = useT();
  const bound = (v: number) => Math.round(Math.min(max, Math.max(min, v)));
  // CSS can shrink panels when a window moves between displays. Start a
  // drag at the separator the user sees, not at a hidden preferred width.
  const measured = (bar: HTMLElement) => {
    const pane = reversed ? bar.nextElementSibling : bar.previousElementSibling;
    return (vertical ? pane?.clientHeight : pane?.clientWidth) || size;
  };
  const start = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !e.isPrimary) return;
    e.preventDefault();
    const bar = e.currentTarget;
    bar.setPointerCapture(e.pointerId);
    const initial = measured(bar);
    const origin = vertical ? e.clientY : e.clientX;
    const move = (m: PointerEvent) => {
      const moved = (vertical ? m.clientY : m.clientX) - origin;
      onChange(bound(initial + (reversed ? -moved : moved)));
    };
    const stop = () => {
      bar.removeEventListener("pointermove", move);
      bar.removeEventListener("lostpointercapture", stop);
    };
    bar.addEventListener("pointermove", move);
    bar.addEventListener("lostpointercapture", stop);
  };
  return <div className={`splitter ${vertical ? "vertical" : ""}`} role="separator" tabIndex={0}
    aria-label={t(vertical ? "split.height" : "split.width")}
    aria-orientation={vertical ? "horizontal" : "vertical"}
    aria-valuemin={Math.round(min)} aria-valuemax={Math.round(max)} aria-valuenow={bound(size)}
    onPointerDown={start}
    onDoubleClick={() => { if (reset !== undefined) onChange(bound(reset)); }}
    onKeyDown={(e) => {
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      const backward = vertical ? "ArrowUp" : "ArrowLeft";
      const forward = vertical ? "ArrowDown" : "ArrowRight";
      if (e.key === "Enter" && reset !== undefined) onChange(bound(reset));
      else if (e.key === backward || e.key === forward) {
        const step = e.shiftKey ? 40 : 12;
        onChange(bound(measured(e.currentTarget) + ((e.key === backward) !== !!reversed ? -step : step)));
      } else return;
      e.preventDefault();
      e.stopPropagation();
    }} />;
}

/** The boat of the app icon without its tile, from public/icon.svg. */
export function Logo({ size = 24 }: { size?: number }) {
  return <svg className="logo" aria-hidden="true" width={size} height={size} viewBox="106 104 820 820" fill="currentColor">
    <path d="M380.4 274.5C388.1 237.4 395.6 200.3 403.3 163.1C408.9 136.2 431.1 123.3 457.4 131.7C526.4 156.2 584.7 187.4 632.8 224.2C647.5 236.5 642.9 255.5 624.3 259.7C551.6 275.8 478.2 289.3 404.4 300.1C388.3 302.3 377.1 290.5 380.4 274.5Z" />
    <path className="lit" d="M345 446.4C352.1 412.2 359.1 377.8 366.2 343.5C368.2 333.5 374.5 327.6 384.5 326.2C481.3 312.8 577.3 294.8 672.3 272.4C680.4 270.5 687 272.5 692.9 278.6C723 311 747.1 346.5 765.5 384.5C771.5 398 765.3 410.2 750.9 413.4C624.5 440.6 496.8 460.3 368 472.3C352.2 473.6 341.8 462 345 446.4Z" />
    <path d="M309.5 618.6C316.7 583.8 323.8 549.1 331 514.3C333.2 503.9 340 497.9 350.5 496.9C490.1 484.7 628.4 463.7 765.4 433.9C777.2 431.3 786.6 436.6 790.3 448.3C804.5 495.1 811.2 545 810.8 597.2C810.1 619.4 797.1 633.8 775 637C634.7 656.8 493.7 667.8 352 670C321.9 670.2 303.5 647.8 309.5 618.6Z" />
    <path d="M191 755.1C377 800 635.5 793.3 838.8 708.8C861.4 698 882 719.3 870.4 741.4C806.4 848.6 730 898.9 624.5 898.9H338.5C261.9 898.9 201.8 856.1 160.1 793.2C147.3 769.8 165.2 747.7 191 755.1Z" />
  </svg>;
}
