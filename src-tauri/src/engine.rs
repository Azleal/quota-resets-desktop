use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use chrono::{Duration, Local, Utc};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

use crate::db::{AuditLogRecord, DbHandle};
use crate::models::{AccountProfile, AccountView, DashboardSnapshot, TokenUsage};
use crate::notify::dispatch_notification;
use crate::providers::isolation::ensure_empty_sandbox_dir;
use crate::providers::{
    classify_cli_failure, get_adapter, sanitized_prompt, CliInvocation, FailureClass,
    ProbeOutcome, ProbeTransport,
};
use crate::pty_auth::run_pty_slash_probe;
use crate::pulse::{
    detect_newly_reset_providers, fetch_pulse_json, fetch_rss_pulse, PulseSyncOutcome,
};
use crate::scheduler::{
    evaluate_account_window, evaluate_auto_trigger, is_auto_policy_permitted, parse_rfc3339_utc,
    should_trigger_after_probe, AutoDecision,
};

pub struct DesktopEngine {
    pub db: Arc<DbHandle>,
    pub http: reqwest::Client,
    pub sandbox_root: PathBuf,
}

impl DesktopEngine {
    pub fn build_dashboard_snapshot(&self) -> Result<DashboardSnapshot, String> {
        let settings = self.db.get_settings()?;
        let accounts = self.db.list_accounts()?;
        let pulses = self.db.list_pulses()?;
        let logs = self.db.list_logs(100)?;
        let last_pulse_sync_at = self.db.get_kv("last_pulse_sync_at")?;
        let last_pulse_status = self.db.get_kv("last_pulse_status")?;

        let now = Utc::now();
        let account_views = accounts
            .into_iter()
            .map(|profile| {
                let adapter = get_adapter(profile.provider_id);
                let eval = evaluate_account_window(&profile, now);
                AccountView {
                    official_detail_url: profile.provider_id.detail_url(),
                    supports_auto_warmup: adapter.supports_auto_warmup(),
                    supports_auth_shell: adapter.supports_auth_shell(),
                    isolation_env_var: adapter.isolation_env_var().map(ToString::to_string),
                    status: eval.status,
                    remaining_seconds: eval.remaining_seconds,
                    profile,
                }
            })
            .collect();

        Ok(DashboardSnapshot {
            settings,
            accounts: account_views,
            pulses,
            logs,
            last_pulse_sync_at,
            last_pulse_status,
        })
    }

    pub async fn sync_pulse(&self, app: Option<&AppHandle>) -> Result<(), String> {
        let settings = self.db.get_settings()?;
        let prev_pulses = self.db.list_pulses()?;
        let prev_etag = self.db.get_kv("pulse_etag")?;

        let outcome = if settings.use_rss_fallback {
            fetch_rss_pulse(&self.http, &settings.rss_url, prev_etag.as_deref()).await
        } else {
            fetch_pulse_json(&self.http, &settings.pulse_url, prev_etag.as_deref()).await
        };

        let now_iso = Utc::now().to_rfc3339();
        let _ = self.db.set_kv("last_pulse_sync_at", &now_iso);

        match outcome {
            Ok(PulseSyncOutcome::NotModified { etag }) => {
                if let Some(e) = etag {
                    let _ = self.db.set_kv("pulse_etag", &e);
                }
                let _ = self.db.set_kv("last_pulse_status", "304 Not Modified");
                Ok(())
            }
            Ok(PulseSyncOutcome::Updated { providers, etag }) => {
                if let Some(e) = etag {
                    let _ = self.db.set_kv("pulse_etag", &e);
                }
                let _ = self.db.set_kv("last_pulse_status", "200 OK");
                let changed = detect_newly_reset_providers(&prev_pulses, &providers);
                self.db.save_pulses(&providers)?;
                for item in changed {
                    if let Some(pid) = crate::models::ProviderId::from_str_id(&item.provider_id) {
                        let msg = format!(
                            "官网检测到最新 Reset 更新 ({})，详情请访问 {}",
                            item.latest_reset_at.as_deref().unwrap_or("unknown"),
                            item.detail_url
                        );
                        let _ = self.db.append_log_record(&AuditLogRecord {
                            account_id: None,
                            provider_id: pid,
                            action: "pulse_update",
                            outcome: "ok",
                            message: &msg,
                            ..Default::default()
                        });
                        if let Some(handle) = app {
                            dispatch_notification(
                                handle,
                                &self.http,
                                &settings,
                                &format!("{} 官方 Reset 动态", item.display_name),
                                &msg,
                            )
                            .await;
                        }
                    }
                }
                if let Some(handle) = app {
                    let _ = handle.emit("dashboard-updated", ());
                }
                Ok(())
            }
            Err(err) => {
                let _ = self.db.set_kv("last_pulse_status", &err);
                Err(err)
            }
        }
    }

