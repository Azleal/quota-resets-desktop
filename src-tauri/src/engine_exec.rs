use std::time::Instant;

use chrono::Utc;
use tauri::{AppHandle, Emitter};

use crate::cli_runner::run_cli_invocation;
use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::{AccountProfile, AppSettings, ScopeBackoffState};
use crate::notify::{dispatch_notification_with_category, NotificationCategory};
use crate::providers::isolation::resolve_account_sandbox_dir;
use crate::providers::{classify_cli_failure, get_adapter, sanitized_prompt, FailureClass};
use crate::recovery::{
    compute_next_retry_with_reason, should_trip_account_circuit, ACCOUNT_BACKOFF_SCOPE,
    RETRY_BACKOFF_MINS,
};
use crate::scheduler::{
    format_usage_summary, resolve_warmup_window_timestamps, slugify_group,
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
        } else if lower.contains("sk-")
            || lower.contains("bearer")
            || lower.contains("ghp_")
            || lower.contains("gho_")
            || lower.contains("xai-")
            || stripped.starts_with("AIza")
            || stripped.starts_with("eyJ")
            || lower.contains("token=")
            || lower.contains("key=")
        {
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
    category: NotificationCategory,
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
        dispatch_notification_with_category(
            &h_clone,
            &http_clone,
            &settings_clone,
            category,
            &title,
            &body,
        )
        .await;
    });
}

impl DesktopEngine {
    pub(crate) fn clear_scope_backoff_and_sync_circuit(
        &self,
        acc: &AccountProfile,
        scope_key: &str,
    ) {
        let _ = self.db.clear_backoff_scope(&acc.id, scope_key);
        if acc.quota_groups.len() <= 1 || scope_key == ACCOUNT_BACKOFF_SCOPE {
            let _ = self.db.clear_backoff_scope(&acc.id, ACCOUNT_BACKOFF_SCOPE);
        }
        if acc.circuit_broken && acc.session_healthy && !acc.exhausted {
            let remaining = self
                .db
                .list_backoff_states_for_account(&acc.id)
                .unwrap_or_default();
            if !should_trip_account_circuit(acc, &remaining) {
                let _ = self.db.clear_account_circuit_flag(&acc.id);
            }
        }
    }

    fn handle_retryable_failure(&self, ctx: RetryableFailureCtx<'_>) {
        let RetryableFailureCtx {
            app,
            acc,
            scope_key,
            group_label,
            window_key,
            pending_reason,
            logged_prompt,
            detail,
            elapsed_ms,
            settings,
        } = ctx;
        let _ = self.db.delete_idempotency_lock(window_key);
        let now = Utc::now();
        let prev = self.db.get_backoff_state(&acc.id, scope_key).ok().flatten();
        let transition = compute_next_retry_with_reason(
            &acc.id,
            scope_key,
            prev.as_ref(),
            now,
            detail,
            Some(pending_reason),
        );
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
                    NotificationCategory::Critical,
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
                let _ = self.db.clear_backoff_scope(&acc.id, ACCOUNT_BACKOFF_SCOPE);
                if acc.quota_groups.len() <= 1 || scope_key == ACCOUNT_BACKOFF_SCOPE {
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
                spawn_notification(
                    app,
                    &self.http,
                    &settings,
                    NotificationCategory::Warmup,
                    notify_title.to_string(),
                    msg.clone(),
                );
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
                                NotificationCategory::Critical,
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
                        let group_prefix = group_label.map(|g| format!("[{g}] ")).unwrap_or_default();
                        let reason_text = format!("{group_prefix}仍处于官方限流中，已熔断等待下次 Reset");
                        if acc.quota_groups.len() > 1 && group_label.is_some() {
                            let _ = self.db.delete_idempotency_lock(window_key);
                            let now = Utc::now();
                            let reset_hint = group_label
                                .and_then(|gl| acc.quota_groups.iter().find(|g| g.group_name == gl))
                                .and_then(|g| g.five_hour.as_ref()?.reset_at.clone())
                                .unwrap_or_else(|| (now + chrono::Duration::minutes(60)).to_rfc3339());
                            let _ = self.db.upsert_backoff_state(&ScopeBackoffState {
                                account_id: acc.id.clone(),
                                scope_key: scope_key.clone(),
                                consecutive_failures: RETRY_BACKOFF_MINS.len() as u32 + 1,
                                next_retry_at: Some(reset_hint),
                                half_open_stage: 0,
                                circuit_broken: true,
                                last_error: Some(detail.chars().take(180).collect()),
                                pending_reason: Some("rate_limited".to_string()),
                                updated_at: now.to_rfc3339(),
                            });
                            let all_states = self.db.list_backoff_states_for_account(&acc.id).unwrap_or_default();
                            if should_trip_account_circuit(acc, &all_states) {
                                let _ = self.db.record_circuit_break(&acc.id, "仍处于官方限流中，已熔断等待下次 Reset", true, true);
                            }
                        } else {
                            let _ = self.db.record_circuit_break(&acc.id, "仍处于官方限流中，已熔断等待下次 Reset", true, true);
                        }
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
                            NotificationCategory::Critical,
                            format!("{} 自动唤醒已熔断", acc.alias),
                            reason_text,
                        );
                        if let Some(handle) = app {
                            let _ = handle.emit("dashboard-updated", ());
                        }
                        Err(detail)
                    }
                    FailureClass::SelfHealable | FailureClass::Retryable => {
                        self.handle_retryable_failure(RetryableFailureCtx {
                            app,
                            acc,
                            scope_key: &scope_key,
                            group_label,
                            window_key,
                            pending_reason: reason,
                            logged_prompt: &logged_prompt,
                            detail: &detail,
                            elapsed_ms,
                            settings: &settings,
                        });
                        Err(detail)
                    }
                }
            }
            Err(err) => {
                self.handle_retryable_failure(RetryableFailureCtx {
                    app,
                    acc,
                    scope_key: &scope_key,
                    group_label,
                    window_key,
                    pending_reason: reason,
                    logged_prompt: &logged_prompt,
                    detail: &err,
                    elapsed_ms,
                    settings: &settings,
                });
                Err(err)
            }
        }
    }
}

struct RetryableFailureCtx<'a> {
    app: Option<&'a AppHandle>,
    acc: &'a AccountProfile,
    scope_key: &'a str,
    group_label: Option<&'a str>,
    window_key: &'a str,
    pending_reason: &'a str,
    logged_prompt: &'a str,
    detail: &'a str,
    elapsed_ms: i64,
    settings: &'a AppSettings,
}
