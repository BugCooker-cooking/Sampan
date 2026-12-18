# Sampan

用 Rust 写的轻量 Java IDE，支持 macOS 和 Windows。功能与运行方式见 [README](README.md)，设计取舍见[架构说明](docs/architecture.md)。

## 边界

- 逻辑放在 `crates/`。`apps/desktop/src-tauri` 和 `crates/sampan-server` 只转发 `Host::call` 和事件，不放功能。
- 新增或修改接口时，同时改 `crates/sampan-host/src/rpc.rs` 的 `METHODS` 和 `apps/desktop/src/host/api.ts`。`apps/desktop/src/bindings` 由 `cargo test` 生成，不要手改。
- 打开项目时不执行项目里的任何代码，也不联网。不写用户项目的 `target`，不在项目里留下文件。
- 文件路径先经过 `files::resolve`。
- 推断拿不准时返回空，不要猜。改动 `crates/sampan-java` 后，用 `verify` 示例在真实项目上对比字节码。
- 界面文字写进 `apps/desktop/src/i18n.ts`，中英文都要有。快捷键与 IntelliJ IDEA 一致。
- 两个平台都要考虑：路径分隔符、进程树的结束方式、命令行长度。

## 检查

- 按需运行 `cargo test -p <crate>`，或在 `apps/desktop` 里运行 `npx tsc --noEmit`、`npx vitest run`。
- 界面改动用 `node apps/desktop/e2e/run.mjs --shots <文件夹>` 走一遍并看截图。它使用 `target/release/sampan-server` 和 `apps/desktop/dist`，先构建这两个。
- 全部检查：`bash scripts/verify.sh`。
