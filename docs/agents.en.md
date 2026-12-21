# Follow a command-line agent in Sampan

[简体中文](agents.md) · [Back to the README](../README.en.md)

Open **Change Tracker** on the right. You can also press Option+F12 on macOS or Alt+F12 on Windows and select **Change Tracker** in the terminal toolbar.

![A local script reports progress while the editor shows its change to Order.pay()](images/activity.en.png)

| Choose | When to use it |
|---|---|
| Codex or Claude Code | Launch an installed CLI at the project root with a temporary MCP server named `sampan`. |
| Agent Terminal | Start another CLI, supply your own arguments or use a script. This terminal receives the three environment variables below. |
| Track Edits Only | Follow a running command or an external editor. This opens no network port and starts no process. |

Install and sign in to your preferred CLI first. The presets check `PATH` and `.local/bin` under your home directory. They also look in the Windows npm directory and for Codex bundled with macOS apps. Hover over a launch button to see the path.

If a command is missing, choose **Agent CLI Settings** or open **Settings → Plugins**. Enter the absolute path of a trusted executable outside your project. Spaces are fine and quotes are unnecessary. Clear the field to restore automatic detection. For a shell alias or a version manager, start the tool yourself in an Agent Terminal. When you start a CLI manually, configure its MCP connection if you want it to call IDE tools.

On Windows, Sampan checks for `.exe`, `.cmd` and `.ps1` in that order in each directory. For npm shims it sets [PowerShell native argument passing](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_parsing?view=powershell-7.5) in the child process only. If local policy blocks scripts, you can select an installed `.exe` in Settings.

## Review edits

In **Settings → Plugins**, turn off **Follow edits when tracking starts** to begin each session with a file list and choose when to open a diff.

1. Sampan saves open files before tracking. Resolve any outstanding save conflicts first. The starting point includes uncommitted work. Tracking works without Git.
2. As programs save files, the panel lists additions, changes, deletions and line counts. Select a file for a read-only comparison. F7 and Shift+F7 move between changes. In Java files, select a declaration above the diff to jump to the affected method or field. Select the magnifying glass next to it to find its usages in the project.
3. Automatic navigation reuses a preview tab and leaves focus in the terminal. Double-click a tab to keep it. When you start working in the editor, following pauses while the file list keeps updating. Click **Resume** to return to the latest change.
4. Select the circle beside a file to mark it reviewed. The filter shows files still awaiting review. Editing a reviewed file marks it for review again. Reverting it to its starting text removes it from the list.
5. Stop tracking to disconnect the tools and freeze the review. You can continue using the terminal. Exiting the linked terminal also ends tracking. Clearing a review leaves your files intact. You can close pinned snapshots separately.

When the same file changes on disk while you have unsaved edits, select **Show Diff** to compare both versions. For independent changes, choose **Preview Merge** and then **Apply Merge and Save**. If either side changes in the meantime, compare again. Restoring a deleted file also needs an explicit save.

## From a Java edit to endpoints and tests

In a Spring controller the diff marks HTTP mappings added (`+`), removed (`−`) and modified (`~`) in that file. Click a path to jump to the handler. The comparison uses the two snapshots and includes changes to method bodies. An incomplete controller, a dynamic path or ambiguous mappings can prevent a reliable comparison.

To see which requests may be affected by a change in a service, select the hierarchy icon next to the method or choose **Endpoints & Tests** in **Call Hierarchy**. In this example, two tests and a payment endpoint call `Order.pay()`. Select any method in a path to open its declaration. Use the run button next to a test to run just that test. Analysis itself never compiles or runs your project.

![Tracing the payment method back to an endpoint and two tests](images/impact.en.png)

Analysis uses the saved Java sources and shows one shortest call path per entry point. Calls through an interface can reach multiple implementations. Runtime dispatch, reflection, deferred lambdas and unresolved calls can affect coverage. Refresh after changes. When a frozen review differs from the file on disk, start a new query in the current source.

