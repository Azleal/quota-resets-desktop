use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::{Duration, Local, Utc};
use tauri::{AppHandle, Emitter};

use crate::cli_runner::{run_cli_invocation, run_jsonrpc_invocation};
use crate::db::{AuditLogRecord, DbHandle};
use crate::models::{AccountProfile, AccountView, DashboardSnapshot};
use crate::notify::dispatch_notification;
use crate::providers::isolation::resolve_account_sandbox_dir;
use crate::providers::{
    classify_cli_failure, get_adapter, sanitized_prompt, FailureClass, ProbeOutcome, ProbeTransport,
};
use crate::pty_auth::run_pty_slash_probe;
use crate::pulse::{
    detect_newly_reset_providers, fetch_pulse_json, PulseSyncOutcome, BUILTIN_PULSE_URL,
};
use crate::scheduler::{
    evaluate_account_window, evaluate_auto_trigger, format_policy_block_reason,
    format_usage_summary, is_auto_policy_permitted, parse_rfc3339_utc, should_trigger_after_probe,
    should_trigger_group_bucket, slugify_group, AutoDecision,
};

const AUTH_FAIL_STREAK_THRESHOLD: u32 = 3;

pub struct DesktopEngine {
    pub db: Arc<DbHandle>,
    pub http: reqwest::Client,
    pub sandbox_root: PathBuf,
    account_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    auth_fail_streaks: Mutex<HashMap<String, u32>>,
}

impl DesktopEngine {
    pub fn new(db: Arc<DbHandle>, http: reqwest::Client, sandbox_root: PathBuf) -> Self {
        Self {
            db,
            http,
            sandbox_root,
            account_locks: Mutex::new(HashMap::new()),
            auth_fail_streaks: Mutex::new(HashMap::new()),
        }
    }

    pub fn record_auth_failure_and_should_invalidate(&self, acc: &AccountProfile) -> bool {
        let mut streaks = self
            .auth_fail_streaks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let count = streaks.entry(acc.id.clone()).or_insert(0);
        *count = count.saturating_add(1);
        let previously_healthy = acc.session_healthy && acc.last_probe_at.is_some();
        !previously_healthy || *count >= AUTH_FAIL_STREAK_THRESHOLD
    }

    pub fn reset_auth_failure_streak(&self, account_id: &str) {
        if let Ok(mut streaks) = self.auth_fail_streaks.lock() {
            streaks.remove(account_id);
        }
    }

