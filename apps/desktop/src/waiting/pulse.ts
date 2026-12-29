// Tells from the rhythm of a terminal alone whether an agent is at work in it.
// A command-line agent redraws its progress several times a second while it
// works, and stands still once it is done or waits for an answer. What it
// says is never read.

const SLOT = 500;
/** So many of the last half seconds have to show something. */
const WINDOW = 8;
const ENOUGH = 6;
/** What appears right after a key was pressed is what was typed. */
const ECHO = 100;
/** Longer than any pause between two redraws. */
const QUIET = 3500;
/** Work that starts so soon after Enter was asked for by it. */
const ASKED = 20_000;

/** Terminals answer questions of programs on their own, such as where the cursor is. */
const REPORT = /^\x1b(?:\[[IO]|\[<|\[\?[\d;]*\$?[cnuy]|\[[\d;]*[cRn]|\]|P)/;

export interface Stretch {
  from: number;
  to: number;
}

export class Pulse {
  private slots: number[] = [];
  private typedAt = -Infinity;
  private sentAt = -Infinity;
  private drawnAt = -Infinity;
  private from: number | null = null;

  get since(): number | null {
    return this.from;
  }

  /** Whether it is still worth looking at the clock. */
  get isIdle(): boolean {
    return this.from === null && this.slots.length === 0;
  }

  typed(now: number, text: string): void {
    if (REPORT.test(text)) return;
    this.typedAt = now;
    if (text.includes("\r")) this.sentAt = now;
    // Somebody is writing a message. The box around it is drawn again with every key.
    else if (this.from === null) this.slots = [];
  }

  /** Something appeared. Says whether that means that work is under way now. */
  drew(now: number): boolean {
    if (now - this.typedAt < ECHO) return false;
    this.drawnAt = now;
    const slot = Math.floor(now / SLOT);
    if (this.slots.at(-1) !== slot) this.slots.push(slot);
    while (this.slots[0]! <= slot - WINDOW) this.slots.shift();
    if (this.from !== null || this.slots.length < ENOUGH) return false;
    this.from = now - this.sentAt < ASKED ? this.sentAt : this.slots[0]! * SLOT;
    return true;
  }

  /** The stretch of work that has just ended, if it has. */
  rest(now: number): Stretch | null {
    if (now - this.drawnAt < QUIET) return null;
    this.slots = [];
    if (this.from === null) return null;
    const stretch = { from: this.from, to: this.drawnAt };
    this.from = null;
    return stretch;
  }

  /** The program is gone. */
  end(): Stretch | null {
    const { from, drawnAt } = this;
    this.slots = [];
    this.from = null;
    return from === null ? null : { from, to: drawnAt };
  }
}
