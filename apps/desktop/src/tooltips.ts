// What a button is for, shown beside it when the mouse rests there. The words
// come from the `title` of any element, in the look of the window instead of
// the system's, and with the keys set apart.

const DELAY = 500;
/** Going on to a neighbour shows its words at once. */
const GRACE = 350;
const GAP = 7;

const KEYS = /^(.*\S)\s+((?:[⌃⌥⇧⌘]+|(?:(?:Ctrl|Alt|Shift|Win|Meta)\+)+)\S{1,9}|F\d{1,2}|⎋|Esc)$/s;

/** Takes the keys from the end of a text: `Run ⌃R` is for `Run` with `⌃R`. */
export function splitKeys(text: string): { words: string; keys: string } {
  const [, words, keys] = KEYS.exec(text) ?? [];
  return words && keys ? { words, keys } : { words: text, keys: "" };
}

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** Where a tip of this size goes: beside the strips at the edges of the window, else below, and above if there is no room. */
export function placeOf(target: Box, size: { width: number; height: number }, room: { width: number; height: number }, side: "left" | "right" | null): { left: number; top: number } {
  const keepIn = (at: number, length: number, end: number) => Math.max(4, Math.min(at, end - length - 4));
  if (side) {
    const left = side === "right" ? target.right + GAP : target.left - GAP - size.width;
    return { left: keepIn(left, size.width, room.width), top: keepIn((target.top + target.bottom - size.height) / 2, size.height, room.height) };
  }
  const below = target.bottom + GAP;
  const top = below + size.height + 4 > room.height ? target.top - GAP - size.height : below;
  // What is wide, like a row or a tab, has its tip where it starts.
  const isWide = target.right - target.left > size.width;
  const left = isWide ? target.left : (target.left + target.right - size.width) / 2;
  return { left: keepIn(left, size.width, room.width), top: keepIn(top, size.height, room.height) };
}

/** Shows them from now on. Gives back how to stop. */
export function startTooltips(): () => void {
  const tip = document.createElement("div");
  tip.className = "tooltip";
  tip.setAttribute("role", "tooltip");
  tip.hidden = true;
  document.body.append(tip);
  let owner: Element | null = null;
  let text = "";
  let timer = 0;
  let hiddenAt = -Infinity;

  const hide = () => {
    clearTimeout(timer);
    // The words go back to where they belong, unless there are new ones.
    if (owner && text && !owner.hasAttribute("title")) owner.setAttribute("title", text);
    if (!tip.hidden) hiddenAt = performance.now();
    tip.hidden = true;
    owner = null;
    text = "";
  };
  const show = () => {
    if (!owner?.isConnected) return hide();
    const { words, keys } = splitKeys(text);
    tip.replaceChildren(words);
    if (keys) {
      const kbd = document.createElement("kbd");
      kbd.textContent = keys;
      tip.append(kbd);
    }
    tip.hidden = false;
    const strip = owner.closest(".strip");
    const side = strip ? (strip.classList.contains("tool-strip") ? "left" : "right") : null;
    const { left, top } = placeOf(owner.getBoundingClientRect(), tip.getBoundingClientRect(), { width: innerWidth, height: innerHeight }, side);
    tip.style.left = `${Math.round(left)}px`;
    tip.style.top = `${Math.round(top)}px`;
  };
  const over = (e: Event) => {
    const found = e.target instanceof Element ? e.target.closest("[title]") : null;
    if (owner && (found === null || found === owner) && e.target instanceof Node && owner.contains(e.target)) return;
    hide();
    const title = found?.getAttribute("title");
    if (!found || !title) return;
    [owner, text] = [found, title];
    // Otherwise the system would show the same a moment later.
    found.removeAttribute("title");
    timer = window.setTimeout(show, performance.now() - hiddenAt < GRACE ? 0 : DELAY);
  };
  const out = (e: PointerEvent) => {
    if (owner && !(e.relatedTarget instanceof Node && owner.contains(e.relatedTarget))) hide();
  };
  const stops = ["pointerdown", "keydown", "wheel", "blur"] as const;
  document.addEventListener("pointerover", over);
  document.addEventListener("pointerout", out);
  for (const stop of stops) window.addEventListener(stop, hide, { capture: true, passive: true });
  return () => {
    hide();
    tip.remove();
    document.removeEventListener("pointerover", over);
    document.removeEventListener("pointerout", out);
    for (const stop of stops) window.removeEventListener(stop, hide, { capture: true });
  };
}
