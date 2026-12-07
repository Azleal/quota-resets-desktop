# Changelog

All notable changes to **Quota Resets** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-07

First public release of **Quota Resets** — cross-platform desktop client built with **Tauri v2**, **Rust**, and **React / TypeScript**.

### Added

- **Multi-Account Physical Isolation (Zero Credential Custody)**:
  - Isolated runtime profiles and workspaces per account via vendor-native boundaries (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, isolated Antigravity profile/AppData directories).
  - Supports **Claude Code**, **OpenAI Codex**, **Google Antigravity (AGY)**, and **xAI Grok** (notify-only), with interactive in-app PTY terminal (`xterm.js`) for isolated CLI OAuth sign-in.
- **Accurate Quota Probing & Window Tracking**:
  - Interactive VT100/CSI terminal screen buffer (`VtScreen`) for reliable `/usage` TUI parsing without ANSI incremental redraw glitches.
  - Preserves two-decimal quota precision across 5-hour and weekly buckets, detects unstarted windows, auto-fills account email and plan tier, and immediately refreshes balances after manual or scheduled activations.
  - Marks depleted weekly quotas (`<= 0.50%`) cleanly and retains `Exhausted · Waiting Reset` countdowns until `/usage` confirms recovery.
- **Strategy Templates & Automated Guardrails**:
  - Editable built-in strategy templates (`Workday Prewarm`, `Always Rolling`, `Scheduled Times`, `Notify Only`) plus custom templates with reset-to-default and linked-account sync.
  - SQLite-backed per-cycle idempotency locks, empty sandbox execution, lowest-cost warmup model defaults, and fail-closed auth/rate-limit circuit breakers.
- **Desktop Dashboard, Tray & Persistence**:
  - Vendor-tabbed overview with official brand marks, category batch pause/resume, smooth drag-and-drop account reordering, system tray quick mode switcher, dark/light theme, and EN/ZH UI.
  - Dual SQLite + persistent JSONL audit log (`audit-logs.jsonl`) with token usage and cost summaries, native OS notifications, and SSRF-guarded webhook alerts.
- **Signed Auto-Updater & 6-Target Release Pipeline**:
  - Signed updates via Tauri Updater + Minisign with silent startup checks, non-blocking update banner, progress modal, restart-to-apply, and GitHub Releases fallback.
  - Cross-platform builds for macOS (`aarch64`, `x86_64`, `universal`), Windows (`x86_64`, `i686`), and Linux (`x86_64`).
