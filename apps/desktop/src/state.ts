// The state of the user interface. What belongs to the project lives in the
// host; this is what is on the screen.

import type { ReactNode } from "react";
import { create } from "zustand";
import { explain } from "./i18n";
import type { AppInfo } from "./bindings/AppInfo";
import type { ClassMembers } from "./bindings/ClassMembers";
import type { CodeChange } from "./bindings/CodeChange";
import type { Configurations } from "./bindings/Configurations";
import type { Generated } from "./bindings/Generated";
import type { LineEnds } from "./bindings/LineEnds";
import type { Location } from "./bindings/Location";
import type { Problem } from "./bindings/Problem";
import type { ProjectStatus } from "./bindings/ProjectStatus";
import type { RenameStart } from "./bindings/RenameStart";
import type { RunInfo } from "./bindings/RunInfo";
import type { RunKind } from "./bindings/RunKind";
import type { RunTarget } from "./bindings/RunTarget";
import type { SearchScope } from "./bindings/SearchScope";
import type { Settings } from "./bindings/Settings";
import type { SyntaxIssue } from "./bindings/SyntaxIssue";
import type { TestProposal } from "./bindings/TestProposal";
import type { TextMatch } from "./bindings/TextMatch";
import type { TextQuery } from "./bindings/TextQuery";

/** One side of a comparison: the file on the disk, as it was once, or none. */
export type Version = { kind: "file"; label: string } | { kind: "revision"; at: string; path: string; label: string } | { kind: "nothing"; label: string };

/** Two versions of a file next to each other. */
export interface Comparison {
  repo: string;
  left: Version;
  right: Version;
}

export interface Tab {
  /** The path, `library:` and the type for library code, or `compare:` and the versions. */
  id: string;
  path: string;
  libraryType: string | null;
  title: string;
  readOnly: boolean;
  encoding: string;
  lineEnds: LineEnds;
  version: string;
  /** Library code of which only the declarations are known. */
  noSource: boolean;
  dirty: boolean;
  trouble: "conflict" | "deleted" | null;
  comparison: Comparison | null;
  /** The next thing one only looks at takes its place. */
  preview: boolean;
  /** Shows the resource bundle of the file in place of its text. */
  bundle?: boolean;
}

export type LeftPanel = "project" | "commit" | "structure";
export type BottomPanel = "run" | "debug" | "problems" | "find" | "terminal" | "git";

export interface Terminal {
  id: number;
  title: string;
}

export interface MenuItem {
  label: string;
  /** Before the label. */
  icon?: ReactNode;
  /** Marks the one that is chosen now. */
  checked?: boolean;
  hint?: string;
  /** The action whose shortcut does the same. */
  action?: string;
  run: () => void;
  separated?: boolean;
  disabled?: boolean;
}

/** Something to choose in a list beside the code. */
export interface Pick {
  label: string;
  /** Says more, after the label. */
  detail?: string;
  /** The action whose shortcut does the same. */
  action?: string;
  icon?: "fix" | "idea" | "code" | "refactor";
  /** The label is code. */
  code?: boolean;
  separated?: boolean;
  /** What it does to the code, shown beside the list. */
  change?: CodeChange;
  /** While it is the chosen one. */
  onChoose?: () => void;
  run: () => unknown;
}

/** Tests that were run, and can be run again like a program. */
/** One question of a form. */
export interface Field {
  name: string;
  label: string;
  value: string | boolean;
  hint?: string;
  optional?: boolean;
  /** Says what is wrong with an answer. */
  check?: (value: string) => string | null;
}

export type Answers = Record<string, string | boolean>;

export interface Choice {
  id: string;
  label: string;
  look?: "primary" | "danger";
}

export type Dialog =
  | { kind: "search"; scope: SearchScope | "actions" }
  | { kind: "settings" }
  | { kind: "recentFiles" }
  | { kind: "structure" }
  | { kind: "locations"; title: string; locations: Location[]; extra?: { label: string; run: () => void } }
  /** `focus`: the configuration to show. `add`: one of this kind is made. */
  | { kind: "configurations"; focus?: string | null; add?: RunKind }
  | { kind: "newTest"; path: string; proposal: TestProposal }
  | { kind: "folder"; title: string; done: (path: string) => void }
  | { kind: "prompt"; title: string; value: string; select?: number; done: (value: string) => void }
  | { kind: "confirm"; title: string; done: () => void }
  | { kind: "choice"; title: string; text?: string; details?: string; choices: Choice[]; done: (id: string) => void }
  | { kind: "form"; title: string; text?: string; fields: Field[]; accept: string; done: (answers: Answers) => void }
  | { kind: "rename"; start: RenameStart; x: number; y: number }
  | { kind: "push"; repo: string }
  | { kind: "clone" }
  | { kind: "menu"; x: number; y: number; items: MenuItem[] }
  /** `base`: the text the changes of the items are for. `onClose` runs however it closes. */
  | { kind: "pick"; x: number; y: number; title?: string; items: Pick[]; base?: { path: string; text: string }; onClose?: () => void }
  | { kind: "members"; what: Generated; members: ClassMembers; done: (chosen: string[]) => void }
  | { kind: "breakpoint"; id: number; x: number; y: number }
  | { kind: "breakpoints"; id: number | null }
  | { kind: "attach" }
  | { kind: "text"; title: string; text: string };

