// The output of programs and terminals. Each one keeps its own screen, also
// while another one is shown.

import type { FitAddon } from "@xterm/addon-fit";
import type { ILink, ITheme, Terminal } from "@xterm/xterm";
import type { EditorSettings } from "./bindings/EditorSettings";
import { codeFonts, lookOf } from "./editor/look";
import { call } from "./host/api";
import { get, projectId, report, set } from "./state";
import { open } from "./editor/documents";
import { t } from "./i18n";
import { openStackFrame } from "./running";
import { isInside } from "./testing";

interface Piece {
  piece: number;
  node: number;
  text: string;
}

interface Console {
  terminal: Terminal;
  fit: FitAddon;
  element: HTMLDivElement;
  opened: boolean;
  /** For tests: only what this one has printed is shown. 0 stands for everything. */
  node: number;
  /** What arrives while the output so far is still on its way. */
  waiting: Piece[] | null;
  /** Shows its start and not its end, also when its size changes. */
  fromTop: boolean;
}

const consoles = new Map<string, Console>();

const runKey = (id: number) => `run:${id}`;
const terminalKey = (id: number) => `terminal:${id}`;

function colours(): ITheme {
  const style = getComputedStyle(document.documentElement);
  const read = (name: string) => style.getPropertyValue(name).trim();
  return {
    background: read("--editor"), foreground: read("--text"), cursor: read("--accent"),
    selectionBackground: read("--selection"),
    black: read("--ansi-black"), red: read("--ansi-red"), green: read("--ansi-green"), yellow: read("--ansi-yellow"),
    blue: read("--ansi-blue"), magenta: read("--ansi-magenta"), cyan: read("--ansi-cyan"), white: read("--ansi-white"),
    brightBlack: read("--ansi-bright-black"), brightRed: read("--ansi-red"), brightGreen: read("--ansi-green"),
    brightYellow: read("--ansi-yellow"), brightBlue: read("--ansi-blue"), brightMagenta: read("--ansi-magenta"),
    brightCyan: read("--ansi-cyan"), brightWhite: read("--ansi-bright-white"),
  };
}

export const recolour = () => consoles.forEach((c) => (c.terminal.options.theme = colours()));

/** Terminals use the font of the editor, a little smaller. */
const terminalSize = (look: EditorSettings) => Math.max(8, look.fontSize - 0.5);

export function refont(look: EditorSettings): void {
  for (const c of consoles.values()) {
    c.terminal.options.fontFamily = codeFonts(look);
    c.terminal.options.fontSize = terminalSize(look);
    if (c.opened && c.element.clientWidth > 0 && c.element.clientHeight > 0) c.fit.fit();
  }
}