    pub async fn run_scheduler_tick(&self, app: &AppHandle) -> Result<(), String> {
        let settings = self.db.get_settings()?;
        let accounts = self.db.list_accounts()?;
        let now = Utc::now();

        for acc in accounts {
            let decision = evaluate_auto_trigger(&acc, settings.global_mode, now, &Local, |key| {
                self.db.has_idempotency_lock(key).unwrap_or(true)
            });

            if let AutoDecision::Trigger { window_key, reason } = decision {
                let _ = self
                    .execute_warmup(Some(app), &acc, &window_key, &reason, settings.dry_run)
                    .await;
            }
        }
        Ok(())
    }

    /// 定期轮询各账号的官方 CLI `/usage` / `usage --json` / `app-server`，实时更新余量并捕捉 100% 重置信号提前开窗。
    pub async fn run_probe_cycle(&self, app: Option<&AppHandle>) -> Result<(), String> {
        let settings = self.db.get_settings()?;
        let accounts = self.db.list_accounts()?;

        for acc in accounts {
            let adapter = get_adapter(acc.provider_id);
            if !adapter.supports_auto_warmup() || acc.circuit_broken {
                continue;
            }
            let prev_remaining = acc.remaining_percent;
            let Ok(outcome) = self.probe_account(app, &acc).await else {
                continue;
            };

            if let ProbeOutcome::UsageSnapshot {
                exhausted,
                remaining_percent,
                next_reset_at,
                ..
            } = outcome
            {
                if exhausted {
                    continue;
                }
                let now = Utc::now();
                let effective_reset = next_reset_at.as_deref().or(acc.next_reset_at.as_deref());
                let transitioned_to_full = prev_remaining.map(|p| p < 99.9).unwrap_or(false)
                    && remaining_percent.map(|c| c >= 99.9).unwrap_or(false);

                if !should_trigger_after_probe(prev_remaining, remaining_percent, effective_reset, now) {
                    continue;
                }

                // 查询更新后重新读取账号记录，若在耗时探针期间已被删除则安全跳过
                let Some(fresh) = self
                    .db
                    .list_accounts()?
                    .into_iter()
                    .find(|item| item.id == acc.id)
                else {
                    continue;
                };

                let policy = is_auto_policy_permitted(
                    &fresh,
                    settings.global_mode,
                    now,
                    &Local,
                    |key| self.db.has_idempotency_lock(key).unwrap_or(true),
                );
                let Ok((sched_key, _)) = policy else {
                    continue;
                };

                let window_key = sched_key.unwrap_or_else(|| {
                    if transitioned_to_full {
                        format!("{}:probe-reset:{}", fresh.id, now.format("%Y-%m-%d-%H-%M"))
                    } else {
                        format!("{}:probe-idle:{}", fresh.id, now.format("%Y-%m-%d-%H"))
                    }
                });
                let _ = self
                    .execute_warmup(
                        app,
                        &fresh,
                        &window_key,
                        "usage_probe_100pct_reset",
                        settings.dry_run,
                    )
                    .await;
            }
        }
        Ok(())
    }