export interface Toast {
  id: number;
  text: string;
  bad: boolean;
  /** Something one may want to do now. */
  offer: { label: string; run: () => void } | null;
  /** What it is about. News make older news about the same thing pointless. */
  topic: string;
}

export interface State {
  info: AppInfo | null;
  settings: Settings;
  project: ProjectStatus | null;
  /** Counts up when files appear or vanish, to list folders again. */
  filesVersion: number;
  left: LeftPanel | null;
  bottom: BottomPanel | null;
  maven: boolean;
  tabs: Tab[];
  active: string | null;
  /** The tabs in the order they were used, newest first. */
  recentTabs: string[];
  cursor: { line: number; column: number };
  syntax: Record<string, SyntaxIssue[]>;
  problems: Problem[];
  building: boolean;
  /** The classes with a main method. */
  targets: RunTarget[];
  /** The run configurations, and the one the run button starts. */
  configurations: Configurations;
  runs: RunInfo[];
  activeRun: number | null;
  terminals: Terminal[];
  activeTerminal: number | null;
  find: {
    query: TextQuery;
    /** Set when the list shows usages and not a text search. */
    usagesOf: string | null;
    matches: TextMatch[];
    truncated: boolean;
    searched: boolean;
  };
  dialog: Dialog | null;
  download: { received: number; total: number | null } | null;
  toasts: Toast[];
}

const emptySettings: Settings = {
  theme: "", language: "", jdks: [], recent: [], projects: {},
  editor: { font: "", fontSize: 13, lineHeight: 1.6, ligatures: false, wrap: false, whitespace: false, guides: true },
  maven: { userSettings: null, localRepository: null, offline: false, updateSnapshots: false, skipTests: false, threads: "", vmOptions: "" },
  gradle: { userHome: null, offline: false, arguments: "", vmOptions: "" },
};

/** What is reset when another project is opened. */
const fresh = {
  filesVersion: 0,
  tabs: [],
  active: null,
  recentTabs: [],
  cursor: { line: 1, column: 1 },
  syntax: {},
  problems: [],
  building: false,
  targets: [],
  configurations: { list: [], selected: null },
  runs: [],
  activeRun: null,
  terminals: [],
  activeTerminal: null,
  find: {
    query: { text: "", caseSensitive: false, wholeWord: false, regex: false, extensions: "" },
    usagesOf: null,
    matches: [],
    truncated: false,
    searched: false,
  },
  dialog: null,
} satisfies Partial<State>;

export const useStore = create<State>()(() => ({
  info: null,
  settings: emptySettings,
  project: null,
  left: "project",
  bottom: null,
  maven: false,
  download: null,
  toasts: [],
  ...fresh,
}));

export const get = useStore.getState;
export const set = useStore.setState;

export const resetProject = (project: ProjectStatus | null) => set({ ...fresh, project, bottom: null, maven: false });

export const projectId = (): number => get().project?.id ?? 0;

export const changeTab = (id: string, change: Partial<Tab>) =>
  set((s) => ({ tabs: s.tabs.map((tab) => (tab.id === id ? { ...tab, ...change } : tab)) }));

let nextToast = 0;

export function toast(text: string, bad = false, offer: Toast["offer"] = null, topic = text): void {
  const id = ++nextToast;
  set((s) => ({ toasts: [...s.toasts.filter((old) => old.topic !== topic).slice(-3), { id, text, bad, offer, topic }] }));
  setTimeout(() => dismissToast(id), bad || offer ? 9000 : 4000);
}

export const dismissToast = (id: number) => set((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));

/** Shows what went wrong instead of letting it disappear. */
export const report = (e: unknown) => toast(explain(e), true);

/** Opens a dialog and waits for its answer. `null` if it is closed without one. */
export function ask<T>(make: (done: (answer: T) => void) => Dialog): Promise<T | null> {
  return new Promise((resolve) => {
    const dialog = make(resolve);
    const unsubscribe = useStore.subscribe((s) => {
      if (s.dialog === dialog) return;
      unsubscribe();
      // Dialogs close before they say what was answered.
      queueMicrotask(() => resolve(null));
    });
    set({ dialog });
  });
}