    async fn lock_account(&self, account_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let mutex = {
            let mut map = self
                .account_locks
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            map.entry(account_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };
        mutex.lock_owned().await
    }

    pub fn build_dashboard_snapshot(&self) -> Result<DashboardSnapshot, String> {
        let settings = self.db.get_settings()?;
        let accounts = self.db.list_accounts()?;
        let templates = self.db.list_templates()?;
        let pulses = self.db.list_pulses()?;
        let logs = self.db.list_logs(500)?;
        let log_file_path = self
            .db
            .log_file_path()
            .map(|p| p.to_string_lossy().into_owned());
        let last_pulse_sync_at = self.db.get_kv("last_pulse_sync_at")?;
        let last_pulse_status = self.db.get_kv("last_pulse_status")?;

        let now = Utc::now();
        let account_views = accounts
            .into_iter()
            .map(|profile| {
                let adapter = get_adapter(profile.provider_id);
                let eval = evaluate_account_window(&profile, now);
                let auto_block_reason = match is_auto_policy_permitted(
                    &profile,
                    settings.global_mode,
                    now,
                    &Local,
                    |key| self.db.has_idempotency_lock(key).unwrap_or(false),
                ) {
                    Ok(_) => None,
                    Err(code) => format_policy_block_reason(&profile, code),
                };
                AccountView {
                    official_detail_url: profile.provider_id.detail_url(),
                    supports_auto_warmup: adapter.supports_auto_warmup(),
                    supports_auth_shell: adapter.supports_auth_shell(),
                    isolation_env_var: adapter.isolation_env_var().map(ToString::to_string),
                    status: eval.status,
                    remaining_seconds: eval.remaining_seconds,
                    auto_block_reason,
                    profile,
                }
            })
            .collect();

        Ok(DashboardSnapshot {
            settings,
            accounts: account_views,
            templates,
            pulses,
            logs,
            log_file_path,
            last_pulse_sync_at,
            last_pulse_status,
        })
    }

    pub async fn sync_pulse(&self, app: Option<&AppHandle>) -> Result<(), String> {
        let settings = self.db.get_settings()?;
        let prev_pulses = self.db.list_pulses()?;
        let prev_etag = self.db.get_kv("pulse_etag")?;

        let outcome = fetch_pulse_json(&self.http, BUILTIN_PULSE_URL, prev_etag.as_deref()).await;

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
                            "官网兜底检测到最新 Reset ({})，详情请访问 {}",
                            item.latest_reset_at.as_deref().unwrap_or("unknown"),
                            item.detail_url
                        );
                        let _ = self.db.append_log_record(&AuditLogRecord {
                            account_id: None,
                            provider_id: pid,
                            action: "pulse_fallback",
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
        let accounts = self.db.list_accounts()?;
        for acc in accounts {
            let _guard = self.lock_account(&acc.id).await;
            let settings = self.db.get_settings()?;
            let Some(latest) = self
                .db
                .list_accounts()?
                .into_iter()
                .find(|a| a.id == acc.id)
            else {
                continue;
            };
            let now = Utc::now();
            let decision = evaluate_auto_trigger(&latest, settings.global_mode, now, &Local, |key| {
                self.db.has_idempotency_lock(key).unwrap_or(true)
            });

            if let AutoDecision::Trigger { window_key, reason } = decision {
                let _ = self
                    .execute_warmup(Some(app), &latest, &window_key, &reason, None, None)
                    .await;
            }
        }
        Ok(())
    }

    pub async fn run_probe_cycle(&self, app: Option<&AppHandle>) -> Result<(), String> {
        let accounts = self.db.list_accounts()?;
        for acc in accounts {
            let adapter = get_adapter(acc.provider_id);
            if !adapter.supports_auto_warmup()
                || acc.circuit_broken
                || matches!(acc.trigger_mode, crate::models::TriggerMode::Paused)
            {
                continue;
            }
            let _ = self.probe_and_maybe_warmup(app, &acc.id).await;
        }
        Ok(())
    }

    pub async fn trigger_manual_warmup(
        &self,
        app: Option<&AppHandle>,
        account_id: &str,
    ) -> Result<String, String> {
        let _guard = self.lock_account(account_id).await;
        let acc = self
            .db
            .list_accounts()?
            .into_iter()
            .find(|a| a.id == account_id)
            .ok_or_else(|| "Account not found".to_string())?;
        let manual_key = format!("{}:manual:{}", acc.id, Utc::now().timestamp_millis());
        let msg = self
            .execute_warmup(app, &acc, &manual_key, "manual_trigger", None, None)
            .await?;
        let _ = self.probe_account(app, &acc).await;
        Ok(msg)
    }

    /// 对单个账号执行完整「官方 CLI 余量探针 → 分模型组检测未开窗/重置 → 自动激活」流水线（账号级互斥保护）。
    pub async fn probe_and_maybe_warmup(
        &self,
        app: Option<&AppHandle>,
        account_id: &str,
    ) -> Result<ProbeOutcome, String> {
        let _guard = self.lock_account(account_id).await;

        let Some(acc) = self
            .db
            .list_accounts()?
            .into_iter()
            .find(|item| item.id == account_id)
        else {
            return Err("Account not found".to_string());
        };

        let prev_remaining = acc.remaining_percent;
        let prev_groups = acc.quota_groups.clone();
        let outcome = self.probe_account(app, &acc).await?;

        let ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent,
            ref next_reset_at,
            ref quota_groups,
            ..
        } = outcome
        else {
            return Ok(outcome);
        };

        if exhausted {
            return Ok(outcome);
        }

        let Some(fresh) = self
            .db
            .list_accounts()?
            .into_iter()
            .find(|item| item.id == acc.id)
        else {
            return Ok(outcome);
        };

        let settings = self.db.get_settings()?;
        let now = Utc::now();
        let policy = is_auto_policy_permitted(
            &fresh,
            settings.global_mode,
            now,
            &Local,
            |key| self.db.has_idempotency_lock(key).unwrap_or(true),
        );
        let Ok((sched_key, _)) = policy else {
            return Ok(outcome);
        };

        let cooldown_mins = i64::from(fresh.window_duration_minutes).max(60);
        let mut triggered_any_group = false;
        let mut loop_errored = false;

        if !quota_groups.is_empty() {
            for group in quota_groups {
                let Some(ref curr_5h) = group.five_hour else {
                    continue;
                };
                let prev_5h = prev_groups
                    .iter()
                    .find(|g| g.group_name == group.group_name)
                    .and_then(|g| g.five_hour.as_ref());

                if !should_trigger_group_bucket(prev_5h, curr_5h, now) {
                    continue;
                }

                let group_slug = slugify_group(&group.group_name);
                let group_prefix = format!("{}:{}:", fresh.id, group_slug);
                let recent_group_lock = self
                    .db
                    .latest_lock_time_for_prefix(&group_prefix)
                    .ok()
                    .flatten()
                    .and_then(|ts| parse_rfc3339_utc(Some(&ts)));

                let transitioned = prev_5h.map(|b| b.remaining_percent < 99.9).unwrap_or(false);
                if let Some(lock_at) = recent_group_lock {
                    let age = now - lock_at;
                    // 刚在 2 分钟内激活过则跳过防止连发；
                    // 若既非刚从消耗态恢复到 100%，CLI 也未明确标为未开窗 (unstarted)，才按完整周期冷却防抖
                    if age < Duration::minutes(2)
                        || (!transitioned && !curr_5h.unstarted && age < Duration::minutes(cooldown_mins))
                    {
                        continue;
                    }
                }

                // 若当前已持有尚未过期的账号级全局激活锁且仅因缺少 group 锁（且并非 unstarted/恢复），尊重周期冷却
                if !transitioned
                    && !curr_5h.unstarted
                    && recent_group_lock.is_none()
                    && quota_groups.len() == 1
                    && parse_rfc3339_utc(fresh.next_reset_at.as_deref())
                        .map(|t| t > now)
                        .unwrap_or(false)
                {
                    continue;
                }

                let window_key = sched_key
                    .as_ref()
                    .map(|k| format!("{k}:{group_slug}"))
                    .unwrap_or_else(|| format!("{group_prefix}{}", now.timestamp_millis()));

                match self
                    .execute_warmup(
                        app,
                        &fresh,
                        &window_key,
                        "usage_probe_100pct_reset",
                        group.warmup_model.as_deref(),
                        Some(&group.group_name),
                    )
                    .await
                {
                    Ok(_) => triggered_any_group = true,
                    Err(_) => {
                        loop_errored = true;
                        break;
                    }
                }
            }

            if triggered_any_group {
                if let Some(ref sk) = sched_key {
                    let _ = self.db.record_idempotency_lock(sk, &fresh.id);
                }
            }
        }

        if !triggered_any_group && !loop_errored && quota_groups.is_empty() {
            let effective_reset = next_reset_at.as_deref().or(fresh.next_reset_at.as_deref());
            if should_trigger_after_probe(prev_remaining, remaining_percent, effective_reset, now) {
                let transitioned = prev_remaining.map(|p| p < 99.9).unwrap_or(false);
                let prefix = format!("{}:probe:", fresh.id);
                let recent_lock = self
                    .db
                    .latest_lock_time_for_prefix(&prefix)
                    .ok()
                    .flatten()
                    .and_then(|ts| parse_rfc3339_utc(Some(&ts)));

                let blocked_by_cooldown = recent_lock
                    .map(|t| {
                        let age = now - t;
                        age < Duration::minutes(2)
                            || (!transitioned && age < Duration::minutes(cooldown_mins))
                    })
                    .unwrap_or(false);

                if !blocked_by_cooldown {
                    let window_key = sched_key
                        .unwrap_or_else(|| format!("{prefix}{}", now.timestamp_millis()));
                    let _ = self
                        .execute_warmup(
                            app,
                            &fresh,
                            &window_key,
                            "usage_probe_100pct_reset",
                            None,
                            None,
                        )
                        .await;
                }
            }
        }

        if triggered_any_group && !loop_errored {
            if let Some(reloaded) = self
                .db
                .list_accounts()?
                .into_iter()
                .find(|item| item.id == acc.id)
            {
                let _ = self.probe_account(app, &reloaded).await;
            }
        }

        Ok(outcome)
    }

    pub async fn execute_warmup(
        &self,
        app: Option<&AppHandle>,
        acc: &AccountProfile,
        window_key: &str,
        reason: &str,
        model_override: Option<&str>,
        group_label: Option<&str>,
    ) -> Result<String, String> {
        let adapter = get_adapter(acc.provider_id);
        let sandbox = resolve_account_sandbox_dir(&self.sandbox_root, acc)?;
        let invocation =
            adapter.build_warmup_command_for_model(acc, &sandbox, model_override)?;
        let raw_prompt = sanitized_prompt(&acc.prompt_text);
        let logged_prompt = match model_override {
            Some(m) => format!("{raw_prompt} [model: {m}]"),
            None => raw_prompt,
        };
        let settings = self.db.get_settings()?;

        if !self.db.record_idempotency_lock(window_key, &acc.id)? {
            return Ok("Already triggered in this cycle (idempotent lock).".to_string());
        }

        let started_at = Instant::now();
        let output = run_cli_invocation(&invocation, 25).await;
        let elapsed_ms = started_at.elapsed().as_millis() as i64;

        match output {
            Ok((Some(0), stdout, _stderr)) => {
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
                let group_prefix = group_label
                    .map(|g| format!("[{g}] "))
                    .unwrap_or_default();
                let msg = if usage_suffix.is_empty() {
                    format!("{}{} 已成功激活新周期 ({})", group_prefix, acc.alias, reason)
                } else {
                    format!(
                        "{}{} 已成功激活新周期 ({}) · {}",
                        group_prefix, acc.alias, reason, usage_suffix
                    )
                };
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "warmup_sent",
                    outcome: "ok",
                    message: &msg,
                    sent_prompt: Some(&logged_prompt),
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
                        let invalidate = self.record_auth_failure_and_should_invalidate(acc);
                        if invalidate {
                            ("CLI 需要重新授权登录".to_string(), false, false, false)
                        } else {
                            (
                                format!("单次鉴权状态波动，待复核: {detail}"),
                                false,
                                false,
                                true,
                            )
                        }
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
                    sent_prompt: Some(&logged_prompt),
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
                let _ = self.db.record_circuit_break(&acc.id, &err, false, true);
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "circuit_break",
                    outcome: "error",
                    message: &err,
                    sent_prompt: Some(&logged_prompt),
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
        let sandbox = resolve_account_sandbox_dir(&self.sandbox_root, acc)?;
        let Some(spec) = adapter.build_probe_spec(acc, &sandbox)? else {
            return Ok(ProbeOutcome::Unsupported);
        };
        let started = Instant::now();

        let (code, stdout, stderr) = match spec.transport {
            ProbeTransport::Argv => run_cli_invocation(&spec.invocation, 15).await?,
            ProbeTransport::StdinJsonRpc { payload } => {
                run_jsonrpc_invocation(&spec.invocation, &payload, 15).await?
            }
            ProbeTransport::PtySlashCommand {
                pre_command,
                command,
            } => {
                let inv = spec.invocation.clone();
                let (pty_code, pty_out) = tokio::task::spawn_blocking(move || {
                    run_pty_slash_probe(&inv, pre_command.as_deref(), &command, 20)
                })
                .await
                .map_err(|e| format!("PTY probe task failed: {e}"))??;
                (pty_code, pty_out, String::new())
            }
        };
        let elapsed_ms = started.elapsed().as_millis() as i64;

        let mut outcome = if code.is_some() && code != Some(0) && stdout.trim().is_empty() {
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

        if let ProbeOutcome::UsageSnapshot {
            ref mut account_email,
            ref mut plan_tier,
            ..
        } = outcome
        {
            if account_email.is_none() || plan_tier.is_none() {
                if let Ok(Some(id_inv)) = adapter.build_identity_command(acc, &sandbox) {
                    if let Ok((id_code, id_out, _)) = run_cli_invocation(&id_inv, 6).await {
                        if id_code == Some(0) {
                            let (parsed_email, parsed_tier) = adapter.parse_identity_stdout(&id_out);
                            if account_email.is_none() {
                                *account_email = parsed_email;
                            }
                            if plan_tier.is_none() {
                                *plan_tier = parsed_tier;
                            }
                        }
                    }
                }
            }
        }

        let now = Utc::now();
        let now_iso = now.to_rfc3339();

        match &outcome {
            ProbeOutcome::UsageSnapshot {
                exhausted,
                remaining_percent,
                weekly_remaining_percent,
                next_reset_at,
                account_email,
                plan_tier,
                quota_groups,
                summary,
            } => {
                let future_reset = next_reset_at
                    .as_deref()
                    .filter(|raw| parse_rfc3339_utc(Some(raw)).map(|d| d > now).unwrap_or(false));
                self.reset_auth_failure_streak(&acc.id);
                let _ = self.db.record_probe_result(
                    &acc.id,
                    *exhausted,
                    *remaining_percent,
                    *weekly_remaining_percent,
                    future_reset,
                    true,
                    &now_iso,
                    account_email.as_deref(),
                    plan_tier.as_deref(),
                    quota_groups,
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
                let invalidate = self.record_auth_failure_and_should_invalidate(acc);
                if invalidate {
                    let _ = self.db.record_probe_result(
                        &acc.id,
                        false,
                        None,
                        None,
                        None,
                        false,
                        &now_iso,
                        None,
                        None,
                        &[],
                    );
                }
                let warn_msg;
                let (log_outcome, log_msg): (&str, &str) = if invalidate {
                    ("error", msg.as_str())
                } else {
                    warn_msg = format!("单次鉴权探测波动（已保留原健康会话，待后续复核）: {msg}");
                    ("warn", warn_msg.as_str())
                };
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "probe",
                    outcome: log_outcome,
                    message: log_msg,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
            }
            ProbeOutcome::RateLimited(msg) => {
                self.reset_auth_failure_streak(&acc.id);
                let _ = self.db.record_probe_result(
                    &acc.id,
                    true,
                    Some(0.0),
                    None,
                    None,
                    true,
                    &now_iso,
                    None,
                    None,
                    &[],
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