The search follows up to eight calls and shows up to 100 paths. It examines up to 2,048 Java files of at most 1 MiB each. It stops after the batch that reaches 24 MiB of source or 50,000 call edges. The panel flags skipped files and limits.

## Request progress updates

Disk edits appear automatically. The progress bar appears when the agent reports steps. Select the information icon beside the agent name to preview and copy a prompt to include with your task. You can also use the following instruction.

> Check sampan's get_context for a location I shared. Use open_file as you start editing each file and report_progress when you finish each step.

By default, `get_context` returns `{"location":null}`. Select lines in an open file and choose **Share Location with Agent** from the panel or the editor context menu. Only the project-relative path and inclusive line range are shared. Moving the cursor does not change that choice. You can revoke it at any time.

### Try the helper

Run [sampan-agent.mjs](../scripts/sampan-agent.mjs) from an **Agent Terminal** with Node.js 22 or later. You can keep the script outside your project. With `fixtures/shop` open, substitute the script path in these commands.

```sh
node /path/to/sampan-agent.mjs open core/src/main/java/shop/core/Order.java 46 10
node /path/to/sampan-agent.mjs progress "Check order state" 1 3
node /path/to/sampan-agent.mjs context
```

The first two commands update the IDE. The last prints one line of JSON. When connecting a hook, pass paths and messages as separate arguments. Never interpolate a path, a message or the token into shell commands.

### Connect another client

| Variable | Value |
|---|---|
| `SAMPAN_MCP_URL` | [MCP Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) endpoint, including the final `/mcp`. |
| `SAMPAN_AGENT_URL` | Script API base URL on the same port, such as `http://127.0.0.1:PORT`. |
| `SAMPAN_AGENT_TOKEN` | A fresh token for this session. Read it from the environment at runtime. |

Both interfaces use `Authorization: Bearer <token>`. The script API accepts `POST` with `application/json`. Pass the same argument objects to MCP's `tools/call`.

| MCP tool | Script endpoint | Example body |
|---|---|---|
| `open_file` | `/open` | `{"path":"src/Order.java","line":46,"column":10}` |
| `report_progress` | `/progress` | `{"message":"Run order tests","step":2,"total":3}` |
| `get_context` | `/context` | `{}` |

- Use a project-relative path or an absolute path inside the project. Lines and UTF-16 columns start at 1. Excessive values are clamped to the end of the file or line. Requests to open files are limited to text files up to 1 MiB. Users who pause following can still see the requested location in the panel.
- Keep `message` to a single line of at most 240 characters. Omit both counters or supply both, with `0 ≤ step ≤ total` and `total > 0`. The panel keeps the 12 most recent messages.
- An example of a shared location is `{"location":{"path":"src/Order.java","startLine":46,"endLine":48}}`.
- MCP replies are stateless JSON. The listener accepts loopback traffic with the expected Host and bearer token, rejects browser requests with an Origin header and limits request bodies to 32 KiB. The credentials expire when tracking ends.
- The presets use [Codex command-line overrides](https://developers.openai.com/codex/cli/reference/) and [Claude Code MCP configuration](https://code.claude.com/docs/en/mcp). They leave project settings, global configuration and approval policies intact. Your CLI may ask you to approve individual tool calls.

## Scope

One session runs per project. The list shows net disk changes, which may include other programs. File notifications cannot identify the author. Regular IDE saves update the starting point of files that have no external changes yet. Once a file has changed externally, the review shows its combined changes.

Snapshots stay in memory and follow the project's indexing and ignore rules. Binary, unreadable and over-budget files are skipped. Text limits are 1 MiB per file, 32 MiB for initial contents and 48 MiB including updates, with up to 500 changed files. Comparisons normalize line endings. Tracking creates no project files or Git worktrees.

Opening a project never launches an agent. The bridge cannot read source text for the caller, write files, run commands or forward arbitrary IDE calls. The CLI itself keeps its own file and network permissions. Child processes of the linked terminal may inherit its credentials. Run trusted tools there and avoid logging or sharing your environment.
