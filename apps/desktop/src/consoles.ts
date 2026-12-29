// The output of programs and terminals. Each one keeps its own screen, also
// while another one is shown.

import type { FitAddon } from "@xterm/addon-fit";
import type { ILink, ITheme, Terminal } from "@xterm/xterm";
import type { EditorSettings } from "./bindings/EditorSettings";
import { pauseForEditor } from "./activity";
import { compactMode, layout, useCompanion } from "./companion";
import { codeFonts, lookOf } from "./editor/look";
import { call } from "./host/api";
import { get, projectId, report, set } from "./state";
import { editor, open, pendingSourceLink } from "./editor/documents";
import { t } from "./i18n";
import { openStackFrame } from "./running";
import { isInside } from "./testing";
import { sourceLinks, terminalLine } from "./terminalLinks";
import { terminalDrew, terminalGone, terminalTyped } from "./waiting/turns";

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
    background: read("--terminal-background") || read("--code-background") || read("--editor"),
    foreground: read("--terminal-foreground") || read("--code-foreground") || read("--text"),
    cursor: read("--terminal-accent") || read("--code-accent") || read("--accent"),
    cursorAccent: read("--terminal-background") || read("--code-background") || read("--editor"),
    selectionBackground: read("--selection"),
    black: read("--ansi-black"), red: read("--ansi-red"), green: read("--ansi-green"), yellow: read("--ansi-yellow"),
    blue: read("--ansi-blue"), magenta: read("--ansi-magenta"), cyan: read("--ansi-cyan"), white: read("--ansi-white"),
    brightBlack: read("--ansi-bright-black"), brightRed: read("--ansi-bright-red"), brightGreen: read("--ansi-bright-green"),
    brightYellow: read("--ansi-bright-yellow"), brightBlue: read("--ansi-bright-blue"), brightMagenta: read("--ansi-bright-magenta"),
    brightCyan: read("--ansi-bright-cyan"), brightWhite: read("--ansi-bright-white"),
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