    pub async fn execute_warmup(
        &self,
        app: Option<&AppHandle>,
        acc: &AccountProfile,
        window_key: &str,
        reason: &str,
        dry_run: bool,
    ) -> Result<String, String> {
        let adapter = get_adapter(acc.provider_id);
        let sandbox = ensure_empty_sandbox_dir(&self.sandbox_root, &acc.id)?;
        let invocation = adapter.build_warmup_command(acc, &sandbox)?;
        let sent_prompt = sanitized_prompt(&acc.prompt_text);
        let settings = self.db.get_settings()?;

        if !self.db.record_idempotency_lock(window_key, &acc.id)? {
            return Ok("Already triggered in this cycle (idempotent lock).".to_string());
        }

        if dry_run {
            let msg = format!(
                "[Dry-Run] {} 模拟唤醒 ({}) · cmd={} {:?}",
                acc.alias, reason, invocation.program, invocation.args
            );
            let _ = self.db.append_log_record(&AuditLogRecord {
                account_id: Some(&acc.id),
                provider_id: acc.provider_id,
                action: "warmup_dry_run",
                outcome: "ok",
                message: &msg,
                sent_prompt: Some(&sent_prompt),
                remaining_percent: acc.remaining_percent,
                duration_ms: Some(0),
                ..Default::default()
            });
            let now = Utc::now();
            let started_iso = now.to_rfc3339();
            let next_iso = if acc.window_duration_minutes > 0 {
                Some((now + Duration::minutes(i64::from(acc.window_duration_minutes))).to_rfc3339())
            } else {
                None
            };
            let _ = self
                .db
                .record_warmup_success(&acc.id, &started_iso, next_iso.as_deref());
            if let Some(handle) = app {
                dispatch_notification(
                    handle,
                    &self.http,
                    &settings,
                    &format!("{} Dry-Run 唤醒", acc.alias),
                    &msg,
                )
                .await;
                let _ = handle.emit("dashboard-updated", ());
            }
            return Ok(msg);
        }

        let started_at = Instant::now();
        let output = run_cli_invocation(&invocation, 25).await;
        let elapsed_ms = started_at.elapsed().as_millis() as i64;

        match output {
            Ok((code, stdout, _stderr)) if code == Some(0) => {
                let usage = adapter.parse_warmup_usage(&stdout);
                let now = Utc::now();
                let started_iso = now.to_rfc3339();
                let next_iso = if acc.window_duration_minutes > 0 {
                    Some((now + Duration::minutes(i64::from(acc.window_duration_minutes))).to_rfc3339())
                } else {
                    None
                };
                self.db
                    .record_warmup_success(&acc.id, &started_iso, next_iso.as_deref())?;

                let usage_suffix = format_usage_summary(&usage);
                let msg = if usage_suffix.is_empty() {
                    format!("{} 已成功激活新周期 ({})", acc.alias, reason)
                } else {
                    format!("{} 已成功激活新周期 ({}) · {}", acc.alias, reason, usage_suffix)
                };
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "warmup_sent",
                    outcome: "ok",
                    message: &msg,
                    sent_prompt: Some(&sent_prompt),
                    usage: Some(&usage),
                    remaining_percent: acc.remaining_percent,
                    duration_ms: Some(elapsed_ms),
                });
                if let Some(handle) = app {
                    dispatch_notification(handle, &self.http, &settings, "窗口已成功激活", &msg).await;
                    let _ = handle.emit("dashboard-updated", ());
                }
                Ok(msg)
            }
            Ok((code, stdout, stderr)) => {
                let class = classify_cli_failure(code, &stdout, &stderr);
                let detail = format!(
                    "exit={:?} {}",
                    code,
                    stderr.trim().chars().take(180).collect::<String>()
                );
                let (reason_text, exhausted, keep_lock, session_healthy) = match class {
                    FailureClass::AuthRequired => {
                        ("CLI 需要重新授权登录".to_string(), false, false, false)
                    }
                    FailureClass::RateLimited => (
                        "仍处于官方限流中，已熔断等待下次 Reset".to_string(),
                        true,
                        true,
                        true,
                    ),
                    FailureClass::Transient => (
                        format!("CLI 执行异常，已熔断停机: {detail}"),
                        false,
                        false,
                        true,
                    ),
                };
                if !keep_lock {
                    let _ = self.db.delete_idempotency_lock(window_key);
                }
                let _ = self
                    .db
                    .record_circuit_break(&acc.id, &reason_text, exhausted, session_healthy);
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "circuit_break",
                    outcome: "error",
                    message: &detail,
                    sent_prompt: Some(&sent_prompt),
                    remaining_percent: acc.remaining_percent,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
                if let Some(handle) = app {
                    dispatch_notification(
                        handle,
                        &self.http,
                        &settings,
                        &format!("{} 自动唤醒已熔断", acc.alias),
                        &reason_text,
                    )
                    .await;
                    let _ = handle.emit("dashboard-updated", ());
                }
                Err(detail)
            }
            Err(err) => {
                let _ = self.db.delete_idempotency_lock(window_key);
                let _ = self
                    .db
                    .record_circuit_break(&acc.id, &err, false, true);
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "circuit_break",
                    outcome: "error",
                    message: &err,
                    sent_prompt: Some(&sent_prompt),
                    remaining_percent: acc.remaining_percent,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
                if let Some(handle) = app {
                    dispatch_notification(
                        handle,
                        &self.http,
                        &settings,
                        &format!("{} 自动唤醒已熔断", acc.alias),
                        &err,
                    )
                    .await;
                    let _ = handle.emit("dashboard-updated", ());
                }
                Err(err)
            }
        }
    }

    pub async fn probe_account(
        &self,
        app: Option<&AppHandle>,
        acc: &AccountProfile,
    ) -> Result<ProbeOutcome, String> {
        let adapter = get_adapter(acc.provider_id);
        let sandbox = ensure_empty_sandbox_dir(&self.sandbox_root, &acc.id)?;
        let Some(spec) = adapter.build_probe_spec(acc, &sandbox)? else {
            return Ok(ProbeOutcome::Unsupported);
        };
        let started = Instant::now();

        let (code, stdout, stderr) = match spec.transport {
            ProbeTransport::Argv => run_cli_invocation(&spec.invocation, 15).await?,
            ProbeTransport::StdinJsonRpc { payload } => {
                run_jsonrpc_invocation(&spec.invocation, &payload, 15).await?
            }
            ProbeTransport::PtySlashCommand { command } => {
                let inv = spec.invocation.clone();
                let (pty_code, pty_out) = tokio::task::spawn_blocking(move || {
                    run_pty_slash_probe(&inv, &command, 14)
                })
                .await
                .map_err(|e| format!("PTY probe task failed: {e}"))??;
                (pty_code, pty_out, String::new())
            }
        };
        let elapsed_ms = started.elapsed().as_millis() as i64;

        let outcome = if code.is_some() && code != Some(0) && stdout.trim().is_empty() {
            let class = classify_cli_failure(code, &stdout, &stderr);
            let msg = stderr.trim().chars().take(160).collect::<String>();
            match class {
                FailureClass::AuthRequired => ProbeOutcome::AuthRequired(msg),
                FailureClass::RateLimited => ProbeOutcome::RateLimited(msg),
                FailureClass::Transient => ProbeOutcome::Failed(msg),
            }
        } else {
            adapter.parse_probe_stdout(&stdout)
        };

        let now = Utc::now();
        let now_iso = now.to_rfc3339();

        match &outcome {
            ProbeOutcome::UsageSnapshot {
                exhausted,
                remaining_percent,
                weekly_remaining_percent,
                next_reset_at,
                summary,
            } => {
                let future_reset = next_reset_at
                    .as_deref()
                    .filter(|raw| parse_rfc3339_utc(Some(raw)).map(|d| d > now).unwrap_or(false));
                let _ = self.db.record_probe_result(
                    &acc.id,
                    *exhausted,
                    *remaining_percent,
                    *weekly_remaining_percent,
                    future_reset,
                    true,
                    &now_iso,
                );
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "probe",
                    outcome: "ok",
                    message: summary,
                    remaining_percent: *remaining_percent,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
            }
            ProbeOutcome::AuthRequired(msg) => {
                let _ = self.db.record_probe_result(
                    &acc.id,
                    false,
                    None,
                    None,
                    None,
                    false,
                    &now_iso,
                );
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "probe",
                    outcome: "error",
                    message: msg,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
            }
            ProbeOutcome::RateLimited(msg) => {
                let _ = self.db.record_probe_result(
                    &acc.id,
                    true,
                    Some(0.0),
                    None,
                    None,
                    true,
                    &now_iso,
                );
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "probe",
                    outcome: "warn",
                    message: msg,
                    remaining_percent: Some(0.0),
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
            }
            ProbeOutcome::Failed(msg) => {
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "probe",
                    outcome: "error",
                    message: msg,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
            }
            ProbeOutcome::Unsupported => {}
        }

        if let Some(handle) = app {
            let _ = handle.emit("dashboard-updated", ());
        }
        Ok(outcome)
    }
}

