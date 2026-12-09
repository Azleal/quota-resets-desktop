use std::time::Instant;

use chrono::Utc;
use tauri::{AppHandle, Emitter};

use crate::cli_runner::{run_cli_invocation, run_jsonrpc_invocation};
use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::{AccountProfile, AppSettings};
use crate::notify::dispatch_notification;
use crate::providers::isolation::resolve_account_sandbox_dir;
use crate::providers::{
    classify_cli_failure, get_adapter, sanitized_prompt, FailureClass, ProbeOutcome, ProbeTransport,
};
use crate::pty_auth::run_pty_slash_probe;
use crate::recovery::{
    compute_next_retry_outcome, should_trip_account_circuit, ACCOUNT_BACKOFF_SCOPE,
    RETRY_BACKOFF_MINS,
};
use crate::scheduler::{
    format_usage_summary, parse_rfc3339_utc, resolve_warmup_window_timestamps, slugify_group,
};

pub fn sanitize_webhook_detail(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(200));
    for word in raw.split_whitespace() {
        let stripped = word.trim_matches(|c: char| matches!(c, '\'' | '"' | '(' | ')' | '[' | ']' | ',' | ';'));
        let lower = stripped.to_ascii_lowercase();
        let has_win_drive_path = {
            let bytes = stripped.as_bytes();
            bytes.windows(3).any(|w| {
                w[0].is_ascii_alphabetic() && w[1] == b':' && (w[2] == b'\\' || w[2] == b'/')
            })
        };
        let masked = if stripped.contains("/Users/")
            || stripped.contains("/home/")
            || has_win_drive_path
        {
            "<local-path>"
        } else if lower.contains("sk-") || lower.contains("bearer") {
            "<redacted>"
        } else {
            word
        };
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(masked);
        if out.chars().count() >= 180 {
            break;
        }
    }
    out
}

fn spawn_notification(
    app: Option<&AppHandle>,
    http: &reqwest::Client,
    settings: &crate::models::AppSettings,
    title: String,
    body: String,
) {
    let Some(handle) = app else {
        return;
    };
    let h_clone = handle.clone();
    let http_clone = http.clone();
    let settings_clone = settings.clone();
    tokio::spawn(async move {
        dispatch_notification(&h_clone, &http_clone, &settings_clone, &title, &body).await;
    });
}

