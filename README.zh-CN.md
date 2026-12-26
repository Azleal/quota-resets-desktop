# Quota Resets

[English](./README.md) | **简体中文** · [更新日志](./CHANGELOG.md)

基于 **Tauri v2 + Rust + React/TypeScript** 构建的跨平台桌面端应用（支持 **macOS**、**Windows** 与 **Linux**），用于实时追踪 AI 编程助手的额度重置周期，并在符合策略时以最低开销在隔离环境中自动唤醒滚动时间窗口。

官方网站与全球公共 Reset 追踪页：[https://quota-resets.com](https://quota-resets.com)

## 核心特性

- **菜单栏 / 系统托盘常驻 + 完整桌面管理窗口**：
  - 界面交互借鉴 [cc-switch](https://github.com/farion1231/cc-switch)：托盘菜单支持一键切换模式（`自动激活` / `定时激活` / `仅手动` / `已暂停`），配合极简侧边栏与按厂商分页的总览看板。
- **多账号物理隔离（零凭证托管）**：
  - 支持同一厂商同时配置并独立运行多个账号（例如 2 个 OpenAI Codex 账号、3 个 Google Antigravity 账号、多个 Claude Code 账号）。
  - 严格通过官方环境变量与独立目录隔离运行环境（`CLAUDE_CONFIG_DIR`、`CODEX_HOME`、独立 AGY Profile 目录），软件本体绝不读取或存储任何 OAuth Token、Cookie 或私钥。
- **灵活触发模式与策略模板**：
  - **工作时段预热**（可自定义活跃时段与工作日，例如工作日 `07:30–21:30`，避免凌晨重置后过早开启白天窗口）
  - **全天候滚动**（检测到未开窗或周期就绪即刻触发）
  - **每日固定时刻触发**（按每日预设 `HH:MM` 时间点触发）
  - **仅通知不发消息 / 仅手动**（从不自动发送探测消息；如 **xAI Grok** 等固定周期厂商默认采用此模式）
- **多重安全护栏**：
  - **空白沙盒目录执行**：总是在独立空临时目录内以禁用斜杠命令、最低开销提示词的方式调用官方 CLI，绝不加载任意本地工程上下文。
  - **单周期严格幂等锁**：基于本地 SQLite 的周期锁防止重启或睡眠唤醒后在同一周期重复激活。
  - **Fail-Closed 自动熔断与安全运行模式**：支持全局及账号级 `自动激活` / `定时激活` / `仅手动` / `已暂停` 切换；遇到未授权、限流或连续异常时立即熔断停机，避免死循环扣费。
- **超轻量官网 Reset 动态同步（`quota-resets.com`）**：
  - 通过 `ETag`（`304 Not Modified`）仅轮询官方重置时间戳（`https://quota-resets.com/api/v1/pulse.json` 或 `/rss.xml`），本地不存储多余文本，并支持一键跳转对应官网详情页 `quota-resets.com/providers/<id>`。
- **系统原生通知 + 本地 Webhook 推送**：
  - 支持 macOS / Windows / Linux 系统原生桌面通知，以及可选的用户自有 Webhook（如 Bark、Telegram、Discord、Slack、飞书）。
- **签名发布与自动更新**：
  - 通过 [GitHub Releases](https://github.com/Azleal/quota-resets-desktop/releases) 提供 **macOS**（Apple Silicon、Intel）、**Windows**（64 位 NSIS）与 **Linux**（`x86_64` AppImage / deb / rpm）签名安装包及内置自动更新支持。

## 使用说明

### 1. 安装软件并准备官方 CLI

- 前往 [GitHub Releases](https://github.com/Azleal/quota-resets-desktop/releases) 下载对应系统架构的安装包（或参照下方 [本地开发](#本地开发) 章节自行源码构建）。
- **macOS 首次打开提示说明**：当前版本采用 Ad-hoc 本地打包签名，尚未接入 Apple Developer 付费公证。若从浏览器下载后拖动到「应用程序」仍提示 **“已损坏，无法打开”** 或 **“无法验证开发者”**，在终端执行一次清除隔离属性命令即可正常打开：
  ```bash
  xattr -cr "/Applications/Quota Resets.app"
  ```
- 请确保你需要管理的厂商对应官方 CLI 已安装并位于系统 `PATH` 中（例如 `claude`、`codex`、`agy`）。
- **xAI Grok** 不依赖本地 CLI 发送激活请求，而是通过 `quota-resets.com` 官方重置时刻以 **仅通知不发消息** 模式运行。

### 2. 新增并授权多账号隔离环境

1. 在 **总览看板**（或 **多账号隔离** 页面）点击右上角 **+ 新增账号**。
2. 选择厂商（**Google Antigravity**、**OpenAI Codex**、**xAI Grok** 或 **Claude Code**），填写备注名称（最多 24 个字符），并选择要绑定的策略模板。
   - 每个账号会自动分配独立的配置隔离目录与空白沙盒工作区，绝不会读取或覆盖本机外部已有登录凭据。
3. 在账号卡片右上角点击 **钥匙图标（登录授权）**，在内置隔离终端中完成官方 OAuth 登录，完成后点击 **验证并完成**。
   - 验证完成后，应用会自动在该隔离环境内执行 `/usage` 探测，自动识别登录邮箱、订阅档位与各模型分组额度。

### 3. 配置与调整策略模板

进入 **策略模板配置** 页面可查看详情、编辑、复制新建或自定义调度规则：

- **全天候滚动（推荐）**：检测到未开窗或 5 小时窗口重置回满额（`100.00%`）后立即自动激活。
- **工作时段预热**：仅在设定的时段与工作日内允许自动激活（默认 `07:30–21:30`，可随时修改起止时间或一键 **恢复默认**）。
- **每日固定时刻触发**：每天到达预设的 `HH:MM` 时刻时触发一次激活。
- **仅通知不发消息**：仅周期性探测余量并发送到期通知，不主动向模型发送消息。

编辑并保存模板时保持勾选 **同步更新所有绑定账号**，即可将修改后的策略规则即时同步至所有已关联账号（已暂停运行的账号会继续保持暂停）。

### 4. 监控额度、手动激活与批量管理

- **按厂商分类查看（`Google Antigravity` · `OpenAI Codex` · `xAI Grok` · `Claude Code`）**：实时查看各模型分组的 5 小时与周剩余额度（精确到两位小数）、重置倒计时及真实开窗时间。
- **手动触发与刷新**：点击卡片上的 **刷新** 按钮可随时即时探测 `/usage`；在未命中自动激活时段时可点击 **立即激活** 手动唤醒，激活完成后会自动复探并立即刷新列表百分比。
- **额度低余量告警、用尽守护与精准到点开窗**：剩余额度 `< 10.00%` 标黄提醒，`< 1.00%` 标红并判定为「已耗尽 · 等待 Reset」（当周额度 `< 1.00%` 时同组 5h 额度联动标红）；后台在精确到达 `5h` / `周` `resetAt` 时刻时立即主动发起 `/usage` 核验与开窗（`已暂停` / `手动` 账号仅做只读刷新），不再干等常规轮询周期。
- **批量暂停与拖拽排序**：点击工具栏 **批量操作** 后直接单击账号卡片即可快速选中并批量 **暂停运行** / **恢复运行**；点击 **调整顺序** 可平滑拖拽调整卡片显示顺序。

### 5. 审计日志、通知设置与自动更新

- **审计日志**：记录每一次 `/usage` 探测、激活触发、登录授权与 Token / 费用消耗，数据通过 SQLite 与持久化文件 `audit-logs.jsonl` 双写保存（点击 **打开日志目录** 可直达本地文件）。
- **设置**：支持调整 `/usage` 轮询间隔（`30–3600s`）、开启/关闭系统通知、配置合法 `https://` Webhook、切换中/英文与浅色/深色主题，并在 **关于 → 检查更新** 中一键检测、下载签名更新包并重启生效；**关于** 页同时提供可随时关闭的 **匿名安装与版本统计** 开关（默认开启，仅上报随机安装哈希、系统/架构与版本号，零账号/邮箱/CLI 数据）。

## 本地开发

### 环境要求

- Node.js >= 22 与 `pnpm`
- Rust 工具链（`cargo`、`rustc`）
- macOS Xcode Command Line Tools（macOS） / MSVC Build Tools + WebView2（Windows） / GTK 与 WebKitGTK 开发依赖（Linux）

### 常用命令

```bash
pnpm install
pnpm typecheck
pnpm lint
pnpm test
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
```