fn format_usage_summary(usage: &TokenUsage) -> String {
    let mut parts = Vec::new();
    if let Some(t) = usage.total_tokens {
        parts.push(format!("{t} tokens"));
    } else if let (Some(i), Some(o)) = (usage.input_tokens, usage.output_tokens) {
        parts.push(format!("in:{i} out:{o}"));
    }
    if let Some(c) = usage.cost_usd {
        parts.push(format!("${c:.4}"));
    }
    parts.join(" · ")
}

/// 跨平台解析 CLI 可执行文件路径，弥补 macOS Finder `.app` 最小化 PATH 与 Windows `.cmd` 垫片差异。
pub fn resolve_cli_program(program: &str) -> PathBuf {
    let direct = Path::new(program);
    if direct.components().count() > 1 || direct.is_absolute() {
        return direct.to_path_buf();
    }

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_var));
    }

    #[cfg(not(windows))]
    {
        search_dirs.push(PathBuf::from("/opt/homebrew/bin"));
        search_dirs.push(PathBuf::from("/usr/local/bin"));
        if let Some(home) = dirs::home_dir() {
            search_dirs.push(home.join(".local/bin"));
            search_dirs.push(home.join(".npm-global/bin"));
            search_dirs.push(home.join(".cargo/bin"));
            let nvm_base = home.join(".nvm/versions/node");
            if let Ok(entries) = std::fs::read_dir(nvm_base) {
                for entry in entries.flatten() {
                    search_dirs.push(entry.path().join("bin"));
                }
            }
        }
        for dir in search_dirs {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            search_dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            search_dirs.push(PathBuf::from(local_appdata).join("Programs"));
        }
        if let Some(home) = dirs::home_dir() {
            search_dirs.push(home.join(".local\\bin"));
            search_dirs.push(home.join(".cargo\\bin"));
        }
        for dir in search_dirs {
            for ext in ["exe", "cmd", "bat"] {
                let candidate = dir.join(format!("{program}.{ext}"));
                if candidate.is_file() {
                    return candidate;
                }
            }
            let exact = dir.join(program);
            if exact.is_file() {
                return exact;
            }
        }
    }

    PathBuf::from(program)
}

