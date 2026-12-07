use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{Duration, Local, Utc};
use tauri::{AppHandle, Emitter};

use crate::db::{AuditLogRecord, DbHandle};
use crate::models::{AccountProfile, AccountView, DashboardSnapshot};
use crate::notify::dispatch_notification;
use crate::providers::{get_adapter, is_group_quota_exhausted, ProbeOutcome};
use crate::pulse::{
    detect_newly_reset_providers, fetch_pulse_json_with_opts, PulseSyncOutcome, BUILTIN_PULSE_URL,
};
use crate::scheduler::{
    evaluate_account_window, evaluate_auto_trigger, format_policy_block_reason,
    is_auto_policy_permitted, parse_rfc3339_utc, should_trigger_after_probe,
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

    pub fn remove_account_runtime_state(&self, account_id: &str) {
        self.reset_auth_failure_streak(account_id);
        if let Ok(mut locks) = self.account_locks.lock() {
            if let Some(lock) = locks.get(account_id) {
                if Arc::strong_count(lock) == 1 {
                    locks.remove(account_id);
                }
            }
        }
    }

    pub(crate) async fn lock_account(&self, account_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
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
        self.sync_pulse_from_url(app, BUILTIN_PULSE_URL, false).await
    }

    pub async fn sync_pulse_from_url(
        &self,
        app: Option<&AppHandle>,
        url: &str,
        allow_loopback: bool,
    ) -> Result<(), String> {
        let settings = self.db.get_settings()?;
        let prev_pulses = self.db.list_pulses()?;
        let prev_etag = self.db.get_kv("pulse_etag")?;

        let outcome = fetch_pulse_json_with_opts(
            &self.http,
            url,
            prev_etag.as_deref(),
            allow_loopback,
        )
        .await;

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
                let changed = detect_newly_reset_providers(&prev_pulses, &providers);
                self.db.save_pulses(&providers)?;
                let _ = self
                    .db
                    .set_kv("pulse_etag", etag.as_deref().unwrap_or_default());
                let _ = self.db.set_kv("last_pulse_status", "200 OK");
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
                            let h_clone = handle.clone();
                            let http_clone = self.http.clone();
                            let settings_clone = settings.clone();
                            let title = format!("{} 官方 Reset 动态", item.display_name);
                            let body = msg.clone();
                            tokio::spawn(async move {
                                dispatch_notification(
                                    &h_clone,
                                    &http_clone,
                                    &settings_clone,
                                    &title,
                                    &body,
                                )
                                .await;
                            });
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
                if self
                    .execute_warmup(Some(app), &latest, &window_key, &reason, None, None)
                    .await
                    .is_ok()
                {
                    let was_full = latest.remaining_percent.is_none_or(|p| p >= 99.99)
                        || latest.quota_groups.iter().any(|g| {
                            g.five_hour
                                .as_ref()
                                .is_some_and(|b| b.unstarted || b.remaining_percent >= 99.99)
                        });
                    let _ = self
                        .probe_after_warmup(Some(app), &latest.id, was_full)
                        .await;
                }
            }
        }
        Ok(())
    }

    pub async fn run_probe_cycle(&self, app: Option<&AppHandle>) -> Result<(), String> {
        let accounts = self.db.list_accounts()?;
        for acc in accounts {
            let adapter = get_adapter(acc.provider_id);
            if !adapter.supports_auto_warmup()
                || (acc.circuit_broken && !acc.exhausted)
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
    ) -> Result<(String, Option<ProbeOutcome>), String> {
        let _guard = self.lock_account(account_id).await;
        let acc = self
            .db
            .list_accounts()?
            .into_iter()
            .find(|a| a.id == account_id)
            .ok_or_else(|| "Account not found".to_string())?;
        let was_full = acc.remaining_percent.is_none_or(|p| p >= 99.99)
            || acc.quota_groups.iter().any(|g| {
                g.five_hour
                    .as_ref()
                    .is_some_and(|b| b.unstarted || b.remaining_percent >= 99.99)
            });
        let manual_key = format!("{}:manual:{}", acc.id, Utc::now().timestamp_millis());
        let msg = self
            .execute_warmup(app, &acc, &manual_key, "manual_trigger", None, None)
            .await?;
        let probe_outcome = self.probe_after_warmup(app, account_id, was_full).await;
        Ok((msg, probe_outcome))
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
                if is_group_quota_exhausted(group.five_hour.as_ref(), group.weekly.as_ref()) {
                    continue;
                }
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
                let group_cooldown = i64::from(
                    curr_5h
                        .window_duration_minutes
                        .unwrap_or(fresh.window_duration_minutes),
                )
                .max(60);
                if let Some(lock_at) = recent_group_lock {
                    let age = now - lock_at;
                    // 若刚在 2 分钟内，或未发生消耗态回满跃迁且仍在当前周期内，禁止对 Codex 顺延窗口重复触发
                    if age < Duration::minutes(2)
                        || (!transitioned && age < Duration::minutes(group_cooldown))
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

        let mut triggered_single = false;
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
                    if self
                        .execute_warmup(
                            app,
                            &fresh,
                            &window_key,
                            "usage_probe_100pct_reset",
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

        if triggered_any_group || triggered_single {
            let _ = self.probe_after_warmup(app, &acc.id, true).await;
        }

        Ok(outcome)
    }
}
