# Quota Resets

**English** | [简体中文](./README.zh-CN.md) · [Changelog](./CHANGELOG.md)

Cross-platform desktop client (**Tauri v2 + Rust + React/TypeScript**) for **macOS**, **Windows**, and **Linux**, built to track AI coding agent quota reset schedules and automatically open eligible rolling quota windows with minimal-cost isolated pings.

Website & official global reset tracker: [https://quota-resets.com](https://quota-resets.com)

## Core Features

- **Menu Bar / System Tray Resident + Full Desktop Window**:
  - Layout inspired by [cc-switch](https://github.com/farion1231/cc-switch): glanceable tray controls (`Auto` / `Scheduled` / `Manual` / `Paused`), plus a clean sidebar and vendor-tabbed account overview window.
- **Multi-Account Isolation (Zero Credential Custody)**:
  - Run multiple independent account profiles per vendor concurrently (e.g., 2 OpenAI Codex accounts, 3 Google Antigravity accounts, multiple Claude Code accounts).
  - Isolates runtime profiles via official directory/environment boundaries (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, per-account AGY profile directories) without ever reading or storing OAuth tokens, cookies, or private keys.
- **Smart Trigger Modes & Templates**:
  - **Workday Pre-warm** (configurable active hours, e.g., `07:30–21:30` on weekdays so overnight resets don't burn a daytime window early)
  - **Always Rolling** (activate immediately when `ready_idle`)
  - **Scheduled Times** (daily fixed trigger checkpoints)
  - **Notify-Only / Manual** (never auto-sends prompts; mandatory for fixed-schedule pools like **xAI Grok**)
- **Hard Safety Guardrails**:
  - **Empty Sandbox Execution**: Invokes official CLIs inside an empty temporary working directory with slash commands disabled and minimal output prompts so project context is never loaded.
  - **Single-Cycle Idempotency Lock**: SQLite-backed per-window lock prevents duplicate pings across restarts or wake-from-sleep.
  - **Fail-Closed Circuit Breaker & Safe Execution Modes**: Explicit `Auto`, `Scheduled`, `Manual`, and `Paused` modes with per-account batch pause/resume; stops auto-triggering immediately on auth or rate-limit errors.
- **Ultra-Light Official Reset Pulse (`quota-resets.com`)**:
  - Polls only reset timestamps via `ETag` (`304 Not Modified`) against `https://quota-resets.com/api/v1/pulse.json` (or compatible RSS `/rss.xml`) with zero post text stored locally, plus one-click jump to `quota-resets.com/providers/<id>`.
- **Native OS Notifications + User-Owned Webhook**:
  - Native OS desktop alerts (macOS / Windows / Linux), plus optional local direct webhooks (Bark, Telegram, Discord, Slack, Feishu).

- **Signed Releases & Auto-Updater**:
  - Prebuilt installers and signed updater bundles for **macOS** (Apple Silicon, Intel), **Windows** (`x64` NSIS), and **Linux** (`x86_64` AppImage/deb/rpm) via [GitHub Releases](https://github.com/Azleal/quota-resets-desktop/releases).

## Usage

### 1. Install & Prepare Official CLIs

- Download the installer for your OS from [GitHub Releases](https://github.com/Azleal/quota-resets-desktop/releases) (or build locally from source under [Development](#development)).
- **macOS Gatekeeper note**: Prebuilt releases use ad-hoc bundle signing (`-`) and are not notarized by Apple yet. If macOS reports `"Quota Resets" is damaged and can't be opened`, drag `Quota Resets.app` to `/Applications` and clear the download quarantine attribute once:
  ```bash
  xattr -cr "/Applications/Quota Resets.app"
  ```
- Make sure the official CLI for the vendors you plan to manage is installed and available on your `PATH` (for example `claude`, `codex`, or `agy`).
- **xAI Grok** does not rely on a local CLI warmup command; it operates in **Notify Only** mode via official reset schedules from `quota-resets.com`.

### 2. Add & Authenticate Isolated Accounts

1. Open **Overview** (or **Accounts**) and click **+ Add Account**.
2. Choose a vendor (**Google Antigravity**, **OpenAI Codex**, **xAI Grok**, or **Claude Code**), enter a short alias (up to 24 chars), and select a strategy template.
   - Each account automatically receives its own isolated profile directory and clean sandbox working directory — existing credentials outside the app are never read or overwritten.
3. Click the **Key (Auth Login)** button on the account card to open the built-in isolated terminal and complete OAuth sign-in, then click **Verify & Finish**.
   - Once verified, the app runs `/usage` inside that isolated environment to detect your account email, plan tier, and per-model quota buckets.

### 3. Configure Strategy Templates

Go to **Strategy Templates** to inspect, edit, duplicate, or create scheduling strategies:

- **Always Rolling (Recommended)**: Triggers immediately whenever a rolling window expires (`ready_idle`) or resets to full capacity (`100.00%`).
- **Workday Pre-warm**: Restricts auto-activation to your configured active hours and weekdays (default `07:30–21:30`; editable anytime, with one-click **Reset Default**).
- **Scheduled Times**: Triggers once per configured daily `HH:MM` checkpoint.
- **Notify Only**: Probes usage and sends reset alerts without automatically sending prompts.

When saving edits to a template, keep **Sync bound accounts** enabled to push updated schedules immediately to every linked account (paused accounts remain paused).

### 4. Monitor Quotas, Manual Trigger & Batch Control

- **Vendor Tabs (`Google Antigravity` · `OpenAI Codex` · `xAI Grok` · `Claude Code`)**: View real-time 5-hour & weekly remaining percentages (two-decimal precision), estimated reset countdowns, and window start times.
- **Manual Activation / Refresh**: Click **Refresh** on a card to probe `/usage` on demand, or **Trigger Now** when outside automatic policy windows; quota balances automatically re-probe and update right after activation.
- **Low-Quota Warnings, Exhaustion Guard & Exact Reset Wakeup**: Remaining quota `< 10.00%` turns amber, `< 1.00%` turns red and marks **Exhausted · Waiting Reset** (weekly `< 1.00%` also turns the paired 5h meter red). Background scheduling wakes precisely at each bucket's `resetAt` to probe `/usage` and open eligible windows (`Paused` / `Manual` accounts perform read-only refresh only).
- **Batch Manage & Reorder**: Use **Batch Select** to click cards and batch **Pause** / **Resume** accounts, or click **Reorder** to drag cards into your preferred order.

### 5. Audit Logs, Notifications & Auto-Updates

- **Audit Logs**: View every `/usage` probe, warmup trigger, auth event, token count, and cost record; logs persist across restarts in SQLite + `audit-logs.jsonl` (clickable **Open Log Folder**).
- **Settings**: Configure probe intervals (`30–3600s`), OS desktop notifications, optional webhooks (`https://`), EN/ZH language, dark/light theme, and **About → Check for Updates** for signed in-app upgrades. The **About** tab also includes a toggle for **Anonymous Install & Version Stats** (enabled by default, disable anytime; sends only a random install hash, OS/arch, and app version with zero account, email, or CLI data).

## Development

### Prerequisites

- Node.js >= 22 + `pnpm`
- Rust toolchain (`cargo`, `rustc`)
- macOS Xcode Command Line Tools (on macOS) / MSVC Build Tools + WebView2 (on Windows) / GTK & WebKitGTK dev packages (on Linux)

### Commands

```bash
pnpm install
pnpm typecheck
pnpm lint
pnpm test
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
```
