import { expect, test } from "vitest";
import { choices, choose, festivalOf, type Line, type Moment } from "./words";

const noonOnTuesday = new Date(2026, 11, 22, 10, 0);
const moment = (more: Partial<Moment> = {}): Moment => ({ now: noonOnTuesday, seconds: 60, files: 0, turns: 3, isTracked: false, ...more });
const keys = (more: Partial<Moment>) => choices(moment(more)).map(([key]) => key);
const at = (day: number, hour: number) => new Date(2026, 11, day, hour, 0);

test("only says what fits the moment", () => {
  expect(keys({ seconds: 3 })).toEqual(["waiting.words.start"]);
  expect(keys({ seconds: 3, turns: 0 })).toContain("waiting.words.first");
  expect(keys({})).toEqual(["waiting.words.calm", "waiting.words.body"]);
  expect(keys({ seconds: 200 })).toContain("waiting.words.long");
  expect(keys({ seconds: 700 })).toContain("waiting.words.epic");
  expect(keys({ seconds: 700 })).not.toContain("waiting.words.long");
  expect(keys({ files: 6 })).toContain("waiting.words.files");
  expect(keys({ isTracked: true })).toContain("waiting.words.tips");
  expect(keys({ now: at(22, 2) })).toContain("waiting.words.late");
  expect(keys({ now: at(22, 12) })).toContain("waiting.words.noon");
  expect(keys({ now: at(21, 9) })).toContain("waiting.words.monday");
  expect(keys({ now: at(18, 15) })).toContain("waiting.words.friday");
  expect(keys({ now: at(20, 15) })).toContain("waiting.words.weekend");
});

test("knows the days that have their own words, also those of the Chinese calendar", () => {
  expect(festivalOf(new Date(2026, 11, 25))).toBe("waiting.day.christmas");
  expect(festivalOf(new Date(2026, 9, 24))).toBe("waiting.day.coders");
  expect(festivalOf(new Date(2026, 0, 1))).toBe("waiting.day.newyear");
  expect(festivalOf(new Date(2026, 1, 17))).toBe("waiting.day.spring");
  expect(festivalOf(new Date(2026, 5, 19))).toBe("waiting.day.dragonboat");
  expect(festivalOf(new Date(2026, 8, 25))).toBe("waiting.day.moon");
  expect(festivalOf(noonOnTuesday)).toBeNull();
});

test("does not repeat itself while there is something else to say", () => {
  let state = 7;
  const random = () => (state = (state * 16807) % 2147483647) / 2147483647;
  const recent: Line[] = [];
  for (let i = 0; i < 9; i++) {
    const line = choose(moment(), recent, random, () => 5);
    expect(recent).not.toContainEqual(line);
    recent.push(line);
  }
  // Everything has been said by then.
  for (let i = 0; i < 5; i++) recent.push({ key: "waiting.words.calm", index: i }, { key: "waiting.words.body", index: i });
  expect(choose(moment(), recent, random, () => 5).key).toBe("waiting.words.calm");
});