impl DesktopEngine {
    /// 激活触发成功后立即重新读取账号并对官方 CLI `/usage` 复探余量；若上游尚在延迟入账，额外等待并重试一次。
    pub(crate) async fn probe_after_warmup(
        &self,
        app: Option<&AppHandle>,
        account_id: &str,
        was_full_or_unstarted: bool,
    ) -> Option<ProbeOutcome> {
        let fresh = self
            .db
            .list_accounts()
            .ok()?
            .into_iter()
            .find(|item| item.id == account_id)?;
        let first = self.probe_account(app, &fresh).await.ok()?;
        let still_full = match &first {
            ProbeOutcome::UsageSnapshot {
                remaining_percent,
                quota_groups,
                ..
            } => {
                remaining_percent.is_some_and(|p| p >= 99.99)
                    && quota_groups.iter().all(|g| {
                        g.five_hour
                            .as_ref()
                            .is_none_or(|b| b.remaining_percent >= 99.99)
                    })
            }
            _ => false,
        };
        if was_full_or_unstarted && still_full {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            if let Ok(Some(reloaded)) = self
                .db
                .list_accounts()
                .map(|list| list.into_iter().find(|item| item.id == account_id))
            {
                if let Ok(second) = self.probe_account(app, &reloaded).await {
                    return Some(second);
                }
            }
        }
        Some(first)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_retryable_failure(
        &self,
        app: Option<&AppHandle>,
        acc: &AccountProfile,
        scope_key: &str,
        group_label: Option<&str>,
        window_key: &str,
        logged_prompt: &str,
        detail: &str,
        elapsed_ms: i64,
        settings: &AppSettings,
    ) {
        let _ = self.db.delete_idempotency_lock(window_key);
        let now = Utc::now();
        let prev = self.db.get_backoff_state(&acc.id, scope_key).ok().flatten();
        let transition =
            compute_next_retry_outcome(&acc.id, scope_key, prev.as_ref(), now, detail);
        let _ = self.db.upsert_backoff_state(&transition.next_state);
        let scope_prefix = group_label
            .map(|g| format!("[{g}] "))
            .unwrap_or_default();
        let safe_detail = sanitize_webhook_detail(detail);

        if transition.next_state.circuit_broken {
            let all_states = self
                .db
                .list_backoff_states_for_account(&acc.id)
                .unwrap_or_default();
            if should_trip_account_circuit(acc, &all_states) {
                let reason_text = format!("{scope_prefix}连续重试失败，已熔断待自动试探: {detail}");
                let _ = self.db.record_circuit_break(&acc.id, &reason_text, false, true);
            }
            if transition.should_notify {
                let msg = format!(
                    "{scope_prefix}重试耗尽({}/{}次)，已进入熔断并在 {} 分钟后自动试探: {detail}",
                    RETRY_BACKOFF_MINS.len(),
                    RETRY_BACKOFF_MINS.len(),
                    transition.delay_minutes
                );
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "circuit_break",
                    outcome: "error",
                    message: &msg,
                    sent_prompt: Some(logged_prompt),
                    remaining_percent: acc.remaining_percent,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
                spawn_notification(
                    app,
                    &self.http,
                    settings,
                    format!("{} 自动唤醒已熔断", acc.alias),
                    format!("{scope_prefix}已进入熔断（{} 分钟后自动试探）: {safe_detail}", transition.delay_minutes),
                );
            } else {
                let msg = format!(
                    "{scope_prefix}半开试探未恢复，{} 分钟后再次试探: {detail}",
                    transition.delay_minutes
                );
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "half_open_retry",
                    outcome: "warn",
                    message: &msg,
                    sent_prompt: Some(logged_prompt),
                    remaining_percent: acc.remaining_percent,
                    duration_ms: Some(elapsed_ms),
                    ..Default::default()
                });
            }
        } else {
            let msg = format!(
                "{scope_prefix}第 {}/{} 次失败，{} 分钟后退避重试: {detail}",
                transition.next_state.consecutive_failures,
                RETRY_BACKOFF_MINS.len(),
                transition.delay_minutes
            );
            let _ = self.db.append_log_record(&AuditLogRecord {
                account_id: Some(&acc.id),
                provider_id: acc.provider_id,
                action: "warmup_retry",
                outcome: "warn",
                message: &msg,
                sent_prompt: Some(logged_prompt),
                remaining_percent: acc.remaining_percent,
                duration_ms: Some(elapsed_ms),
                ..Default::default()
            });
        }

        if let Some(handle) = app {
            let _ = handle.emit("dashboard-updated", ());
        }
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
        let mut invocation =
            adapter.build_warmup_command_for_model(acc, &sandbox, model_override)?;
        let raw_prompt = sanitized_prompt(&acc.prompt_text);
        let logged_prompt = match model_override {
            Some(m) => format!("{raw_prompt} [model: {m}]"),
            None => raw_prompt,
        };
        let settings = self.db.get_settings()?;
        let resolved_group_slug = group_label
            .map(slugify_group)
            .or_else(|| adapter.resolve_target_group_slug(acc, model_override));
        let scope_key = resolved_group_slug
            .clone()
            .unwrap_or_else(|| ACCOUNT_BACKOFF_SCOPE.to_string());
        let prev_backoff = self.db.get_backoff_state(&acc.id, &scope_key).ok().flatten();
        let was_circuit_broken =
            prev_backoff.as_ref().is_some_and(|b| b.circuit_broken) || acc.circuit_broken;

        if !self.db.record_idempotency_lock(window_key, &acc.id)? {
            return Ok("Already triggered in this cycle (idempotent lock).".to_string());
        }

        let started_at = Instant::now();
        let mut output = run_cli_invocation(&invocation, 25).await;
        if let Ok((code, ref stdout, ref stderr)) = output {
            if code != Some(0)
                && matches!(
                    classify_cli_failure(code, stdout, stderr),
                    FailureClass::SelfHealable
                )
            {
                let detail = format!("{stdout}\n{stderr}");
                if adapter.try_self_heal(acc, &sandbox, &detail).unwrap_or(false) {
                    let _ = self.db.append_log_record(&AuditLogRecord {
                        account_id: Some(&acc.id),
                        provider_id: acc.provider_id,
                        action: "self_heal",
                        outcome: "ok",
                        message: "检测到沙盒/环境可自愈异常，已自动修复并立即重试激活",
                        sent_prompt: Some(&logged_prompt),
                        ..Default::default()
                    });
                    if let Ok(rebuilt) =
                        adapter.build_warmup_command_for_model(acc, &sandbox, model_override)
                    {
                        invocation = rebuilt;
                    }
                    output = run_cli_invocation(&invocation, 25).await;
                }
            }
        }
        let elapsed_ms = started_at.elapsed().as_millis() as i64;