async function create(key: string, output: boolean, dir?: string): Promise<Console> {
  // Loaded when the first console is opened, to keep the start quick.
  const [{ Terminal }, { FitAddon }] = await Promise.all([
    import("@xterm/xterm"),
    import("@xterm/addon-fit"),
    import("@xterm/xterm/css/xterm.css"),
  ]);
  const terminal = new Terminal({
    fontFamily: codeFonts(),
    fontSize: terminalSize(lookOf()),
    lineHeight: 1.28,
    minimumContrastRatio: 4.5,
    fontWeightBold: 700,
    drawBoldTextInBrightColors: true,
    rightClickSelectsWord: false,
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
  addSourceLinks(terminal, dir);
  return console;
}

/** Stack frames, compiler messages and file locations printed by CLIs. */
function addSourceLinks(terminal: Terminal, dir?: string): void {
  terminal.registerLinkProvider({
    provideLinks(row, done) {
      const { text, range } = terminalLine(terminal.buffer.active, row);
      const links: ILink[] = [];
      for (const link of sourceLinks(text, get().project?.root ?? "", dir)) {
        const cells = range(link);
        if (row < cells.start.y || row > cells.end.y) continue;
        const { target, line } = link;
        const jump = async () => {
          const wanted = pendingSourceLink();
          const { mode } = useCompanion.getState();
          if (compactMode(mode) && (!await layout(mode === "terminal" ? "normal" : "wide") || !wanted())) return;
          pauseForEditor();
          if ("className" in target) return openStackFrame(target.className, line);
          const column = target.column - 1;
          await open({ path: target.path, libraryType: null, span: { line: line - 1, column, endColumn: column } },
            { wanted });
        };
        links.push({ text: text.slice(link.start, link.end), range: cells, activate: () => void jump().catch(report) });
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
    if (!get().runs.some((run) => run.id === id && run.state === "running")) return;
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

export const terminalConsole = (id: number) => consoles.get(terminalKey(id));

// The first prompt, terminal mode switches, or even an exit may arrive
// before the RPC response or the lazy xterm import.
let starting = 0;
const early = new Map<number, { text: string; exit?: number | null }>();

export function printTerminal(id: number, text: string): void {
  const console = terminalConsole(id);
  if (console && !console.terminal.options.disableStdin) {
    console.terminal.write(text);
    terminalDrew(id, () => console.terminal.modes.bracketedPasteMode);
  } else if (starting && early.get(id)?.exit === undefined) early.set(id, { text: ((early.get(id)?.text ?? "") + text).slice(-1024 * 1024) });
}

export async function newTerminal(path: string, command?: string): Promise<void> {
  if (command !== undefined && (!command.trim() || /[\x00-\x1f\x7f\u2028\u2029]/.test(command))) return;
  const project = projectId();
  await launchTerminal(async () => {
    const id = await call("terminal.open", { project, path, columns: 100, rows: 20 });
    // Run Anything owns a fresh PTY: never type into an existing agent, editor or shell.
    if (command && project === projectId()) {
      try { await call("terminal.write", { terminal: id, text: command + "\r" }); }
      catch (error) {
        await call("terminal.close", { terminal: id }).catch(() => {});
        throw error;
      }
    }
    return id;
  }, undefined, path);
}

let opening: { project: number; ready: Promise<void> } | undefined;

/** Enlarge the current PTY, retaining its scrollback, tabs and process. */
export async function terminalCompanion() {
  if (useCompanion.getState().mode === "terminal") { await layout("normal"); return; }
  const project = projectId();
  if (!project || useCompanion.getState().busy) return;
  await focusTerminal();
  if (project === projectId() && get().activeTerminal !== null && !get().dialog) await layout("terminal");
}

/** Brings one to the front and puts the cursor into it. */
export function showTerminal(id: number): void {
  const isOpen = get().bottom === "terminal";
  set({ bottom: "terminal", activeTerminal: id, focused: "terminal" });
  // A panel that opens takes the focus by itself.
  if (isOpen) terminalConsole(id)?.terminal.focus();
}

/** Leaves text at the prompt of a terminal, for the user to look at and send. */
export function pasteInto(id: number, text: string): boolean {
  const terminal = terminalConsole(id)?.terminal;
  if (!terminal || terminal.options.disableStdin) return false;
  // Without bracketed paste every line break would send what stands before it.
  terminal.paste(terminal.modes.bracketedPasteMode ? text : text.replace(/\s*[\r\n]+\s*/g, " "));
  showTerminal(id);
  return true;
}

/** Repeated Alt+F12 while the first shell starts shares one open request.
 * Explicitly creating a tab still starts a distinct shell. */
export async function focusTerminal(via: "command" | "shortcut" | "button" = "command"): Promise<void> {
  const { project, bottom, activeTerminal, terminals } = get();
  if (!project) return;
  if (via === "shortcut" && useCompanion.getState().mode === "terminal") {
    await layout("normal");
    return;
  }
  // A button click has already moved focus out of the panel in WebView2.
  // The keyboard shortcut focuses the open shell first if we were editing.
  if (bottom === "terminal" && (via === "button" || via === "shortcut" && document.activeElement?.closest(".terminal-panel"))) {
    set({ bottom: null, focused: "editor" });
    editor()?.focus();
    return;
  }
  if (terminals.length) return showTerminal(activeTerminal ?? terminals[0]!.id);
  if (opening?.project === project.id) return opening.ready;
  const ready = newTerminal(project.root);
  opening = { project: project.id, ready };
  try { await ready; }
  finally { if (opening?.ready === ready) opening = undefined; }
}

export async function launchTerminal(start: () => Promise<number>, title?: string, dir?: string): Promise<void> {
  const project = projectId();
  // An RPC or the lazy xterm import may finish after the user has resumed
  // editing. Keep that session available without taking their focus back.
  let background = false;
  const leave = () => { background = true; };
  const typed = (event: KeyboardEvent) => {
    if (!["F12", "Alt", "Shift", "Meta", "Control"].includes(event.key)) leave();
  };
  window.addEventListener("pointerdown", leave, true);
  window.addEventListener("keydown", typed, true);
  starting++;
  try {
    const id = await start();
    if (project !== projectId()) return;
    const console = await create(terminalKey(id), false, dir);
    const first = early.get(id);
    early.delete(id);
    if ((first?.exit !== undefined && !title) || projectId() !== project) return drop(terminalKey(id));
    // The host runs calls concurrently. Preserve the order of keystrokes.
    let writing = Promise.resolve();
    console.terminal.onData((text) => {
      terminalTyped(id, text);
      writing = writing.then(async () => {
        if (terminalConsole(id) && !console.terminal.options.disableStdin) await call("terminal.write", { terminal: id, text });
      }).catch(() => {});
    });
    console.terminal.onResize(({ cols, rows }) => {
      if (terminalConsole(id) === console && !console.terminal.options.disableStdin) {
        void call("terminal.resize", { terminal: id, columns: cols, rows }).catch(() => {});
      }
    });
    if (first?.text) console.terminal.write(first.text);
    set((s) => {
      const used = s.terminals.map((other) => Number(other.title) || 0);
      const name = title ?? String(Math.max(0, ...used) + 1);
      const terminals = [...s.terminals, { id, title: name, keepOnExit: !!title }];
      if (background || s.dialog) return { terminals, activeTerminal: s.activeTerminal ?? id };
      return { terminals, activeTerminal: id, bottom: "terminal", focused: "terminal" };
    });
    if (first?.exit !== undefined) terminalEnded(id, first.exit);
  } finally {
    window.removeEventListener("pointerdown", leave, true);
    window.removeEventListener("keydown", typed, true);
    if (--starting === 0) early.clear();
  }
}

export function terminalEnded(id: number, exit: number | null): void {
  const info = get().terminals.find((t) => t.id === id);
  if (!info) {
    if (starting) early.set(id, { text: early.get(id)?.text ?? "", exit });
    return;
  }
  if (!info.keepOnExit) return dropTerminal(id);
  terminalGone(id);
  // A failed agent launch in particular should leave a readable explanation.
  const console = terminalConsole(id);
  if (console) console.terminal.options.disableStdin = true;
  set((s) => ({ terminals: s.terminals.map((t) => t.id === id ? { ...t, exit } : t) }));
}

export function closeTerminal(id: number): void {
  if (get().terminals.some((t) => t.id === id && t.exit === undefined)) void call("terminal.close", { terminal: id }).catch(() => {});
  dropTerminal(id);
}

function dropTerminal(id: number): void {
  // Capture focus before xterm removes its textarea. A background exit must
  // leave an open dialog or another tool window alone.
  const restore = get().bottom === "terminal" && !get().dialog && document.activeElement?.closest(".terminal-panel");
  drop(terminalKey(id));
  terminalGone(id, true);
  const terminals = get().terminals.filter((other) => other.id !== id);
  if (terminals.length === get().terminals.length) return;
  set((s) => ({
    terminals,
    activeTerminal: s.activeTerminal === id ? (terminals.at(-1)?.id ?? null) : s.activeTerminal,
    bottom: terminals.length === 0 && s.bottom === "terminal" ? null : s.bottom,
  }));
  if (!terminals.length && restore) editor()?.focus();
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
  // Run output and xterm may arrive after the next command picker has
  // already taken focus. Never redirect those first keystrokes to a console.
  if (!calm && !get().dialog) console.terminal.focus();
  return () => {
    observer.disconnect();
    console.element.remove();
  };
}
