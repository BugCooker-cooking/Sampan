// Who has written which line, next to the line numbers.

import { type Extension, RangeSet, StateEffect, StateField, type Text } from "@codemirror/state";
import { type EditorView, gutter, GutterMarker, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { GitBlame } from "../bindings/GitBlame";
import type { GitBlameCommit } from "../bindings/GitBlameCommit";
import { exactly, when } from "../dates";
import { repositoryOf, short, showLog, useGit } from "../git";
import { call } from "../host/api";
import { relativePath } from "../host/platform";
import { t } from "../i18n";
import { projectId, report, toast } from "../state";
import { activeTab, editor, isFromDisk } from "./documents";

class Author extends GutterMarker {
  constructor(
    readonly commit: GitBlameCommit,
    /** From 0 for the oldest to 1 for the newest. */
    private readonly age: number,
    private readonly isFirst: boolean,
  ) {
    super();
  }

  override eq(other: Author): boolean {
    return other.commit.id === this.commit.id && other.isFirst === this.isFirst && other.age === this.age;
  }

  override toDOM(): Node {
    const { id, author, time, subject } = this.commit;
    const line = document.createElement("div");
    line.className = "blame";
    line.style.setProperty("--age", String(this.age));
    if (!id) return line;
    line.title = `${short(id)}  ${author}\n${exactly(time)}\n\n${subject}`;
    if (!this.isFirst) return line;
    const name = line.appendChild(document.createElement("span"));
    name.textContent = author;
    const date = line.appendChild(document.createElement("time"));
    date.textContent = when(time, t).split(" ")[0] ?? "";
    return line;
  }
}

type Marks = RangeSet<GutterMarker>;

function marksOf(doc: Text, { commits, lines }: GitBlame): Marks {
  const times = [...new Set(commits.filter((c) => c.id).map((c) => c.time))].sort((a, b) => a - b);
  const age = (time: number) => (times.length < 2 ? 1 : times.indexOf(time) / (times.length - 1));
  const marks = lines.slice(0, doc.lines).flatMap((index, i) => {
    const commit = commits[index];
    return commit ? [new Author(commit, commit.id ? age(commit.time) : 0, lines[i - 1] !== index).range(doc.line(i + 1).from)] : [];
  });
  return RangeSet.of(marks);
}

interface Authors {
  /** The commit that was checked out when git was asked. `null` while nothing is shown. */
  head: string | null;
  marks: Marks;
}

const nobody: Authors = { head: null, marks: RangeSet.empty };
const setAuthors = StateEffect.define<Authors>();

const authors = StateField.define<Authors>({
  create: () => nobody,
  update(now, tr) {
    for (const effect of tr.effects) if (effect.is(setAuthors)) return effect.value;
    return tr.docChanged ? { ...now, marks: now.marks.map(tr.changes) } : now;
  },
});

async function ask(view: EditorView): Promise<void> {
  const tab = activeTab();
  const repo = tab && repositoryOf(tab.path);
  if (!tab || !repo) return;
  const { doc } = view.state;
  const { encoding, lineEnds } = tab;
  const head = repo.status.commit ?? "";
  const blame = await call("git.blame", { project: projectId(), repo: repo.root, path: relativePath(repo.root, tab.path), text: doc.toString(), encoding, lineEnds });
  if (editor() !== view) return;
  // The file has changed while git was looking at it.
  if (view.state.doc !== doc) return ask(view);
  view.dispatch({ effects: setAuthors.of({ head, marks: marksOf(doc, blame) }) });
}

/** Asks again when the answer can be a different one. */
const keepUp = ViewPlugin.define((view) => {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const again = () => {
    clearTimeout(timer);
    timer = setTimeout(() => editor() === view && view.state.field(authors).head !== null && void ask(view).catch(report), 150);
  };
  const look = () => {
    const tab = activeTab();
    const { head } = view.state.field(authors);
    if (head !== null && tab && repositoryOf(tab.path)?.status.commit !== head) again();
  };
  queueMicrotask(look);
  const unsubscribe = useGit.subscribe((now, then) => void (now.state !== then.state && look()));
  return {
    update: (update: ViewUpdate) => void (update.transactions.some(isFromDisk) && again()),
    destroy() {
      clearTimeout(timer);
      unsubscribe();
    },
  };
});

export const blameSupport: Extension = [
  authors,
  keepUp,
  gutter({
    class: "cm-blame-gutter",
    markers: (view) => view.state.field(authors).marks,
    domEventHandlers: {
      mousedown(view, line) {
        const marks: GutterMarker[] = [];
        view.state.field(authors).marks.between(line.from, line.from, (_from, _to, mark) => void marks.push(mark));
        const author = marks.find((mark) => mark instanceof Author);
        const tab = activeTab();
        const repo = tab && repositoryOf(tab.path);
        if (repo && author?.commit.id) showLog(repo.root, { selected: author.commit.id });
        return author !== undefined;
      },
    },
  }),
];

export const hasBlame = (): boolean => (editor()?.state.field(authors, false)?.head ?? null) !== null;

/** Shows who has written the lines of the active file, or hides it again. */
export async function toggleBlame(): Promise<void> {
  const [tab, view] = [activeTab(), editor()];
  if (!tab || !view || tab.libraryType || tab.comparison) return;
  if (hasBlame()) return view.dispatch({ effects: setAuthors.of(nobody) });
  if (!repositoryOf(tab.path)) return toast(t("git.notInRepository"), true);
  await ask(view);
}
