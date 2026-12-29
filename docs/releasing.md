# 发布新版本

推送一个版本标签，GitHub 会构建两个平台的安装包，放进一份草稿。发布草稿之前，别人看不到它，已经装好的 Sampan 也不会更新。

## 第一次发布前：生成密钥

装好的 Sampan 只接受用同一把密钥签名的更新。密钥只生成一次，需要先用 `gh auth login` 登录有仓库管理权限的账号：

```bash
node scripts/release.mjs key
```

它会请你设一个密码，然后做三件事：

1. 把私钥存到 `~/.tauri/sampan.key`。
2. 把公钥写进 `apps/desktop/src-tauri/tauri.release.conf.json`。这个文件要提交。
3. 把私钥和密码存进仓库的 Secrets，名字是 `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。

私钥和密码要另外备份。丢了它们，已经装好的 Sampan 就再也收不到更新，只能请每个人重新安装。落到别人手里，他就能签出你的用户会接受的更新。

## 每次发布

1. 在 [CHANGELOG.md](../CHANGELOG.md) 的“未发布”下面写这一版的变化，先中文，再在 `### English` 下面写英文。发布页和应用里的更新窗口都显示这段文字。
2. 运行 `bash scripts/verify.sh`。
3. 给新版本编号，版本号只能变大：

   ```bash
   node scripts/release.mjs version 0.0.2
   ```

   它会改 `Cargo.toml` 和 `Cargo.lock`，并把“未发布”换成版本号。
4. 提交，再推送提交和标签：

   ```bash
   git tag v0.0.2 && git push origin main v0.0.2
   ```

5. 等 Release 工作流跑完，在[发布页](https://github.com/BugCooker-cooking/Sampan/releases)打开草稿。下载两个平台的安装包，各装一遍，再发布。

发布之后，正在使用的 Sampan 最迟一天内会在标题栏提示新版本。0.0.1 没有更新功能，要手动安装一次。

## 出了问题

- **工作流失败**：删掉标签和可能已经生成的草稿，改好后重新打标签。
- **发布之后才发现问题**：把这个版本改回草稿，还没更新的人就不会再收到它。已经更新的人只能等下一个版本，所以修好后要用更大的版本号，不要重用原来的。

## Apple 签名

没有 Apple 证书也能发布，这时用的是临时签名（ad-hoc），有两个不便：

- 第一次打开时，macOS 会拦下来，要在“系统设置 → 隐私与安全性”里选择仍要打开。之后在应用里更新不会再拦。
- 每个版本的签名都不一样，macOS 会把更新后的 Sampan 当成另一个应用。接入 ChatGPT 要用的“辅助功能”权限，每次更新后都要重新打开。

有 Developer ID 证书时，在仓库的 Secrets 里加上下面几项，工作流会自动签名和公证，不用改代码：

| 名字 | 内容 |
|---|---|
| `APPLE_CERTIFICATE` | 导出的 `.p12` 文件，用 base64 编码 |
| `APPLE_CERTIFICATE_PASSWORD` | 导出时设的密码 |
| `APPLE_SIGNING_IDENTITY` | 证书的名字，形如 `Developer ID Application: …` |
| `APPLE_ID`、`APPLE_PASSWORD`、`APPLE_TEAM_ID` | 公证用的账号、App 专用密码和团队编号 |
