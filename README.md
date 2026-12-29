<p align="center"><img src="apps/desktop/public/icon.svg" width="88" alt=""></p>
<h1 align="center">Sampan 舢板</h1>
<p align="center">轻装上阵的 Java IDE · <a href="README.en.md">English</a></p>
<p align="center"><a href="https://github.com/BugCooker-cooking/Sampan/releases/latest">下载 Sampan · macOS Apple 芯片 / Windows x64</a></p>

Sampan 是一个用 Rust 写的 Java IDE，支持 macOS 和 Windows。它不常驻 JVM：Maven 和 Gradle 的模型、类库索引、类型推断和补全都由 Rust 完成，只有编译和运行你的程序时才启动 Java。

名字来自“舢板”，一种轻便的小船。这个词经由中文进入英文，爪哇岛沿海的人也这样称呼它。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/editor.dark.png">
  <img src="docs/images/editor.png" alt="Sampan 编辑器中的 Java 方法补全和运行输出">
</picture>

> [从打开项目到验证改动](docs/workbench.md) · [与桌面和命令行 Agent 协作](docs/agents.md) · [路线图](docs/roadmap.md)

## 安装与第一次运行

从 [GitHub Releases](https://github.com/BugCooker-cooking/Sampan/releases) 下载对应平台的安装包。macOS 打开磁盘映像后将 Sampan 拖到“应用程序”，Windows 运行安装程序。每个版本的签名情况和 SHA-256 校验值见发布页。

装好以后，有新版本时标题栏会提示。点开看看改了什么，再决定要不要下载；重启后，原来打开的项目都会恢复。不想要提示，可以在“设置 → 更新”里关掉。0.0.1 还没有这个功能，需要手动装一次新版本。

编译和运行 Java 代码需要本机 JDK。打开项目根目录，在“设置 → JDK”中确认选择。打开带 `main` 方法的 Java 文件，点击行号旁的运行图标即可启动。快速轻按两次同一侧的 Shift 可以搜索文件、类和操作。输入文字、组合键和输入法选词会打断双按；也可在“设置 → 快捷键”里修改或移除。Windows 用 Ctrl+N 查类，支持粘贴 `import`、Java 源码路径和 `Outer$Inner`。按住 Ctrl 点击类名跳到定义（macOS 用 ⌘）。

连按两次 Ctrl 打开“运行任意内容”。可以选择当前主类、已保存的运行配置，或输入 `mvn ` 查看常用目标。选中 `mvn test` 等构建命令后按 Enter 使用项目构建工具；普通单行命令会在项目根目录的新终端运行，不会发给正在运行的 Agent。

## 现在能做什么

- **Maven**：导入多模块项目，处理继承、BOM、profile、排除和重定位；查看依赖树，执行生命周期和任意目标。打开项目不执行任何构建脚本。没有安装 Maven 时可以在界面里下载。
- **Gradle**：读懂 Groovy 和 Kotlin 写的构建脚本，包括多项目、版本目录、`buildSrc` 里的约定插件、`platform` 和 Spring 的依赖管理，不启动 Gradle 就能得到模块、依赖和测试设置；读不懂的地方在面板里列出来，不去猜。任务用项目自带的 `gradlew` 执行。
- **JDK**：自动找到系统、Homebrew、SDKMAN、IntelliJ、Scoop 等位置的 JDK，按项目要求的版本选择，也可以手动添加、移除和指定。
- **代码理解**支持自动导入、按预期类型排序的补全、转到声明和实现、查找使用处、悬停文档和文件结构。支持泛型、Lambda、Stream 和 Lombok，依赖没有源码时显示声明。输入 `value.nn`、`name.sout` 等后缀可以展开代码，也能在设置里自定义模板。
- **重构**支持重命名、提取变量和方法、内联、包围。更改签名、移动类和安全删除会先展示跨文件改动或指出阻碍操作的引用，确认后可整组撤销。还可以查找未使用的私有成员。
- **快速修复与生成代码**：⌥⏎（Windows 上是 Alt+Enter）导入类、新建类和方法、实现接口里的方法、声明或捕获异常，旁边先显示改后的样子；⌘N 生成构造方法、getter 和 setter、`equals`、`hashCode` 和 `toString`；还能格式化代码、优化导入。
- **Spring** 支持配置补全、检查和跳转。在 Spring 工具窗口对照不同 profile 的配置来源、导航 Bean 和注入点、按路径搜索接口。可以从控制器或服务打开 HTTP 客户端，填写参数后手动发送请求。
- **MyBatis** 支持在接口和 XML 之间跳转，为 XML 和注解中的 SQL 提供高亮、补全和结构检查。可以预览动态 SQL，核对参数和分支后送入 SQL 控制台。表结构可来自当前连接、缓存、建表脚本和实体类。支持从表一次生成实体、Mapper 接口和 XML。
- **编译与运行**使用项目 JDK 的 `javac`。Maven 和 Gradle 项目支持增量编译，保存后显示编译错误。普通文件夹也能直接运行和调试含 `main` 的 Java 文件，编译器会按包名查找它引用的源码。编译结果放在 IDE 自己的目录，不碰 Maven 的 `target` 和 Gradle 的 `build`。
- **运行/调试配置**支持应用程序、Spring Boot、本机 Tomcat、JUnit、Maven、Gradle 和远程调试。标题栏列出已保存的配置和当前 Java 文件中的 `main` 入口。切换文件后仍可从控制台重新运行上次的程序。在“编辑配置”里可以从整个项目选择主类，遇到同名主类时可指定源文件。临时配置可以保存下来。在“服务”面板查看启动信息和日志，有多个进程时可按 PID 分别停止。
- **测试**：JUnit 5、4、3 的测试从装订线、项目树或快捷键运行和调试，最近一次的结果留在代码旁边。结果树边跑边更新，期望和实际并排对比，每个测试的输出分开显示；可以只重跑失败的，也能为一个类新建测试。
- **调试**：行、方法、字段和异常断点，可以带条件、命中次数，或者只输出日志不暂停；单步、运行到光标处、退回到调用处重来；变量直接显示在代码旁边，刚变化的会高亮。任意 Java 表达式都能求值，包括 Lambda。改完代码可以热替换，也能附加到远程 JVM。
- **Git**：勾选文件提交，不用管暂存区；差异可以并排或合并显示，直接在里面改代码；提交图、分支、储藏、变基、拣选、每行的作者。冲突在编辑器里逐处解决，误操作大多能撤销。用的是你电脑上的 git，设置、钩子和凭据照常生效。
- **数据库**：`application.yml` 里写的数据源自动出现在列表里，占位符、profile 和多数据源都认得，驱动用项目依赖里已有的 JDBC jar，双击就能连，也可以手动添加。有 MySQL、MariaDB、PostgreSQL、Oracle、SQL Server、达梦、人大金仓、openGauss、OceanBase、SQLite、H2 等。SQL 控制台能补全表、字段和联表条件，能填参数、看执行计划、手动提交和格式化；没有 `WHERE` 的 `UPDATE` 和 `DELETE` 会先问一句。结果在表格里排序、筛选、顺着外键跳转，直接改数据，提交前看得到将要执行的 SQL；导出成 CSV、Excel、JSON、Markdown 或 INSERT 语句；由表生成 JPA 或 MyBatis-Plus 的实体类。
- **桌面客户端**：在右侧“改动跟踪”选择“接入本机 DeepSeek Harness”或“接入本机 ChatGPT”。Windows 嵌入已安装的客户端窗口，旁边保留改动列表、项目文件、运行和小终端。[使用说明](docs/agents.md)
- 用 **[改动跟踪](docs/agents.md)** 与 Codex、Claude Code 或其他命令行工具协作。按 ⌥F12（Windows 上 Alt+F12）打开终端，选择“改动跟踪”。按片段或文件保留、撤销改动，从本次改动追溯 Spring 接口并运行关联测试。可以预览并复制失败摘要。Agent 还能通过 MCP 打开指定行、报告进度、查看你主动分享的代码位置。
- **编辑器**支持[左右或上下分屏](docs/workbench.md)，每侧有独立标签栏。可以同时查看同一文件的不同位置，跨栏拖动标签，重新打开项目时恢复布局。自动保存并同步外部改动，冲突时可比较两个版本、预览合并。通过本地历史记录找回修改或删除的源码。
- **多语言资源文件**：`messages.properties`、`messages_zh_CN.properties` 这样的一组文件按键并排显示，缺少翻译的格子标出来，可以只看缺的；在表格里直接改值，添加、重命名和删除键。`\uXXXX` 转义直接显示成文字，用转义写的文件保存时照样转义，注释和其他行原样保留。
- **设置**：代码的字体、字号、行距、连字、自动换行、空白字符和缩进参考线，改了立刻生效，终端用同样的字体；快捷键可以搜索、修改、检查冲突和重置。JDK、Maven 和 Gradle 各有一页：本机的 JDK 列表；Maven 的设置文件、本地仓库、离线、线程数、虚拟机选项、用哪个 Maven 和项目的 profile；Gradle 用户目录、离线、参数、用哪个 Gradle 运行和 Gradle 用的 JDK。
- **Windows 终端**：Alt+F12 打开，Ctrl+Shift+F 搜索，Ctrl+Shift+C/V 复制和粘贴。没有选区时 Ctrl+C 仍可中断程序。优先使用 PowerShell 7，其次是系统 PowerShell；在会话里配置 UTF-8、常用别名和可用的 PSReadLine 补全，不写入个人配置。
- **其他**：随处搜索、在项目中查找、内置终端、深色和浅色主题、中文和英文界面。

![在终端中跟踪改动和审阅 Java 差异](docs/images/activity.png)

![数据库](docs/images/database.png)

![在 Mapper 里补全联表条件和字段](docs/images/mapper.png)

## 有多轻

当前 Apple 芯片版的 `Sampan.app` 约 21 MiB。下面是加入改动跟踪前的性能记录。测试用 M4 Mac mini（16 GB）打开一个包含 250 个 Java 文件、约 140 个依赖 jar 的 Spring Boot 项目。

| | |
|---|---|
| 出现窗口 | 0.4 秒，安装后首次约 1 秒 |
| 项目就绪（文件、Maven、类库） | 0.14–0.2 秒 |
| 内存（核心、界面和 WebKit 的全部进程） | 约 140–150 MB |
| 空闲时 CPU | 0% |

内存在打开项目 10 秒后测得，当时没有打开文件。编译时会另外启动 `javac`，结束后释放。

## 有多准

类型推断的结果可以和编译器对照：[`verify`](crates/sampan-host/examples/verify.rs) 编译一个项目，再把每个方法调用推断出的目标和字节码里的实际目标逐一比较。在上面的项目里，6750 个调用全部一致。Maven 依赖解析的结果也与 Maven 3.9 输出的类路径逐项一致，顺序相同。

```bash
cargo run --release -p sampan-host --example verify <项目文件夹>
```

## 从源码运行

需要 Rust 1.97、Node.js 22 和 [Tauri 的系统依赖](https://v2.tauri.app/start/prerequisites/)。

```bash
npx pnpm@11.9.0 install
npx pnpm@11.9.0 tauri dev      # 开发
npx pnpm@11.9.0 tauri build    # 打包，产物在 target/release/bundle
```

不想装桌面依赖，可以只启动核心，在浏览器里使用：

```bash
npx pnpm@11.9.0 build && cargo run --release -p sampan-server
```

它只监听本机，地址里带有访问令牌。

## 参与开发

架构和取舍见[架构说明](docs/architecture.md)。提交前运行 `bash scripts/verify.sh`，它与 CI 相同。

## 许可

[Apache License 2.0](LICENSE)。编辑器字体 JetBrains Mono 使用 OFL 1.1。

设计时参考了 [OpenIDEA](https://github.com/l0ng-ai/openidea) 的公开文档和问题记录，没有使用它的代码。Sampan 与 JetBrains、Oracle 没有关联。
