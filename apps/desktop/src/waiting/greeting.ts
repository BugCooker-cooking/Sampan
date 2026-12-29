import type { Key } from "../i18n";

/** How to say hello at this hour. */
export function greetingAt(date: Date): Key {
  const hour = date.getHours();
  if (hour < 5 || hour >= 23) return "start.late";
  if (hour < 11) return "start.morning";
  if (hour < 13) return "start.noon";
  return hour < 18 ? "start.afternoon" : "start.evening";
}
