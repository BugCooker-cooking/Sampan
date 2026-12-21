<p align="center"><img src="apps/desktop/public/icon.svg" width="88" alt=""></p>
<h1 align="center">Sampan</h1>
<p align="center">A Java IDE that travels light · <a href="README.md">简体中文</a></p>

Sampan is a Java IDE written in Rust, for macOS and Windows. It keeps no JVM running: the models of Maven and Gradle, the library index, type inference and completion are all done in Rust. Java is only started to compile and run your program.

A sampan is a small, light boat. The word came into English from Chinese, and people on the coast of Java use it too.

![The editor](docs/images/editor.png)

> Editing, navigation, refactoring, building, running, testing, debugging, Git and databases work. See the [roadmap](docs/roadmap.md) (in Chinese).

## What it does today

- **Maven**: imports multi-module projects with inheritance, BOMs, profiles, exclusions and relocations; shows dependency trees; runs phases and goals. Opening a project runs none of its build scripts.
- **Gradle**: reads build scripts in Groovy and Kotlin, with several projects, version catalogs, convention plugins in `buildSrc`, `platform` and Spring's dependency management, and finds modules, dependencies and test settings without starting Gradle. What it cannot read is listed in the panel, not guessed. Tasks run with the project's own `gradlew`.
- **JDKs**: finds them in the usual places of each system and picks the one that matches the project; others can be added, removed and chosen.
- **Code insight**: completion with imports, go to declaration and implementation, find usages, documentation, file structure. Understands generics, lambdas, streams and Lombok.
- **Refactoring**: renames classes, methods, fields and variables, with their files, getters and setters, and lists conflicts first; extracts variables, constants, fields and methods, inlines, and surrounds code with `if`, `try` and others. References are found by meaning, not by text, and one undo takes it all back.
- **Quick fixes and generated code**: ⌥⏎ (Alt+Enter on Windows) imports classes, creates classes and methods, implements interface methods and declares or catches exceptions, with a preview of the result; ⌘N generates constructors, getters and setters, `equals`, `hashCode` and `toString`. Reformats code and optimizes imports too.
- **Spring**: completes keys and values in `application.yml` and `application.properties`, with their types, descriptions and defaults alongside; marks misspelled keys, values of the wrong type and deprecated keys as you type; ⌘B goes from a key to the code that reads it, and `@Value("${…}")` completes keys too. The keys come from the metadata in dependency jars, `@ConfigurationProperties` classes and `@Value`. Finds endpoints by path.
- **MyBatis**: goes back and forth between mappers and their XML. The SQL in XML files and in annotations such as `@Select` has its own colours, and tables, columns, join conditions and the parameters in `#{}` are completed; after `<if test="status != null">`, `and status = #{status}` is offered next. So are tags, `id`, `resultType` and `refid`, and hovering explains tables and columns. The tables come from the connected database, from the last connection, or from the scripts and entity classes of the project, so it works without a connection too.
- **Build and run**: compiles incrementally with the project's `javac`, shows its errors after saving, and starts `main` methods and Spring Boot apps. Maven's `target` and Gradle's `build` are never touched.
- **Run configurations**: applications, Spring Boot, a local Tomcat, JUnit, Maven, Gradle and remote debugging, each with its arguments, VM options, environment, working directory, JDK and profiles. As in IDEA, what is started from the gutter leaves a temporary configuration that stays once it is edited, and the menu in the title bar chooses what runs.
- **Tests**: runs and debugs tests of JUnit 5, 4 and 3 from the gutter, the project tree or the keyboard, and keeps the last result next to the code. The tree of results grows while they run, expected and actual values are compared side by side, and each test has its own output. Runs only the failed ones again, and creates a test for a class.
- **Debugging**: breakpoints for lines, methods, fields and exceptions, with conditions, hit counts, or just a log line; stepping, running to the cursor, dropping frames; values next to the code. Evaluates any Java expression, lambdas included. Hot swaps changed code and attaches to remote JVMs.
- **Git**: tick files and commit them, without a staging area; compare side by side or unified, and write right there; commit graph, branches, stashes, rebase, cherry-pick, blame. Conflicts are solved in the editor, and most mistakes can be undone. It uses the git on your computer with its settings, hooks and credentials.
- **Databases**: the data sources in `application.yml` are in the list by themselves, with placeholders, profiles and several of them understood, and the drivers are the JDBC jars among the project's dependencies, so a double click connects; others can be added by hand. MySQL, MariaDB, PostgreSQL, Oracle, SQL Server, Dameng, KingbaseES, openGauss, OceanBase, SQLite, H2 and more. The SQL console completes tables, columns and join conditions, asks for parameters, shows plans, can collect changes until you commit, and formats; an `UPDATE` or `DELETE` without `WHERE` asks first. Results can be sorted, filtered, followed along foreign keys and edited in place, with a look at the statements before they run; they are exported as CSV, Excel, JSON, Markdown or INSERT statements. Writes JPA or MyBatis-Plus entities for tables.
- Use **[Change Tracker](docs/agents.en.md)** to work with command-line agents. Press Option+F12 on macOS or Alt+F12 on Windows and open Change Tracker to start Codex, Claude Code or another tool. Review edits as files are saved, trace changed Java methods back to Spring endpoints and tests, and run individual tests. Agents can use MCP to open a line, report progress and get a location you choose to share.
- The **editor** saves files automatically. Compare unsaved edits with external changes and preview a merge of independent edits. Click file locations in the terminal to open them in the editor. Shortcuts follow IntelliJ IDEA.
- **Resource bundles**: files like `messages.properties` and `messages_zh_CN.properties` side by side, key by key, with missing translations marked and a filter for them; values are edited in place, and keys added, renamed and deleted. Characters written as `\uXXXX` show as themselves, files written that way stay that way, and comments and other lines are kept as they are.
- **Settings**: the font of code, its size, line height, ligatures, soft wrap, whitespace and indent guides take effect at once, and terminals use the same font; the shortcuts can be searched. JDKs, Maven and Gradle have a page each: the JDKs of the computer; Maven's settings file, local repository, offline mode, threads, VM options, installation and the project's profiles; Gradle's user home, offline mode, arguments, which Gradle runs and its JDK.

![Reviewing Java changes as a terminal command runs](docs/images/activity.en.png)

![Databases](docs/images/database.png)

![Join conditions and columns in a mapper](docs/images/mapper.png)

## How light

The current Apple silicon build of `Sampan.app` takes about 20 MiB on disk. Before adding Change Tracker, we measured an M4 Mac mini (16 GB) opening a Spring Boot project with 250 Java files and about 140 jars. The window appeared after 0.4 s (about 1 s on first launch). The project took 0.14–0.2 s to become ready. Ten seconds after opening the project, with no files open, all processes together used about 140–150 MB of memory and idle CPU use was 0%.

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
