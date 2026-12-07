# Quota Resets

Cross-platform desktop client (**Tauri v2 + Rust + React/TypeScript**) for **macOS**, **Windows**, and **Linux**, built to track AI coding agent quota reset schedules and automatically open eligible rolling quota windows with minimal-cost isolated pings.

Website & official global reset tracker: [https://quota-resets.com](https://quota-resets.com)

## Core Features

- **Menu Bar / System Tray Resident + Full Desktop Window**:
  - Layout inspired by [cc-switch](https://github.com/farion1231/cc-switch): glanceable tray controls (`Auto` / `Scheduled` / `Manual` / `Paused`), plus a clean sidebar + two-column vendor/account overview window.
- **Multi-Account Isolation (Zero Credential Custody)**:
  - Run multiple independent account profiles per vendor concurrently (e.g., 2 OpenAI Codex accounts, 3 Google Antigravity accounts, multiple Claude Code accounts).
  - Isolates runtime profiles via official directory/environment boundaries (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, per-account AGY profile directories) without ever reading or storing OAuth tokens, cookies, or private keys.
- **Smart Trigger Modes & Templates**:
  - **Workday Pre-warm** (active hours, e.g., `07:30–21:00` on weekdays so overnight resets don't burn a daytime window early)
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
  - Native macOS Notification Center / Windows Toast alerts, plus optional local direct webhooks (Bark, Telegram, Discord, Slack, Feishu).

- **Signed Releases & Auto-Updater**:
  - Prebuilt installers and signed updater bundles for **macOS** (Apple Silicon, Intel, Universal), **Windows** (`x64`, `x86`), and **Linux** (`x86_64` AppImage/deb/rpm) via [GitHub Releases](https://github.com/Azleal/quota-resets-desktop/releases).

## Development

### Prerequisites

- Node.js >= 22 + `pnpm`
- Rust toolchain (`cargo`, `rustc`)
- macOS Xcode Command Line Tools (on macOS) / MSVC Build Tools + WebView2 (on Windows)

### Commands

```bash
pnpm install
pnpm typecheck
pnpm lint
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
```
