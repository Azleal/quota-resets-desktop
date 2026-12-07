# Quota Resets Desktop — Agent 协作与工程门禁规范

本仓库为 **Quota Resets** 的独立开源跨平台桌面端应用（Tauri v2 + Rust + React/TypeScript），与网页端后端彻底物理隔离。

## 核心安全与隐私铁律（不可退让）

1. **零私钥 / 零凭证托管原则**：
   - 本项目**绝不**读取、解析、解密、存储或上传任何用户的 OAuth Token、Cookie、Session Secret 或 API Key。
   - 多账号隔离严格通过官方环境变量或独立隔离目录（如 `CLAUDE_CONFIG_DIR`、`CODEX_HOME`、独立 Workspace/Profile 路径）交由用户本地已安装的官方 CLI 自主授权和维护会话状态。
2. **空白沙盒目录执行原则**：
   - 发送轻量激活消息时，**必须**将子进程当前工作目录（`current_dir`）切换至空隔离临时沙盒目录，并启用最小开销参数，防止读取任意工程上下文消耗大量额度。
3. **单周期严格幂等与熔断**：
   - 每个重置周期 `idempotency_window_key` 在本地 SQLite 持久化记录，严禁同一周期重复触发唤醒；
   - 遇到未授权、限流或异常返回时 **Fail-Closed 立即熔断**并推送桌面通知，严禁死循环重试。
4. **个人状态不出本机**：
   - 账号配置、周期倒计时、执行审计日志 100% 存储在本地应用数据目录；仅单向从公开只读数据源（如 `https://quota-resets.com/api/v1/pulse.json` 或标准 RSS）同步官方重置时间，不向外部上报个人账号状态。

## 代码质量与规模门禁

- **文件行数上限**：`.rs` / `.ts` / `.js` <= 800 行（建议 <= 500）；`.tsx` <= 600 行（建议 <= 400）。
- **多厂商差异化适配器模式**：每个厂商实现统一的 `ProviderAdapter` trait（`claude`、`codex`、`agy`、`grok` 等），严禁把多厂商差异硬编码成巨型 `if-else`；例如 `grok` 属于固定周池自动重置，强制配置为只通知不发唤醒消息。
- **静态门禁与测试**：每次变更须通过 `tsc --noEmit`、`eslint .`、`pnpm test`、`cargo test` 与 `cargo check`。
- **更新日志维护**：`CHANGELOG.md` 统一使用中文编写，仅在准备发布 `v*` Tag 时补充相邻两个版本之间的变更，日常提交不零散改动。
