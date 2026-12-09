use std::time::Instant;

use chrono::Utc;
use tauri::{AppHandle, Emitter};

use crate::cli_runner::{run_cli_invocation, run_jsonrpc_invocation};
use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::AccountProfile;
use crate::providers::isolation::resolve_account_sandbox_dir;
use crate::providers::{
    classify_cli_failure, get_adapter, is_group_quota_exhausted, FailureClass, ProbeOutcome,
    ProbeTransport,
};
use crate::pty_auth::run_pty_slash_probe;
use crate::recovery::should_trip_account_circuit;
use crate::scheduler::{parse_rfc3339_utc, slugify_group};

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
                    if !is_group_quota_exhausted(group.five_hour.as_ref(), group.weekly.as_ref()) {
                        if let Ok(Some(st)) = self.db.get_backoff_state(&acc.id, &slug) {
                            if st.pending_reason.as_deref() == Some("rate_limited") {
                                let _ = self.db.clear_backoff_scope(&acc.id, &slug);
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
                if acc.circuit_broken && !*exhausted {
                    let remaining = self
                        .db
                        .list_backoff_states_for_account(&acc.id)
                        .unwrap_or_default();
                    let mut probe_acc = acc.clone();
                    probe_acc.quota_groups = quota_groups.clone();
                    if !should_trip_account_circuit(&probe_acc, &remaining) {
                        let _ = self.db.clear_account_circuit_flag(&acc.id);
                    }
                }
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
