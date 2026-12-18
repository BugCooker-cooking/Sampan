import type { Key } from "./i18n";

const two = (n: number) => String(n).padStart(2, "0");

/** The time if it was not long ago, and the day otherwise. */
export function when(seconds: number, t: (key: Key) => string, now = new Date()): string {
  const date = new Date(seconds * 1000);
  const time = `${two(date.getHours())}:${two(date.getMinutes())}`;
  const dayOf = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  // Days can have 23 or 25 hours.
  const days = Math.round((dayOf(now) - dayOf(date)) / 86_400_000);
  if (days === 0) return `${t("date.today")} ${time}`;
  if (days === 1) return `${t("date.yesterday")} ${time}`;
  const day = `${two(date.getMonth() + 1)}-${two(date.getDate())}`;
  return date.getFullYear() === now.getFullYear() ? `${day} ${time}` : `${date.getFullYear()}-${day}`;
}

/** Everything that is known about a moment. */
export function exactly(seconds: number): string {
  const d = new Date(seconds * 1000);
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}