async function create(key: string, output: boolean): Promise<Console> {
  // Loaded when the first console is opened, to keep the start quick.
  const [{ Terminal }, { FitAddon }] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit")]);
  const terminal = new Terminal({
    fontFamily: codeFonts(),
    fontSize: terminalSize(lookOf()),
    lineHeight: 1.25,
    scrollback: 20000,
    tabStopWidth: output ? 4 : 8,
    convertEol: output,
    cursorBlink: !output,
    cursorStyle: output ? "bar" : "block",
    cursorInactiveStyle: "none",
    macOptionIsMeta: true,
    theme: colours(),
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  const element = document.createElement("div");
  element.className = "console";
  const console: Console = { terminal, fit, element, opened: false, node: 0, waiting: null, fromTop: false };
  consoles.set(key, console);
  addSourceLinks(terminal);
  return console;
}

/** Makes `at com.acme.Order.pay(Order.java:42)` and Maven's messages clickable. */
function addSourceLinks(terminal: Terminal): void {
  terminal.registerLinkProvider({
    provideLinks(row, done) {
      const text = terminal.buffer.active.getLine(row - 1)?.translateToString(true) ?? "";
      const links: ILink[] = [];
      const add = (start: number, length: number, activate: () => Promise<void>) =>
        links.push({
          text: text.slice(start, start + length),
          range: { start: { x: start + 1, y: row }, end: { x: start + length, y: row } },
          activate: () => void activate().catch(report),
        });
      for (const m of text.matchAll(/([\w$.]+)\.[\w$<>]+\(([\w$]+\.java):(\d+)\)/g)) {
        const place = `${m[2]}:${m[3]}`;
        add(m.index + m[0].lastIndexOf(place), place.length, () => openStackFrame(m[1] ?? "", Number(m[3])));
      }
      for (const m of text.matchAll(/((?:\/|[A-Z]:\\)[^\s:]+\.java):\[?(\d+)(?:,(\d+)\])?/g)) {
        const column = Number(m[3] ?? 1) - 1;
        const span = { line: Number(m[2]) - 1, column, endColumn: column };
        add(m.index, m[0].length, () => open({ path: m[1] ?? "", libraryType: null, span }));
      }
      done(links);
    },
  });
}

/** The console of a run, with the output of one of its tests or of all. */
export async function runConsole(id: number, node = 0): Promise<Console> {
  const known = consoles.get(runKey(id));
  if (known && known.node === node) return known;
  if (known) {
    known.terminal.reset();
    await load(known, id, node);
    return known;
  }
  const console = await create(runKey(id), true);
  console.terminal.onData((text) => {
    // A pipe does not echo, so the console does.
    const typed = text === "\r" ? "\n" : text;
    console.terminal.write(typed);
    void call("run.input", { run: id, text: typed }).catch(() => {});
  });
  await load(console, id, node);
  return console;
}

async function load(console: Console, run: number, node: number): Promise<void> {
  const waiting: Piece[] = [];
  Object.assign(console, { node, waiting, fromTop: false });
  const { text, next } = await call("run.output", { run, node });
  // Meanwhile somebody may have chosen another test.
  if (console.waiting !== waiting) return;
  console.waiting = null;
  const isOver = get().runs.find((r) => r.id === run)?.state === "exited";
  if (text === "" && node !== 0 && isOver && waiting.length === 0) console.terminal.write(`\u001b[2m${t("tests.noOutput")}\u001b[0m`);
  else console.terminal.write(text);
  // What went wrong is said at the start, and followed by where.
  console.fromTop = node !== 0 && isOver;
  if (console.fromTop) console.terminal.write("", () => console.terminal.scrollToTop());
  for (const piece of waiting) if (piece.piece >= next) print(console, run, piece);
}

function print(console: Console, run: number, { node, text }: Piece): void {
  if (console.node === 0 || isInside(run, node, console.node)) console.terminal.write(text);
}

export function printRun(id: number, piece: Piece): void {
  const console = consoles.get(runKey(id));
  if (console?.waiting) console.waiting.push(piece);
  else if (console) print(console, id, piece);
}

export const printTerminal = (id: number, text: string) => consoles.get(terminalKey(id))?.terminal.write(text);
export const terminalConsole = (id: number) => consoles.get(terminalKey(id));

export async function newTerminal(path: string): Promise<void> {
  const id = await call("terminal.open", { project: projectId(), path, columns: 100, rows: 20 });
  const console = await create(terminalKey(id), false);
  console.terminal.onData((text) => void call("terminal.write", { terminal: id, text }).catch(() => {}));
  console.terminal.onResize(({ cols, rows }) => void call("terminal.resize", { terminal: id, columns: cols, rows }).catch(() => {}));
  set((s) => {
    const used = s.terminals.map((other) => Number(/\d+/.exec(other.title)?.[0] ?? 0));
    const number = Math.max(0, ...used) + 1;
    return { terminals: [...s.terminals, { id, title: String(number) }], activeTerminal: id, bottom: "terminal" };
  });
}

export function closeTerminal(id: number): void {
  void call("terminal.close", { terminal: id }).catch(() => {});
  dropTerminal(id);
}

export function dropTerminal(id: number): void {
  drop(terminalKey(id));
  const terminals = get().terminals.filter((other) => other.id !== id);
  if (terminals.length === get().terminals.length) return;
  set((s) => ({
    terminals,
    activeTerminal: s.activeTerminal === id ? (terminals.at(-1)?.id ?? null) : s.activeTerminal,
    bottom: terminals.length === 0 && s.bottom === "terminal" ? null : s.bottom,
  }));
}

export const dropRun = (id: number) => drop(runKey(id));

function drop(key: string): void {
  consoles.get(key)?.terminal.dispose();
  consoles.delete(key);
}

export function dropAll(): void {
  for (const key of [...consoles.keys()]) drop(key);
}

/** Puts a console on the screen and keeps its size right. */
export function mount(console: Console, into: HTMLElement, calm = false): () => void {
  into.append(console.element);
  if (!console.opened) {
    console.terminal.open(console.element);
    console.opened = true;
  }
  const resize = () => {
    if (into.clientWidth > 0 && into.clientHeight > 0) console.fit.fit();
    if (console.fromTop) console.terminal.scrollToTop();
  };
  const observer = new ResizeObserver(resize);
  observer.observe(into);
  resize();
  if (!calm) console.terminal.focus();
  return () => {
    observer.disconnect();
    console.element.remove();
  };
}
