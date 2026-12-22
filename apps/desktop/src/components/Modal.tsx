import { type ReactNode, useEffect, useRef } from "react";
import { closeDialog } from "../editor/documents";

export function Modal({ title, children, footer, wide, onClose = closeDialog }: {
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  wide?: boolean | "extra";
  onClose?: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!box.current?.contains(document.activeElement)) box.current?.focus();
  }, []);
  // Disabling the active button after a save can move focus to the page.
  // Keep keyboard navigation in the top dialog, even across such renders.
  useEffect(() => {
    const lostFocus = (e: KeyboardEvent) => {
      if (e.target !== document.body || e.defaultPrevented || e.isComposing) return;
      if (Array.from(document.querySelectorAll(".modal")).at(-1) !== box.current) return;
      if (e.key === "Escape") { e.preventDefault(); onClose(); }
      else if (e.key === "Tab") { e.preventDefault(); box.current?.focus(); }
    };
    document.addEventListener("keydown", lostFocus);
    return () => document.removeEventListener("keydown", lostFocus);
  }, [onClose]);
  const keyDown = (e: React.KeyboardEvent) => {
    if (e.defaultPrevented || e.nativeEvent.isComposing) return;
    if (e.key === "Tab" && !e.ctrlKey && !e.altKey && !e.metaKey) {
      const fields = Array.from(box.current!.querySelectorAll<HTMLElement>(
        'button:enabled, input:enabled, textarea:enabled, select:enabled, [href], [tabindex="0"], [contenteditable="true"]',
      )).filter((el) => el.tabIndex >= 0 && el.getClientRects().length > 0);
      const first = fields[0], last = fields.at(-1);
      if (!first || (e.shiftKey ? e.target === first || e.target === box.current : e.target === last)) {
        e.preventDefault();
        (e.shiftKey ? last : first)?.focus();
      }
      return;
    }
    if (e.key === "Escape") onClose();
    // In a field, Enter does what the button does that goes on.
    else if (e.key === "Enter" && e.target instanceof HTMLInputElement && e.target.type !== "checkbox" && !e.defaultPrevented && !e.nativeEvent.isComposing) {
      e.preventDefault();
      box.current?.querySelector<HTMLButtonElement>("footer .primary, footer .danger")?.click();
    }
  };
  return (
    <div className="overlay centered" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={box} className={`modal ${wide ? "wide" : ""} ${wide === "extra" ? "extra" : ""}`} role="dialog" aria-label={title} tabIndex={-1} onKeyDown={keyDown}>
        <h1>{title}</h1>
        <div className="modal-body">{children}</div>
        {footer && <footer>{footer}</footer>}
      </div>
    </div>
  );
}

/** A few choices next to each other. */
export function Segments<T extends string>({ label, value, choices, onChange }: {
  label: string;
  value: T;
  choices: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
}) {
  return (
    <div className="segments" role="radiogroup" aria-label={label}>
      {choices.map(([key, text]) => <button key={key} type="button" role="radio" aria-checked={value === key} className={value === key ? "active" : ""} onClick={() => onChange(key)}>{text}</button>)}
    </div>
  );
}
