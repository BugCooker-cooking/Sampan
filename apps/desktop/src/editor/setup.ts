// The editor for one file.

import { closeBrackets, closeBracketsKeymap, completionKeymap } from "@codemirror/autocomplete";
import { copyLineDown, defaultKeymap, deleteLine, history, historyField, historyKeymap, indentWithTab, moveLineDown, moveLineUp, toggleComment } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput, indentUnit } from "@codemirror/language";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { EditorState, type Extension } from "@codemirror/state";
import {
  drawSelection, dropCursor, EditorView, highlightActiveLine, highlightActiveLineGutter, highlightSpecialChars,
  keymap, lineNumbers, rectangularSelection,
} from "@codemirror/view";
import { t } from "../i18n";
import { undoRefactoring } from "../refactoring";
import { set, type Tab } from "../state";
import { blameSupport } from "./blame";
import { changeBars } from "./changes";
import { conflictSupport } from "./conflicts";
import { debugSupport } from "./debug";
import { changed, isFromDisk, isRewriting } from "./documents";
import { configSupport, isConfig } from "./config";
import { escapedCharacters } from "./escapes";
import { javaSupport, xmlSupport } from "./java";
import { indentGuides } from "./guides";
import { whitespace } from "./look";
import { isJava } from "./languages";
import { problemsFor } from "./problems";
import { theme } from "./theme";

function follow(tab: Tab): Extension {
  return EditorView.updateListener.of((update) => {
    if (update.docChanged && !update.transactions.every(isFromDisk)) changed(tab.id);
    if (update.docChanged || update.selectionSet || update.startState !== update.state) {
      const head = update.state.selection.main.head;
      const line = update.state.doc.lineAt(head);
      set({ cursor: { line: line.number, column: head - line.from + 1 } });
    }
  });
}

const chevron = (path: string) =>
  `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="${path}"/></svg>`;

/** The arrows that fold code. Those of open blocks only show while the mouse is near, those of folded ones always. */
const folding = foldGutter({
  markerDOM: (open) => {
    const marker = document.createElement("span");
    marker.className = `fold-marker ${open ? "open" : "folded"}`;
    marker.title = t(open ? "editor.fold" : "editor.unfold");
    marker.innerHTML = chevron(open ? "m6 9 6 6 6-6" : "m9 18 6-6-6-6");
    return marker;
  },
});

/** Two or four spaces, or tabs: whatever the file uses already. */
function indentation(text: string): string {
  const first = /^(\t| {2,8})\S/m.exec(text)?.[1];
  if (first === "\t") return "\t";
  return first && first.length < 4 ? "  " : "    ";
}

const phrases = () => EditorState.phrases.of({ "$ unchanged lines": t("diff.unchanged") });

/** For a text that is neither a file nor code. */
export const readingLook: Extension = [highlightSpecialChars(), drawSelection(), EditorState.tabSize.of(4), phrases(), theme];

/** An older version of a file. It can only be read, and belongs to no tab. */
export const readingExtensions = (text: string, language: Extension): Extension => [
  lineNumbers(),
  highlightSpecialChars(),
  drawSelection(),
  indentUnit.of(indentation(text)),
  EditorState.tabSize.of(4),
  bracketMatching(),
  highlightSelectionMatches({ minSelectionLength: 2 }),
  search({ top: true }),
  language,
  keymap.of([...searchKeymap, ...defaultKeymap]),
  EditorState.readOnly.of(true),
  phrases(),
  theme,
];

/** Takes over what can be undone from an earlier state. */
export const withHistoryOf = (state: EditorState): Extension => {
  const past: unknown = state.field(historyField, false);
  return past ? historyField.init(() => past) : [];
};

export function extensionsFor(tab: Tab, text: string, language: Extension): Extension {
  if (tab.comparison && tab.comparison.right.kind !== "file") return [readingExtensions(text, language), follow(tab)];
  return [
    tab.comparison || tab.libraryType ? [] : [blameSupport, conflictSupport],
    isJava(tab.path, tab.libraryType) ? debugSupport(tab) : lineNumbers(),
    // The other side would not fold with it, and shows what has changed.
    tab.comparison ? [] : folding,
    tab.comparison || tab.libraryType ? [] : changeBars(tab),
    highlightSpecialChars(),
    whitespace,
    indentGuides,
    history(),
    drawSelection(),
    dropCursor(),
    EditorState.allowMultipleSelections.of(true),
    indentOnInput(),
    indentUnit.of(indentation(text)),
    EditorState.tabSize.of(4),
    bracketMatching(),
    closeBrackets(),
    rectangularSelection(),
    highlightActiveLine(),
    highlightActiveLineGutter(),
    highlightSelectionMatches({ minSelectionLength: 2 }),
    search({ top: true }),
    language,
    isJava(tab.path, tab.libraryType) ? javaSupport(tab)
    : tab.path.endsWith(".xml") ? xmlSupport(tab)
    : isConfig(tab.path) && !tab.libraryType ? configSupport(tab)
    : [],
    tab.path.endsWith(".properties") ? escapedCharacters : [],
    problemsFor(tab),
    keymap.of([
      { key: "Mod-/", run: toggleComment },
      { key: "Mod-d", run: copyLineDown },
      { mac: "Cmd-Backspace", win: "Ctrl-y", linux: "Ctrl-y", run: deleteLine },
      { key: "Alt-Shift-ArrowUp", run: moveLineUp },
      { key: "Alt-Shift-ArrowDown", run: moveLineDown },
      ...closeBracketsKeymap,
      ...completionKeymap,
      ...searchKeymap.filter((binding) => binding.key !== "Mod-d" && binding.key !== "Mod-Shift-l"),
      { key: "Mod-z", run: undoRefactoring },
      ...historyKeymap,
      ...foldKeymap,
      ...defaultKeymap.filter((binding) => binding.key !== "Mod-Enter"),
      indentWithTab,
    ]),
    EditorState.readOnly.of(tab.readOnly),
    // For the moment in which the host writes the files, nobody else does.
    EditorState.changeFilter.of((tr) => !isRewriting() || isFromDisk(tr)),
    phrases(),
    theme,
    follow(tab),
  ];
}
