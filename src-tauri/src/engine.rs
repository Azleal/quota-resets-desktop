use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use chrono::{Duration, Local, Utc};
use tauri::{AppHandle, Emitter};
use tokio::process::Command;
use tokio::time::timeout;

use crate::db::DbHandle;
use crate::models::{AccountProfile, AccountView, DashboardSnapshot};
use crate::notify::dispatch_notification;
use crate::providers::isolation::ensure_empty_sandbox_dir;
use crate::providers::{classify_cli_failure, get_adapter, CliInvocation, FailureClass, ProbeOutcome};
use crate::pulse::{
    detect_newly_reset_providers, fetch_pulse_json, fetch_rss_pulse, PulseSyncOutcome,
};
use crate::scheduler::{evaluate_account_window, evaluate_auto_trigger, AutoDecision};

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
                        let _ = self.db.append_log(None, pid, "pulse_update", "ok", &msg, None);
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
        let settings = self.db.get_settings()?;

        if !self.db.record_idempotency_lock(window_key, &acc.id)? {
            return Ok("Already triggered in this cycle (idempotent lock).".to_string());
        }

        if dry_run {
            let msg = format!(
                "[Dry-Run] {} 模拟唤醒成功 ({})：cwd={}, cmd={} {:?}",
                acc.alias,
                reason,
                invocation.cwd.display(),
                invocation.program,
                invocation.args
            );
            let _ = self
                .db
                .append_log(Some(&acc.id), acc.provider_id, "warmup_dry_run", "ok", &msg, Some(0));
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
                dispatch_notification(handle, &self.http, &settings, &format!("{} Dry-Run 唤醒", acc.alias), &msg).await;
                let _ = handle.emit("dashboard-updated", ());
            }
            return Ok(msg);
        }

        let started_at = Instant::now();
        let output = run_cli_invocation(&invocation, 25).await;
        let elapsed_ms = started_at.elapsed().as_millis() as i64;

        match output {
            Ok((code, _stdout, _stderr)) if code == Some(0) => {
                let now = Utc::now();
                let started_iso = now.to_rfc3339();
                let next_iso = if acc.window_duration_minutes > 0 {
                    Some((now + Duration::minutes(i64::from(acc.window_duration_minutes))).to_rfc3339())
                } else {
                    None
                };
                self.db
                    .record_warmup_success(&acc.id, &started_iso, next_iso.as_deref())?;

                let msg = format!("{} 已成功激活新周期 ({})", acc.alias, reason);
                let _ = self.db.append_log(
                    Some(&acc.id),
                    acc.provider_id,
                    "warmup_sent",
                    "ok",
                    &msg,
                    Some(elapsed_ms),
                );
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
                let (reason_text, exhausted, keep_lock) = match class {
                    FailureClass::AuthRequired => ("CLI 需要重新授权登录".to_string(), false, false),
                    FailureClass::RateLimited => (
                        "仍处于官方限流中，已熔断等待下次 Reset".to_string(),
                        true,
                        true,
                    ),
                    FailureClass::Transient => (
                        format!("CLI 执行异常，已熔断停机: {detail}"),
                        false,
                        false,
                    ),
                };
                if !keep_lock {
                    let _ = self.db.delete_idempotency_lock(window_key);
                }
                let _ = self.db.record_circuit_break(&acc.id, &reason_text, exhausted);
                let _ = self.db.append_log(
                    Some(&acc.id),
                    acc.provider_id,
                    "circuit_break",
                    "error",
                    &detail,
                    Some(elapsed_ms),
                );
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
                let _ = self.db.record_circuit_break(&acc.id, &err, false);
                let _ = self.db.append_log(
                    Some(&acc.id),
                    acc.provider_id,
                    "circuit_break",
                    "error",
                    &err,
                    Some(elapsed_ms),
                );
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

    pub async fn probe_account(&self, acc: &AccountProfile) -> Result<ProbeOutcome, String> {
        let adapter = get_adapter(acc.provider_id);
        let sandbox = ensure_empty_sandbox_dir(&self.sandbox_root, &acc.id)?;
        let Some(inv) = adapter.build_probe_command(acc, &sandbox)? else {
            return Ok(ProbeOutcome::Unsupported);
        };
        let started = Instant::now();
        let (code, stdout, stderr) = run_cli_invocation(&inv, 15).await?;
        let elapsed_ms = started.elapsed().as_millis() as i64;
        if code != Some(0) {
            let class = classify_cli_failure(code, &stdout, &stderr);
            let msg = stderr.trim().chars().take(160).collect::<String>();
            let _ = self
                .db
                .append_log(Some(&acc.id), acc.provider_id, "probe", "error", &msg, Some(elapsed_ms));
            return Ok(match class {
                FailureClass::AuthRequired => ProbeOutcome::AuthRequired(msg),
                FailureClass::RateLimited => ProbeOutcome::RateLimited(msg),
                FailureClass::Transient => ProbeOutcome::Failed(msg),
            });
        }

        let outcome = adapter.parse_probe_stdout(&stdout);
        if let ProbeOutcome::UsageJson { exhausted, ref summary } = outcome {
            let _ = self
                .db
                .record_probe_result(&acc.id, exhausted, &Utc::now().to_rfc3339());
            let _ = self
                .db
                .append_log(Some(&acc.id), acc.provider_id, "probe", "ok", summary, Some(elapsed_ms));
        }
        Ok(outcome)
    }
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
        .map_err(|_| format!("CLI '{}' timed out after {}s", resolved.display(), timeout_secs))?
        .map_err(|e| format!("Failed to spawn '{}': {e}", resolved.display()))?;

    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Ok((out.status.code(), stdout, stderr))
}
