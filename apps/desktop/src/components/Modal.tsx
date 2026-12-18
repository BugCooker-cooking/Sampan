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
  const keyDown = (e: React.KeyboardEvent) => {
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
