<p align="center"><img src="apps/desktop/public/icon.svg" width="88" alt=""></p>
<h1 align="center">Sampan</h1>
<p align="center">A Java IDE that travels light · <a href="README.md">简体中文</a></p>
<p align="center"><a href="https://github.com/BugCooker-cooking/Sampan/releases/latest">Download Sampan · macOS on Apple silicon / Windows x64</a></p>

Sampan is a Java IDE written in Rust, for macOS and Windows. It keeps no JVM running: the models of Maven and Gradle, the library index, type inference and completion are all done in Rust. Java is only started to compile and run your program.

A sampan is a small, light boat. The word came into English from Chinese, and people on the coast of Java use it too.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/editor.dark.en.png">
  <img src="docs/images/editor.en.png" alt="Java method completion and run output in the Sampan editor">
</picture>

> [Workbench guide](docs/workbench.en.md) · [Working with command-line agents](docs/agents.en.md) · [Roadmap](docs/roadmap.md)

## Install and run

Download a build from [GitHub Releases](https://github.com/BugCooker-cooking/Sampan/releases). On macOS, open the disk image and drag Sampan to Applications. On Windows, run the installer. Each release lists the signing status and SHA-256 checksums.

After that, the title bar tells you when there is a new version. See what has changed and decide whether to download it. After the restart, your projects are open again. You can switch this off under Settings → Updates. Version 0.0.1 cannot do this yet, so install the next one by hand.

Install a JDK to compile and run Java code. Open the project root and check the selected JDK under Settings → JDK. Open a Java file with a `main` method and click the run icon beside the line number. Tap the same Shift key twice to search for files, classes and actions. Typing, modifier chords and IME composition interrupt the gesture. Reassign or remove it in Settings → Keymap. On Windows, Ctrl+N finds classes by name, import, source path or `Outer$Inner`. Ctrl-click a class name to go to its definition (⌘-click on macOS).

Press Ctrl twice for Run Anything. Choose the current main or a saved configuration, or type `mvn ` for common goals. Press Enter on a build command such as `mvn test` to use the project runner. Ordinary single-line shell commands run in a fresh terminal at the project root, not in an agent’s session.

## What it does today

- **Maven**: imports multi-module projects with inheritance, BOMs, profiles, exclusions and relocations; shows dependency trees; runs phases and goals. Opening a project runs none of its build scripts.
- **Gradle**: reads build scripts in Groovy and Kotlin, with several projects, version catalogs, convention plugins in `buildSrc`, `platform` and Spring's dependency management, and finds modules, dependencies and test settings without starting Gradle. What it cannot read is listed in the panel, not guessed. Tasks run with the project's own `gradlew`.
- **JDKs**: finds them in the usual places of each system and picks the one that matches the project; others can be added, removed and chosen.
- **Code insight** ranks completions by expected type, imports classes, navigates to declarations and implementations and finds usages. It understands generics, lambdas, streams and Lombok, and shows signatures for libraries without sources. Try postfixes such as `value.nn` and `name.sout` or define your own live templates.
- **Refactoring** supports rename, extract, inline and surround. Preview signature changes, class moves and safe deletions across files, inspect blocking usages and undo the entire change together. An on-demand inspection finds potentially unused private members.
- **Quick fixes and generated code**: ⌥⏎ (Alt+Enter on Windows) imports classes, creates classes and methods, implements interface methods and declares or catches exceptions, with a preview of the result; ⌘N generates constructors, getters and setters, `equals`, `hashCode` and `toString`. Reformats code and optimizes imports too.
- **Spring** offers configuration completion, validation and navigation. Compare profile overrides and their sources, navigate beans and injection sites or search endpoints by path. Open the HTTP client from a controller or service and fill in parameters before sending a request.
- **MyBatis** links interfaces to XML and highlights, completes and checks SQL in XML and annotations. Preview dynamic SQL and review branches and parameters before transferring it to the SQL console. Schema information comes from a live connection, cached metadata, DDL or entity types. Generate an entity, mapper and XML together from a table.
- **Build and run** uses the project JDK’s `javac`. Maven and Gradle projects compile incrementally and show errors after saving. In a plain folder, you can run and debug a Java file with a `main` method. The compiler finds referenced sources by package name. Output goes to the IDE cache, leaving Maven’s `target` and Gradle’s `build` untouched.
- **Run configurations** support applications, Spring Boot, local Tomcat, JUnit, Maven, Gradle and remote debugging. The toolbar lists saved configurations and the active Java file’s `main` methods. After switching files, you can still rerun a program from its console. Use **Edit Configurations** to keep a temporary configuration or choose a main class from the whole project. If multiple modules define the same class, choose its source file. Inspect launches and logs in Services, and stop individual processes by PID.
- **Tests**: runs and debugs tests of JUnit 5, 4 and 3 from the gutter, the project tree or the keyboard, and keeps the last result next to the code. The tree of results grows while they run, expected and actual values are compared side by side, and each test has its own output. Runs only the failed ones again, and creates a test for a class.
- **Debugging**: breakpoints for lines, methods, fields and exceptions, with conditions, hit counts, or just a log line; stepping, running to the cursor, dropping frames; values next to the code. Evaluates any Java expression, lambdas included. Hot swaps changed code and attaches to remote JVMs.
- **Git**: tick files and commit them, without a staging area; compare side by side or unified, and write right there; commit graph, branches, stashes, rebase, cherry-pick, blame. Conflicts are solved in the editor, and most mistakes can be undone. It uses the git on your computer with its settings, hooks and credentials.
- **Databases**: the data sources in `application.yml` are in the list by themselves, with placeholders, profiles and several of them understood, and the drivers are the JDBC jars among the project's dependencies, so a double click connects; others can be added by hand. MySQL, MariaDB, PostgreSQL, Oracle, SQL Server, Dameng, KingbaseES, openGauss, OceanBase, SQLite, H2 and more. The SQL console completes tables, columns and join conditions, asks for parameters, shows plans, can collect changes until you commit, and formats; an `UPDATE` or `DELETE` without `WHERE` asks first. Results can be sorted, filtered, followed along foreign keys and edited in place, with a look at the statements before they run; they are exported as CSV, Excel, JSON, Markdown or INSERT statements. Writes JPA or MyBatis-Plus entities for tables.
- **Desktop clients**: in Change Tracker on the right, choose **Use local DeepSeek Harness** or **Use local ChatGPT**. On Windows the installed desktop window is embedded beside changes, project files, run controls and a small terminal. [Instructions](docs/agents.en.md)
- **Windows terminal**: Alt+F12 opens the terminal. Ctrl+Shift+F searches, Ctrl+Shift+C/V copies and pastes. Ctrl+C still interrupts a command without a selection. Sampan prefers PowerShell 7, falling back to Windows PowerShell. UTF-8, common aliases and available PSReadLine completions are set for this session only.
- Use **[Change Tracker](docs/agents.en.md)** with Codex, Claude Code and other command-line tools. Open the terminal with Option+F12 on macOS or Alt+F12 on Windows. Keep or revert individual hunks or files, trace changed Java code to Spring endpoints, run related tests and preview a failure summary for copying. The MCP bridge lets an agent open a line, report progress or see a location you share.
- The **editor** has independent tab bars for [side-by-side and stacked splits](docs/workbench.en.md). View two parts of one file or drag tabs between panes. Changes save automatically and the layout is restored on reopening. Compare external changes with unsaved work and preview a merge. Use Local History to recover modified or deleted sources.
- **Resource bundles**: files like `messages.properties` and `messages_zh_CN.properties` side by side, key by key, with missing translations marked and a filter for them; values are edited in place, and keys added, renamed and deleted. Characters written as `\uXXXX` show as themselves, files written that way stay that way, and comments and other lines are kept as they are.
- **Settings**: the font of code, its size, line height, ligatures, soft wrap, whitespace and indent guides take effect at once, and terminals use the same font; you can search, remap and reset shortcuts and check for conflicts. JDKs, Maven and Gradle have a page each: the JDKs of the computer; Maven's settings file, local repository, offline mode, threads, VM options, installation and the project's profiles; Gradle's user home, offline mode, arguments, which Gradle runs and its JDK.

![Reviewing Java changes as a terminal command runs](docs/images/activity.en.png)

![Databases](docs/images/database.png)

![Join conditions and columns in a mapper](docs/images/mapper.png)

## How light

The current Apple silicon build of `Sampan.app` takes about 21 MiB on disk. Before adding Change Tracker, we measured an M4 Mac mini (16 GB) opening a Spring Boot project with 250 Java files and about 140 jars. The window appeared after 0.4 s (about 1 s on first launch). The project took 0.14–0.2 s to become ready. Ten seconds after opening the project, with no files open, all processes together used about 140–150 MB of memory and idle CPU use was 0%.

## How accurate

[`verify`](crates/sampan-host/examples/verify.rs) compiles a project and compares the target inferred for every method call with the one in the bytecode. In the project above, all 6750 calls agree.

## Running from source

You need Rust 1.97, Node.js 22 and the [system dependencies of Tauri](https://v2.tauri.app/start/prerequisites/).

```bash
npx pnpm@11.9.0 install
npx pnpm@11.9.0 tauri dev
```

## License

[Apache License 2.0](LICENSE). The editor font JetBrains Mono is licensed under OFL 1.1. Not affiliated with JetBrains or Oracle.
