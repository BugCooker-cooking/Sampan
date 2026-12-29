// A line now and then while an agent is at work. It goes by how long that
// takes and what the clock shows, and never claims to know how the work goes.

import { type Key, t } from "../i18n";

export interface Moment {
  now: Date;
  /** Since the agent began. */
  seconds: number;
  files: number;
  /** How many turns there were today before this one. */
  turns: number;
  /** Changes are recorded, so that they can be reviewed. */
  isTracked: boolean;
}

type Weighted = [key: Key, weight: number];

/** The days of the Chinese calendar, which only the system knows how to count. */
const chinese = (() => {
  try { return new Intl.DateTimeFormat("en-u-ca-chinese", { month: "numeric", day: "numeric" }); }
  catch { return null; }
})();

function chineseDay(date: Date): string {
  const parts = chinese?.formatToParts(date) ?? [];
  const part = (type: string) => parts.find((p) => p.type === type)?.value ?? "";
  // A leap month is written as `5bis` and has no festivals.
  return `${part("month")}/${part("day")}`;
}

export function festivalOf(date: Date): Key | null {
  const known: Record<string, Key> = { "1/1": "waiting.day.newyear", "10/24": "waiting.day.coders", "12/24": "waiting.day.christmas", "12/25": "waiting.day.christmas" };
  const lunar: Record<string, Key> = {
    "1/1": "waiting.day.spring", "1/2": "waiting.day.spring", "1/3": "waiting.day.spring", "1/15": "waiting.day.lanterns", "5/5": "waiting.day.dragonboat", "8/15": "waiting.day.moon",
  };
  return lunar[chineseDay(date)] ?? known[`${date.getMonth() + 1}/${date.getDate()}`] ?? null;
}

/** What fits this moment, and how well. */
export function choices({ now, seconds, files, turns, isTracked }: Moment): Weighted[] {
  if (seconds < 12) return turns === 0 ? [["waiting.words.first", 3], ["waiting.words.start", 1]] : [["waiting.words.start", 1]];
  const hour = now.getHours() + now.getMinutes() / 60, day = now.getDay();
  const list: Weighted[] = [["waiting.words.calm", 10]];
  if (seconds > 40) list.push(["waiting.words.body", 4]);
  if (seconds > 600) list.push(["waiting.words.epic", 7]);
  else if (seconds > 180) list.push(["waiting.words.long", 7]);
  if (files >= 6) list.push(["waiting.words.files", 4]);
  if (turns >= 8) list.push(["waiting.words.many", 2]);
  if (isTracked) list.push(["waiting.words.tips", 1.5]);
  if (hour < 5) list.push(["waiting.words.late", 7]);
  else if (hour < 8) list.push(["waiting.words.dawn", 3]);
  else if (hour >= 11.5 && hour < 13) list.push(["waiting.words.noon", 4]);
  else if (hour >= 17 && hour < 20) list.push(["waiting.words.dusk", 3]);
  else if (hour >= 20) list.push(["waiting.words.night", 3]);
  if (day === 0 || day === 6) list.push(["waiting.words.weekend", 1]);
  else if (day === 1 && hour < 12) list.push(["waiting.words.monday", 1.5]);
  else if (day === 5 && hour >= 14) list.push(["waiting.words.friday", 1.5]);
  const festival = festivalOf(now);
  if (festival) list.push([festival, 4]);
  return list;
}

const lines = (key: Key) => t(key).split("\n").length;

export interface Line {
  key: Key;
  index: number;
}

/** One line, none of the `recent` ones as long as there is another. */
export function choose(moment: Moment, recent: Line[], random = Math.random, count: (key: Key) => number = lines): Line {
  const unsaid = (key: Key) => Array.from({ length: count(key) }, (_, index) => index)
    .filter((index) => !recent.some((line) => line.key === key && line.index === index));
  let list = choices(moment).map(([key, weight]) => ({ key, weight, left: unsaid(key) })).filter(({ left }) => left.length > 0);
  if (!list.length) list = [{ key: "waiting.words.calm", weight: 1, left: Array.from({ length: count("waiting.words.calm") }, (_, i) => i) }];
  let at = random() * list.reduce((sum, { weight }) => sum + weight, 0);
  const { key, left } = list.find(({ weight }) => (at -= weight) < 0) ?? list.at(-1)!;
  return { key, index: left[Math.floor(random() * left.length)]! };
}

/** The words of a line in the language of the app. */
export function read({ key, index }: Line, values: { count?: number; turns?: number } = {}): string {
  const all = t(key, values).split("\n");
  return all[index % all.length]!;
}

/** So long one can read a line before the next one comes. */
export const PAUSE = 18;
const REMEMBERED = 24;
const recent: Line[] = [];
const said = new Map<string, Line>();

/** When the line began that is said after so many seconds. */
const lineStart = (seconds: number): number => (seconds < 12 ? 0 : 12 + PAUSE * Math.floor((seconds - 12) / PAUSE));

/** What is said at this point of a turn. It is the same line wherever it is shown. */
export function lineAt(turn: number, moment: Moment): Line {
  const at = `${turn}:${lineStart(moment.seconds)}`;
  let line = said.get(at);
  if (!line) {
    line = choose(moment, recent);
    recent.push(line);
    if (recent.length > REMEMBERED) recent.shift();
    if (said.size > 8) said.clear();
    said.set(at, line);
  }
  return line;
}
