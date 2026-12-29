import { expect, test } from "vitest";
import { Pulse } from "./pulse";

/** Redraws every `gap` milliseconds, as a spinner does. */
function spin(pulse: Pulse, from: number, length: number, gap = 120): number | null {
  for (let now = from; now < from + length; now += gap) if (pulse.drew(now)) return now;
  return null;
}

test("an agent is at work after a few seconds of steady redraws, from the moment it was asked", () => {
  const pulse = new Pulse();
  pulse.typed(9_000, "f");
  pulse.typed(10_000, "\r");
  const noticed = spin(pulse, 10_200, 8_000)!;
  expect(noticed - 10_000).toBeLessThan(3_500);
  expect(pulse.since).toBe(10_000);
});

test("it is quiet once nothing has moved for a while, and work ended with the last redraw", () => {
  const pulse = new Pulse();
  spin(pulse, 50_000, 5_000);
  expect(pulse.since).toBe(50_000);
  for (let now = 55_000; now < 80_000; now += 100) pulse.drew(now);
  expect(pulse.rest(82_000)).toBeNull();
  expect(pulse.rest(83_600)).toEqual({ from: 50_000, to: 79_900 });
  expect(pulse.since).toBeNull();
  expect(pulse.rest(99_000)).toBeNull();
  expect(pulse.isIdle).toBe(true);
});

test("typing a message, a short command and a clock that ticks are not work", () => {
  const typing = new Pulse();
  for (let now = 0; now < 20_000; now += 180) {
    typing.typed(now, "a");
    expect(typing.drew(now + 30)).toBe(false);
    // A slow program draws the box after the echo window.
    expect(typing.drew(now + 130)).toBe(false);
  }
  const command = new Pulse();
  command.typed(0, "\r");
  expect(spin(command, 50, 1_500, 20)).toBeNull();
  const clock = new Pulse();
  expect(spin(clock, 0, 60_000, 1_000)).toBeNull();
});

test("what a terminal answers on its own does not count as a key", () => {
  const pulse = new Pulse();
  spin(pulse, 0, 2_000);
  for (const report of ["\x1b[I", "\x1b[O", "\x1b[<35;10;4M", "\x1b[12;40R", "\x1b[?1;2c", "\x1b[?2026;2$y"]) pulse.typed(2_050, report);
  expect(spin(pulse, 2_100, 2_000)).not.toBeNull();
});

test("a program that ends takes its work with it", () => {
  const pulse = new Pulse();
  spin(pulse, 1_000, 5_000);
  pulse.drew(9_000);
  expect(pulse.end()).toEqual({ from: 1_000, to: 9_000 });
  expect(pulse.end()).toBeNull();
});
