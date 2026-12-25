# From opening a project to verifying changes

[中文](workbench.md) · [Home](../README.en.md)

Find an action by name with ⌘⇧A on macOS or Ctrl+Shift+A on Windows. In Settings → Keymap, click a binding to change it. The editor shows conflicts and lets you restore individual defaults.

## Work on multiple projects

In the desktop app, click the project name in the top left and choose **Open Project in New Window…** or a recent project. **New Window** opens a separate welcome screen where you can select a folder or clone a repository. Both commands are available in Find Action and can be assigned shortcuts.

Open projects appear above recent ones, marked **Switch Window**. Opening the same folder again focuses its window, even if several folders have the same name. Each window has its own editors, splits, terminals, runs and debugger. Close Project returns just that window to the welcome screen; closing a window leaves the others running. Appearance, key bindings and recent projects are shared.

## Choose a colour scheme

Open **Settings → Appearance** (Ctrl+Alt+S on Windows or ⌘, on macOS), choose Light or Dark and select a colour card. **Dark → Pure black** sets the title bar, project tree, editor and terminal backgrounds to `#000000`. Each mode remembers its own scheme. Choose **System** to switch between them automatically, or **Edit colours** to adjust individual syntax and terminal colours.

## Keep two sources in view

Use the buttons at the end of the tab bar to show the same file side by side or stacked. Each pane has its own selection and scroll position. Edits appear in both panes and the file is saved once. To compare different files, open both, right-click a tab and choose **Split Right** or **Split Down**.

Hover over a pane or its tab bar and **press Shift twice** to search there. You do not need to click first. The search box shows where the file will open. A tab in the other pane stays open; a tab in the chosen pane is reused. With the pointer outside both panes, the focused pane is used.

For example, search for `Order.java` to return to that pane’s last position in the file, or `Order` to jump to the class declaration. To compare a specific line, enter `Order.java:120`.

Each pane has its own tab bar. Drag a tab to reorder it, or drop it on the other tab bar or editor to move it. Hold Ctrl (Option on macOS) while dragging, or right-click and choose **Open in Other Pane**, to keep the original tab. Closing one copy leaves the other open. Closing the last tab in a pane merges the panes.

The temporary run target follows the focused pane. Drag a separator to resize, or double-click to reset. With the separator focused, use the arrows for small adjustments, Shift with an arrow for larger steps, and Enter to reset.

On reopening a project, the editor reads ordinary files from disk and restores tab order, split panes, selections and folds. It restores up to 32 files, with limits of 2 MiB per file and 8 MiB total. Terminals, debuggers and database connections stay closed.

### Recover a previous version

Open **Local History** from the file's context menu. For a deleted file, find the same action by name and filter by path. Compare the current text with the proposed restoration. If the file changes after preview, compare again.

By default the IDE records eligible source versions before successful edits, refactorings and deletions. It retains up to 30 versions per file, 1 MiB per version, 400 versions and 32 MiB of text per project for up to seven days. Hidden and ignored files, common credential files and application settings are excluded. Source code can still contain sensitive text. Turn recording off in Editor settings or clear this project's history in the history window. To see changes made by other programs, start [Change Tracker](agents.en.md) before running them.

## Edit and refactor Java

Type `sout` in a method and press Tab. Try postfix completions such as `name.sout`, `value.nn`, `ready.if` and `items.for` where the expression type permits them. In Settings → Live Templates you can edit built-ins or define abbreviations. Fields with the same `${name}` are linked, Tab advances through the fields and `${0}` places the final cursor.

| Action | macOS | Windows | Scope |
| --- | --- | --- | --- |
| Change Signature | ⌘F6 | Ctrl+F6 | Rename or reorder parameters, remove unused ones or add a parameter with a literal default |
| Move Class | F6 | F6 | Move a single top-level type to another package under the same source root |
| Safe Delete | ⌘⌦ | Alt+Delete | Check references and initializer side effects before deleting a declaration |

Invoke an action at a declaration or a usage and check the preview. The IDE reports uncertain calls, inheritance conflicts, cross-language references or changes to evaluation order. It checks the files again before applying edits. **Find Unused Private Members** produces candidates for individual review. Reflection, framework conventions and callers outside the project can escape static analysis.

## Run and debug

Saved configurations remain available in the toolbar. Temporary Java entry points come from valid `main` methods in the active source file. Open **Edit Configurations** for a project-wide class picker. Rerunning Maven or Gradle from the console retains the original module and arguments.

With several processes running, use the stop button to pick one by name and PID. **Services** shows launch details and links to the console, restart and stop controls. For supported startup logs, it extracts the actual service address, including dynamically assigned ports.

## From a Spring endpoint to a mapper

- Open **Spring** to find endpoints, beans and injection sites. Preview profiles to compare effective values, their sources and override order. Analysis uses local files. Runtime conditions and remote configuration can change the result.
- Open the **HTTP Client** from a mapping or service. Fill in path variables, headers and body and check the resolved URL before sending. Non-loopback targets, writes and requests carrying credentials require extra confirmation. Drafts live in memory for this session.
- In mapper XML, a SQL annotation or its corresponding interface method, press ⌘Enter on macOS or Ctrl+Enter on Windows. Select branches, iteration counts and parameter values to preview the SQL locally. Previewing runs no Java or OGNL and opens no database connection. Check the data source and SQL before choosing whether to open a console with the statement or execute it there immediately. Unresolved substitutions and multiple statements prevent transfer.
- When generating an entity from a database table, include a mapper interface and XML if needed. Review packages, keys and paths first. Existing files are protected and the generated group can be undone together. The project needs the relevant framework dependencies.
