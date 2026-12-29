import { type ComponentProps, type Ref, useLayoutEffect, useRef } from "react";

/** A field that is as high as what is written in it. How far it may grow is up to the style sheet. */
export function GrowingText({ value, onEnter, field, ...rest }: Omit<ComponentProps<"textarea">, "value" | "ref"> & {
  value: string;
  /** Enter without Shift, unless it only chooses a word of an input method. */
  onEnter?: () => void;
  field?: Ref<HTMLTextAreaElement>;
}) {
  const box = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight + el.offsetHeight - el.clientHeight}px`;
  }, [value]);
  return (
    <textarea {...rest} ref={(el) => {
      box.current = el;
      if (typeof field === "function") field(el);
      else if (field) field.current = el;
    }} value={value} spellCheck={false} onKeyDown={(e) => {
      if (!onEnter || e.key !== "Enter" || e.shiftKey || e.altKey || e.nativeEvent.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      onEnter();
    }} />
  );
}