        match output {
            Ok((Some(0), stdout, _stderr)) => {
                let usage = adapter.parse_warmup_usage(&stdout);
                let now = Utc::now();
                let now_iso = now.to_rfc3339();
                let (started_iso, next_iso) = resolve_warmup_window_timestamps(acc, now);
                let _ = self.db.clear_backoff_scope(&acc.id, &scope_key);
                if scope_key == ACCOUNT_BACKOFF_SCOPE {
                    let _ = self.db.clear_backoff_for_account(&acc.id);
                }
                let remaining_states = self
                    .db
                    .list_backoff_states_for_account(&acc.id)
                    .unwrap_or_default();
                self.db
                    .record_warmup_success(&acc.id, &started_iso, next_iso.as_deref(), &now_iso)?;
                if should_trip_account_circuit(acc, &remaining_states) {
                    let _ = self.db.record_circuit_break(
                        &acc.id,
                        acc.circuit_reason.as_deref().unwrap_or("部分模型组仍处于熔断状态"),
                        acc.exhausted,
                        acc.session_healthy,
                    );
                }
                if let Some(ref slug) = resolved_group_slug {
                    let five_h_prefix = format!("{}:{}:5h:", acc.id, slug);
                    if !window_key.starts_with(&five_h_prefix) {
                        let _ = self.db.record_idempotency_lock(
                            &format!("{five_h_prefix}cd:{}", now.timestamp_millis()),
                            &acc.id,
                        );
                    }
                }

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
                    action: if was_circuit_broken {
                        "circuit_auto_recovered"
                    } else {
                        "warmup_sent"
                    },
                    outcome: "ok",
                    message: &msg,
                    sent_prompt: Some(&logged_prompt),
                    usage: Some(&usage),
                    remaining_percent: acc.remaining_percent,
                    duration_ms: Some(elapsed_ms),
                });
                let notify_title = if was_circuit_broken {
                    "熔断已自动恢复 · 窗口激活"
                } else {
                    "窗口已成功激活"
                };
                spawn_notification(app, &self.http, &settings, notify_title.to_string(), msg.clone());
                if let Some(handle) = app {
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
                match class {
                    FailureClass::AuthRequired => {
                        let invalidate = self.record_auth_failure_and_should_invalidate(acc);
                        let _ = self.db.delete_idempotency_lock(window_key);
                        if invalidate {
                            let reason_text = "CLI 需要重新授权登录".to_string();
                            let _ = self.db.record_circuit_break(&acc.id, &reason_text, false, false);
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
                            spawn_notification(
                                app,
                                &self.http,
                                &settings,
                                format!("{} 自动唤醒已熔断", acc.alias),
                                reason_text,
                            );
                        } else {
                            let warn_msg = format!("单次鉴权状态波动，待复核: {detail}");
                            let _ = self.db.append_log_record(&AuditLogRecord {
                                account_id: Some(&acc.id),
                                provider_id: acc.provider_id,
                                action: "warmup_sent",
                                outcome: "warn",
                                message: &warn_msg,
                                sent_prompt: Some(&logged_prompt),
                                remaining_percent: acc.remaining_percent,
                                duration_ms: Some(elapsed_ms),
                                ..Default::default()
                            });
                        }
                        if let Some(handle) = app {
                            let _ = handle.emit("dashboard-updated", ());
                        }
                        Err(detail)
                    }
                    FailureClass::RateLimited => {
                        let reason_text = "仍处于官方限流中，已熔断等待下次 Reset".to_string();
                        let _ = self.db.record_circuit_break(&acc.id, &reason_text, true, true);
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
                        spawn_notification(
                            app,
                            &self.http,
                            &settings,
                            format!("{} 自动唤醒已熔断", acc.alias),
                            reason_text,
                        );
                        if let Some(handle) = app {
                            let _ = handle.emit("dashboard-updated", ());
                        }
                        Err(detail)
                    }
                    FailureClass::SelfHealable | FailureClass::Retryable => {
                        self.handle_retryable_failure(
                            app,
                            acc,
                            &scope_key,
                            group_label,
                            window_key,
                            &logged_prompt,
                            &detail,
                            elapsed_ms,
                            &settings,
                        );
                        Err(detail)
                    }
                }
            }
            Err(err) => {
                self.handle_retryable_failure(
                    app,
                    acc,
                    &scope_key,
                    group_label,
                    window_key,
                    &logged_prompt,
                    &err,
                    elapsed_ms,
                    &settings,
                );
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
        let started = Instant::now();
        let mut attempt = 0;
        let (code, stdout, stderr, mut outcome) = loop {
            let Some(spec) = adapter.build_probe_spec(acc, &sandbox)? else {
                return Ok(ProbeOutcome::Unsupported);
            };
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

            let parsed_outcome = if code != Some(0) && stdout.trim().is_empty() {
                let class = classify_cli_failure(code, &stdout, &stderr);
                let msg = stderr.trim().chars().take(160).collect::<String>();
                match class {
                    FailureClass::AuthRequired => ProbeOutcome::AuthRequired(msg),
                    FailureClass::RateLimited => ProbeOutcome::RateLimited(msg),
                    FailureClass::SelfHealable | FailureClass::Retryable => {
                        ProbeOutcome::Failed(msg)
                    }
                }
            } else {
                let parsed = adapter.parse_probe_stdout(&stdout);
                if matches!(parsed, ProbeOutcome::Failed(_))
                    && (code != Some(0) || !stderr.trim().is_empty())
                {
                    let class = classify_cli_failure(code, &stdout, &stderr);
                    let msg = stderr.trim().chars().take(160).collect::<String>();
                    match class {
                        FailureClass::AuthRequired => ProbeOutcome::AuthRequired(if msg.is_empty() {
                            stdout.trim().chars().take(160).collect()
                        } else {
                            msg
                        }),
                        FailureClass::RateLimited => ProbeOutcome::RateLimited(if msg.is_empty() {
                            stdout.trim().chars().take(160).collect()
                        } else {
                            msg
                        }),
                        FailureClass::SelfHealable | FailureClass::Retryable => parsed,
                    }
                } else {
                    parsed
                }
            };

            if attempt == 0 {
                if let ProbeOutcome::Failed(ref err_msg) = parsed_outcome {
                    let combined_err = format!("{stdout}\n{stderr}\n{err_msg}");
                    if matches!(
                        classify_cli_failure(code, &stdout, &combined_err),
                        FailureClass::SelfHealable
                    ) && adapter
                        .try_self_heal(acc, &sandbox, &combined_err)
                        .unwrap_or(false)
                    {
                        let _ = self.db.append_log_record(&AuditLogRecord {
                            account_id: Some(&acc.id),
                            provider_id: acc.provider_id,
                            action: "self_heal",
                            outcome: "ok",
                            message: "探测遇到沙盒未信任等本地环境异常，已自动修复并重试探测",
                            ..Default::default()
                        });
                        attempt += 1;
                        continue;
                    }
                }
            }
            break (code, stdout, stderr, parsed_outcome);
        };
        let _ = (code, stdout, stderr);
        let elapsed_ms = started.elapsed().as_millis() as i64;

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

        match &mut outcome {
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
                // 若当前分组已经在本周期内完成过预热激活，而上游（例如 Codex Free 整数百分比）仍回传 0% 已用与顺延 resetsAt，
                // 不再将其反复标记为 unstarted，保持已开窗计数与真实开窗时间戳。
                for group in quota_groups.iter_mut() {
                    let slug = slugify_group(&group.group_name);
                    if let Some(ref mut b) = group.five_hour {
                        if b.unstarted && b.reset_at.is_some() {
                            let cooldown = i64::from(
                                b.window_duration_minutes
                                    .unwrap_or(acc.window_duration_minutes),
                            )
                            .max(60);
                            let prefix = format!("{}:{}:5h:", acc.id, slug);
                            let recent_lock = self
                                .db
                                .latest_lock_time_for_prefix(&prefix)
                                .ok()
                                .flatten()
                                .and_then(|ts| parse_rfc3339_utc(Some(&ts)));
                            if recent_lock.is_some_and(|t| (now - t) < chrono::Duration::minutes(cooldown)) {
                                b.unstarted = false;
                            }
                        }
                    }
                    if let Some(ref mut w) = group.weekly {
                        if w.unstarted && w.reset_at.is_some() {
                            let wk_cooldown = i64::from(w.window_duration_minutes.unwrap_or(10_080)).max(60);
                            let wk_prefix = format!("{}:{}:wk:", acc.id, slug);
                            let recent_wk = self
                                .db
                                .latest_lock_time_for_prefix(&wk_prefix)
                                .ok()
                                .flatten()
                                .and_then(|ts| parse_rfc3339_utc(Some(&ts)));
                            if recent_wk.is_some_and(|t| (now - t) < chrono::Duration::minutes(wk_cooldown)) {
                                w.unstarted = false;
                            }
                        }
                    }
                }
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