async fn run_cli_invocation(
    inv: &CliInvocation,
    timeout_secs: u64,
) -> Result<(Option<i32>, String, String), String> {
    let resolved = resolve_cli_program(&inv.program);
    let mut cmd = Command::new(&resolved);
    cmd.args(&inv.args).current_dir(&inv.cwd);
    for (k, v) in &inv.env_vars {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let child_future = cmd.output();
    let out = timeout(std::time::Duration::from_secs(timeout_secs), child_future)
        .await
        .map_err(|_| {
            format!(
                "CLI '{}' timed out after {}s",
                resolved.display(),
                timeout_secs
            )
        })?
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;

    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Ok((out.status.code(), stdout, stderr))
}

/// 面向持续运行型 stdio JSON-RPC 服务（如 `codex app-server --listen stdio://`）的流式调用：
/// 写入初始化与查询请求后逐行读取响应，一旦收到目标回复或错误立即结束并清理子进程。
async fn run_jsonrpc_invocation(
    inv: &CliInvocation,
    payload: &str,
    timeout_secs: u64,
) -> Result<(Option<i32>, String, String), String> {
    let resolved = resolve_cli_program(&inv.program);
    let mut cmd = Command::new(&resolved);
    cmd.args(&inv.args)
        .current_dir(&inv.cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in &inv.env_vars {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;

    let mut stdin = child.stdin.take();
    if let Some(ref mut sin) = stdin {
        let _ = sin.write_all(payload.as_bytes()).await;
        let _ = sin.flush().await;
    }

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "missing stdout pipe".to_string())?;
    let stderr_handle = child.stderr.take().map(|mut serr| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 2048];
            while buf.len() < 32_768 {
                match serr.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let mut reader = BufReader::new(stdout_pipe);
    let mut lines = String::new();

    let read_res = timeout(std::time::Duration::from_secs(timeout_secs), async {
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            lines.push_str(&line);
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) {
                let is_target_id = val.get("id").and_then(|v| v.as_i64()) == Some(2);
                let has_limits = val.pointer("/result/rateLimits").is_some();
                if is_target_id || has_limits {
                    break;
                }
            }
        }
    })
    .await;

    drop(stdin);
    let _ = child.kill().await;
    let status = child.wait().await.ok().and_then(|s| s.code());
    let stderr_text = match stderr_handle {
        Some(h) => timeout(std::time::Duration::from_millis(500), h)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default(),
        None => String::new(),
    };
    if read_res.is_err() && lines.trim().is_empty() {
        return Err(format!(
            "CLI '{}' RPC timed out after {}s: {}",
            resolved.display(),
            timeout_secs,
            stderr_text.trim().chars().take(120).collect::<String>()
        ));
    }
    Ok((status, lines, stderr_text))
}
