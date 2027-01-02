use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::{ProviderId, PulseProviderState};
use crate::notify::{dispatch_notification_with_category, NotificationCategory};
use crate::providers::{get_adapter, ProbeOutcome};
use crate::pulse::{
    detect_fresh_global_resets, detect_newly_reset_providers, fetch_pulse_json_with_opts,
    PulseSyncOutcome, BUILTIN_PULSE_URL,
};
use crate::scheduler::{is_base_auto_permitted, parse_rfc3339_utc};

pub const PENDING_PULSE_RESETS_KV_KEY: &str = "pending_pulse_resets_v1";
/// 覆盖官方公告后各账号分批放量延迟（实证可达 ~60 分钟）。
pub const PULSE_ROLLOUT_RETRY_OFFSETS_MINS: [i64; 6] = [0, 2, 5, 15, 30, 60];
const PULSE_PENDING_TTL_SECS: i64 = 2 * 3600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPulseReset {
    pub provider_id: String,
    pub reset_id: String,
    pub announced_at: String,
    pub next_wave_idx: usize,
    pub next_probe_at: String,
    #[serde(default)]
    pub completed_account_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulseResetContext {
    pub reset_id: String,
    pub announced_at: String,
}

impl DesktopEngine {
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

        let outcome =
            fetch_pulse_json_with_opts(&self.http, url, prev_etag.as_deref(), allow_loopback).await;

        let now = Utc::now();
        let now_iso = now.to_rfc3339();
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
                let fresh_for_probe = detect_fresh_global_resets(&prev_pulses, &providers, now);
                self.db.save_pulses(&providers)?;
                let _ = self
                    .db
                    .set_kv("pulse_etag", etag.as_deref().unwrap_or_default());
                let _ = self.db.set_kv("last_pulse_status", "200 OK");
                if !prev_pulses.is_empty() {
                    for item in changed {
                        if let Some(pid) = ProviderId::from_str_id(&item.provider_id) {
                            let msg = format!(
                                "官网检测到最新 Reset ({})，详情请访问 {}",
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
                                    dispatch_notification_with_category(
                                        &h_clone,
                                        &http_clone,
                                        &settings_clone,
                                        NotificationCategory::PulseReset,
                                        &title,
                                        &body,
                                    )
                                    .await;
                                });
                            }
                        }
                    }
                }
                if !fresh_for_probe.is_empty() {
                    self.enqueue_pulse_resets(&fresh_for_probe, now);
                    let _ = self.process_due_pulse_resets(app).await;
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

    pub fn load_pending_pulse_resets(&self) -> HashMap<String, PendingPulseReset> {
        self.db
            .get_kv(PENDING_PULSE_RESETS_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_pending_pulse_resets(&self, map: &HashMap<String, PendingPulseReset>) {
        if let Ok(raw) = serde_json::to_string(map) {
            let _ = self.db.set_kv(PENDING_PULSE_RESETS_KV_KEY, &raw);
        }
    }

    /// 登记新鲜的官方全局 Reset 信号，等待立即执行与分批放量复探。
    pub fn enqueue_pulse_resets(&self, fresh: &[PulseProviderState], now: DateTime<Utc>) {
        if fresh.is_empty() {
            return;
        }
        let mut map = self.load_pending_pulse_resets();
        let mut dirty = false;
        for item in fresh {
            let Some(pid) = ProviderId::from_str_id(&item.provider_id) else {
                continue;
            };
            if !get_adapter(pid).supports_auto_warmup() {
                continue;
            }
            let Some(ref reset_id) = item.latest_reset_id else {
                continue;
            };
            if map.get(&item.provider_id).is_some_and(|e| e.reset_id == *reset_id) {
                continue;
            }
            let announced_at = item
                .latest_reset_at
                .clone()
                .unwrap_or_else(|| now.to_rfc3339());
            map.insert(
                item.provider_id.clone(),
                PendingPulseReset {
                    provider_id: item.provider_id.clone(),
                    reset_id: reset_id.clone(),
                    announced_at,
                    next_wave_idx: 0,
                    next_probe_at: now.to_rfc3339(),
                    completed_account_ids: Vec::new(),
                },
            );
            dirty = true;
        }
        if dirty {
            self.save_pending_pulse_resets(&map);
        }
    }

    /// 推进所有到期的官方全局 Reset 主动探测波次（先 `/usage` 确认真实重置，再按「周免时间 / 5h 守模板」开窗）。
    pub async fn process_due_pulse_resets(&self, app: Option<&AppHandle>) -> Result<usize, String> {
        let now = Utc::now();
        let mut map = self.load_pending_pulse_resets();
        if map.is_empty() {
            return Ok(0);
        }

        let accounts = self.db.list_accounts()?;
        let settings = self.db.get_settings()?;
        let mut due_jobs: Vec<(PendingPulseReset, Vec<String>)> = Vec::new();
        let mut map_changed = false;
        let mut expired_keys = Vec::new();

        for (key, entry) in &mut map {
            let announced_dt = parse_rfc3339_utc(Some(&entry.announced_at)).unwrap_or(now);
            if (now - announced_dt).num_seconds() > PULSE_PENDING_TTL_SECS
                || entry.next_wave_idx >= PULSE_ROLLOUT_RETRY_OFFSETS_MINS.len()
            {
                expired_keys.push(key.clone());
                map_changed = true;
                continue;
            }
            let due_at = parse_rfc3339_utc(Some(&entry.next_probe_at)).unwrap_or(now);
            if due_at > now {
                continue;
            }
            let Some(pid) = ProviderId::from_str_id(&entry.provider_id) else {
                expired_keys.push(key.clone());
                map_changed = true;
                continue;
            };
            let target_ids: Vec<String> = accounts
                .iter()
                .filter(|a| {
                    a.provider_id == pid
                        && get_adapter(a.provider_id).supports_auto_warmup()
                        && !entry.completed_account_ids.contains(&a.id)
                })
                .map(|a| a.id.clone())
                .collect();
            if target_ids.is_empty() {
                expired_keys.push(key.clone());
                map_changed = true;
                continue;
            }
            due_jobs.push((entry.clone(), target_ids));
            entry.next_wave_idx += 1;
            if let Some(&next_offset_mins) =
                PULSE_ROLLOUT_RETRY_OFFSETS_MINS.get(entry.next_wave_idx)
            {
                let target = announced_dt + Duration::minutes(next_offset_mins);
                entry.next_probe_at = target.max(now + Duration::minutes(1)).to_rfc3339();
            }
            map_changed = true;
        }
        for key in expired_keys {
            map.remove(&key);
        }
        if map_changed {
            self.save_pending_pulse_resets(&map);
        }

        let mut probed_count = 0_usize;
        for (job, target_ids) in due_jobs {
            let ctx = PulseResetContext {
                reset_id: job.reset_id.clone(),
                announced_at: job.announced_at.clone(),
            };
            let mut newly_completed: Vec<String> = Vec::new();
            for acc_id in target_ids {
                let prev_acc = self
                    .db
                    .list_accounts()?
                    .into_iter()
                    .find(|a| a.id == acc_id);
                let Some(prev) = prev_acc else {
                    newly_completed.push(acc_id);
                    continue;
                };
                let mut base_target = prev.clone();
                base_target.circuit_broken = false;
                let auto_eligible = is_base_auto_permitted(&base_target, settings.global_mode).is_ok();
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&prev.id),
                    provider_id: prev.provider_id,
                    action: "pulse_probe",
                    outcome: "ok",
                    message: &format!(
                        "收到官方 Reset ({})，主动发起 /usage 核验（第 {} 波）",
                        job.reset_id,
                        job.next_wave_idx + 1
                    ),
                    ..Default::default()
                });
                let res = self
                    .probe_and_maybe_warmup_with_origin(app, &acc_id, Some(&ctx))
                    .await;
                probed_count += 1;

                match res {
                    Ok(ProbeOutcome::UsageSnapshot {
                        ref quota_groups,
                        weekly_remaining_percent,
                        ..
                    }) => {
                        if !auto_eligible {
                            // 暂停 / 手动 / 仅通知账号：刷新一次最新 UI 百分比后结束重试波次
                            newly_completed.push(acc_id);
                        } else if observed_weekly_reset_since(&prev, quota_groups, weekly_remaining_percent) {
                            newly_completed.push(acc_id);
                        }
                    }
                    Ok(ProbeOutcome::AuthRequired(_)) | Ok(ProbeOutcome::Unsupported) => {
                        newly_completed.push(acc_id);
                    }
                    _ => {}
                }
            }

            if !newly_completed.is_empty() {
                let mut latest_map = self.load_pending_pulse_resets();
                if let Some(entry) = latest_map.get_mut(&job.provider_id) {
                    if entry.reset_id == job.reset_id {
                        for id in newly_completed {
                            if !entry.completed_account_ids.contains(&id) {
                                entry.completed_account_ids.push(id);
                            }
                        }
                        let all_done = accounts
                            .iter()
                            .filter(|a| {
                                a.provider_id.as_str() == job.provider_id
                                    && get_adapter(a.provider_id).supports_auto_warmup()
                            })
                            .all(|a| entry.completed_account_ids.contains(&a.id));
                        if all_done || entry.next_wave_idx >= PULSE_ROLLOUT_RETRY_OFFSETS_MINS.len() {
                            latest_map.remove(&job.provider_id);
                        }
                        self.save_pending_pulse_resets(&latest_map);
                    }
                }
            }
        }
        Ok(probed_count)
    }
}

fn observed_weekly_reset_since(
    prev: &crate::models::AccountProfile,
    curr_groups: &[crate::models::ModelQuotaGroup],
    curr_weekly_flat: Option<f64>,
) -> bool {
    if curr_groups.is_empty() {
        return curr_weekly_flat.is_some_and(|w| w >= 99.99)
            && prev.weekly_remaining_percent.is_some_and(|p| p < 99.0);
    }
    curr_groups.iter().any(|g| {
        let Some(ref curr_wk) = g.weekly else {
            return false;
        };
        let prev_wk = prev
            .quota_groups
            .iter()
            .find(|pg| pg.group_name == g.group_name)
            .and_then(|pg| pg.weekly.as_ref());
        curr_wk.remaining_percent >= 99.99
            && (curr_wk.unstarted
                || prev_wk.is_some_and(|pw| curr_wk.remaining_percent - pw.remaining_percent >= 1.0)
                || crate::scheduler::has_weekly_bucket_transitioned(prev_wk, curr_wk))
    })
}
