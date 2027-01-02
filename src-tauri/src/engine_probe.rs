use std::time::Instant;

use chrono::{Duration, Local, Utc};
use tauri::{AppHandle, Emitter};

use crate::cli_runner::{run_cli_invocation, run_jsonrpc_invocation};
use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::engine_pulse::PulseResetContext;
use crate::models::AccountProfile;
use crate::providers::isolation::resolve_account_sandbox_dir;
use crate::providers::{
    classify_cli_failure, get_adapter, is_group_quota_exhausted, FailureClass, ProbeOutcome,
    ProbeTransport,
};
use crate::pty_auth::run_pty_slash_probe;
use crate::recovery::{
    is_scope_attempt_due, should_trip_account_circuit, ScopeAttemptGate, ACCOUNT_BACKOFF_SCOPE,
};
use crate::scheduler::{
    extract_weekly_cycle_reset_secs, is_base_auto_permitted, is_five_hour_time_permitted,
    parse_rfc3339_utc, should_trigger_after_probe, slugify_group, WEEKLY_CYCLE_MATCH_SECS,
};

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
                    // 偶发 PTY `/usage` 弹窗未渲染完成时立即做 1 次轻量重试，避免长间隔下界面长期冻结旧数值
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    attempt += 1;
                    continue;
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
                            let wk_prefix = format!("{}:{}:wk:", acc.id, slug);
                            let recent_any_wk = self
                                .db
                                .latest_lock_time_for_prefix(&wk_prefix)
                                .ok()
                                .flatten()
                                .and_then(|ts| parse_rfc3339_utc(Some(&ts)));
                            let same_cycle_locked = self
                                .db
                                .latest_lock_entry_for_prefix(&format!("{wk_prefix}cyc:"))
                                .ok()
                                .flatten()
                                .and_then(|(k, _)| {
                                    let locked_secs = extract_weekly_cycle_reset_secs(&k)?;
                                    let curr_secs =
                                        parse_rfc3339_utc(w.reset_at.as_deref())?.timestamp();
                                    Some((curr_secs - locked_secs).abs() <= WEEKLY_CYCLE_MATCH_SECS)
                                })
                                .unwrap_or(false);
                            if recent_any_wk.is_some_and(|t| (now - t) < chrono::Duration::minutes(2))
                                || same_cycle_locked
                            {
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
                self.clear_probe_failure(&acc.id);
                let _ = self.db.record_probe_result(&crate::db_accounts::ProbeResultRecord {
                    account_id: &acc.id,
                    exhausted: *exhausted,
                    remaining_percent: *remaining_percent,
                    weekly_remaining_percent: *weekly_remaining_percent,
                    next_reset_at: future_reset,
                    session_healthy: true,
                    probed_at: &now_iso,
                    account_email: account_email.as_deref(),
                    plan_tier: plan_tier.as_deref(),
                    quota_groups,
                });
                self.notify_reset_schedule_changed();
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
                self.clear_probe_failure(&acc.id);
                let invalidate = self.record_auth_failure_and_should_invalidate(acc);
                if invalidate {
                    let _ = self.db.record_probe_result(&crate::db_accounts::ProbeResultRecord {
                        account_id: &acc.id,
                        session_healthy: false,
                        probed_at: &now_iso,
                        ..Default::default()
                    });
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
                self.clear_probe_failure(&acc.id);
                let _ = self.db.record_probe_result(&crate::db_accounts::ProbeResultRecord {
                    account_id: &acc.id,
                    exhausted: true,
                    remaining_percent: Some(0.0),
                    session_healthy: true,
                    probed_at: &now_iso,
                    ..Default::default()
                });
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
                self.record_probe_failure(&acc.id, msg);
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

    /// 对单个账号执行完整「官方 CLI 余量探针 → 分模型组检测未开窗/重置 → 自动激活」流水线（账号级互斥保护）。
    pub async fn probe_and_maybe_warmup(
        &self,
        app: Option<&AppHandle>,
        account_id: &str,
    ) -> Result<ProbeOutcome, String> {
        self.probe_and_maybe_warmup_with_origin(app, account_id, None)
            .await
    }

    pub async fn probe_and_maybe_warmup_with_origin(
        &self,
        app: Option<&AppHandle>,
        account_id: &str,
        pulse_ctx: Option<&PulseResetContext>,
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
        let prev_weekly = acc.weekly_remaining_percent;
        let prev_groups = acc.quota_groups.clone();
        let outcome = self.probe_account(app, &acc).await?;

        let ProbeOutcome::UsageSnapshot {
            exhausted,
            remaining_percent,
            weekly_remaining_percent,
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

        let (triggered_any_group, loop_errored) = if !quota_groups.is_empty() {
            self.evaluate_and_run_group_warmups_with_origin(
                app,
                &fresh,
                &settings,
                crate::engine::GroupWarmupEvalCtx {
                    prev_groups: &prev_groups,
                    quota_groups,
                    now,
                    pulse_ctx,
                },
            )
            .await
        } else {
            (false, false)
        };

        let mut triggered_single = false;
        if !triggered_any_group && !loop_errored && quota_groups.is_empty() {
            let acct_backoff = self
                .db
                .get_backoff_state(&fresh.id, ACCOUNT_BACKOFF_SCOPE)
                .ok()
                .flatten();
            let gate = is_scope_attempt_due(acct_backoff.as_ref(), None, now);
            if let ScopeAttemptGate::Allowed { is_half_open } = gate {
                if acct_backoff.is_some() && remaining_percent.is_some_and(|p| p < 99.0) {
                    self.clear_scope_backoff_and_sync_circuit(&fresh, ACCOUNT_BACKOFF_SCOPE);
                } else if !fresh.circuit_broken
                    || (is_half_open && fresh.session_healthy && !fresh.exhausted)
                {
                    let mut base_target = fresh.clone();
                    base_target.circuit_broken = false;
                    if is_base_auto_permitted(&base_target, settings.global_mode).is_ok() {
                        let single_pending_reason = acct_backoff
                            .as_ref()
                            .and_then(|b| b.pending_reason.as_deref());
                        let is_due_single_retry = acct_backoff.is_some()
                            && remaining_percent.is_none_or(|p| p >= 99.99);
                        let single_weekly_reset = weekly_remaining_percent.is_some_and(|w| {
                            w >= 99.99 && prev_weekly.is_some_and(|pw| (w - pw) >= 1.0)
                        });
                        let time_check = if single_weekly_reset
                            || (is_due_single_retry
                                && single_pending_reason == Some("weekly_quota_reset"))
                        {
                            Ok((None, "weekly_quota_reset".to_string()))
                        } else {
                            is_five_hour_time_permitted(
                                &fresh,
                                settings.global_mode,
                                now,
                                &Local,
                                |key| self.db.has_idempotency_lock(key).unwrap_or(true),
                            )
                        };
                        if let Ok((sched_key, reason_code)) = time_check {
                            let effective_reset =
                                next_reset_at.as_deref().or(fresh.next_reset_at.as_deref());
                            if is_due_single_retry
                                || single_weekly_reset
                                || should_trigger_after_probe(
                                    prev_remaining,
                                    remaining_percent,
                                    effective_reset,
                                    now,
                                )
                            {
                                let cooldown_mins = i64::from(fresh.window_duration_minutes).max(60);
                                let transitioned = prev_remaining.map(|p| p < 99.9).unwrap_or(false)
                                    || single_weekly_reset;
                                let prefix = format!("{}:probe:", fresh.id);
                                let recent_lock = self
                                    .db
                                    .latest_lock_time_for_prefix(&prefix)
                                    .ok()
                                    .flatten()
                                    .and_then(|ts| parse_rfc3339_utc(Some(&ts)));

                                let blocked_by_cooldown = !is_due_single_retry
                                    && recent_lock
                                        .map(|t| {
                                            let age = now - t;
                                            age < Duration::minutes(2)
                                                || (!transitioned
                                                    && age < Duration::minutes(cooldown_mins))
                                        })
                                        .unwrap_or(false);

                                if !blocked_by_cooldown {
                                    let window_key = sched_key.unwrap_or_else(|| {
                                        format!("{prefix}{}", now.timestamp_millis())
                                    });
                                    let exec_reason = if single_weekly_reset
                                        || reason_code == "weekly_quota_reset"
                                    {
                                        "weekly_quota_reset"
                                    } else {
                                        "usage_probe_100pct_reset"
                                    };
                                    if self
                                        .execute_warmup(
                                            app,
                                            &fresh,
                                            &window_key,
                                            exec_reason,
                                            None,
                                            None,
                                        )
                                        .await
                                        .is_ok()
                                    {
                                        triggered_single = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if triggered_any_group || triggered_single {
            let _ = self.probe_after_warmup(app, &acc.id, true).await;
        }

        Ok(outcome)
    }
}
