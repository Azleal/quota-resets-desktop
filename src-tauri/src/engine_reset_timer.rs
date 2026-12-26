use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use tauri::AppHandle;

use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::{AccountProfile, StrategyTemplate, TriggerMode};
use crate::providers::get_adapter;
use crate::scheduler::{parse_rfc3339_utc, slugify_group};
use crate::tray;

/// 精确到期核验短波次（秒）：覆盖 Codex/Claude 精确时刻、AGY 分钟向下取整（0–60s）与短暂放量延迟。
pub const RESET_PROBE_WAVE_OFFSETS_SECS: [i64; 5] = [0, 30, 70, 120, 300];
pub const RESET_CATCHUP_MAX_AGE_SECS: i64 = 2 * 3600;
const RESET_MAX_SLEEP_SECS: i64 = 300;
const RESET_ROLL_FORWARD_SECS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueResetTarget {
    pub key: String,
    pub account_id: String,
    pub group_name: Option<String>,
    pub is_weekly: bool,
    pub target_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetWaveState {
    pub key: String,
    pub account_id: String,
    pub target_at: DateTime<Utc>,
    pub next_wave_idx: usize,
    pub next_fire_at: DateTime<Utc>,
    pub completed: bool,
}

pub fn collect_reset_targets(accounts: &[AccountProfile]) -> Vec<DueResetTarget> {
    let mut targets = Vec::new();
    for acc in accounts {
        if !get_adapter(acc.provider_id).supports_auto_warmup() || !acc.session_healthy {
            continue;
        }
        if !acc.quota_groups.is_empty() {
            for group in &acc.quota_groups {
                let slug = slugify_group(&group.group_name);
                if let Some(ref b) = group.five_hour {
                    if !b.unstarted {
                        if let Some(dt) = parse_rfc3339_utc(b.reset_at.as_deref()) {
                            targets.push(DueResetTarget {
                                key: format!("{}:{slug}:5h:{}", acc.id, dt.timestamp()),
                                account_id: acc.id.clone(),
                                group_name: Some(group.group_name.clone()),
                                is_weekly: false,
                                target_at: dt,
                            });
                        }
                    }
                }
                if let Some(ref b) = group.weekly {
                    if !b.unstarted {
                        if let Some(dt) = parse_rfc3339_utc(b.reset_at.as_deref()) {
                            targets.push(DueResetTarget {
                                key: format!("{}:{slug}:wk:{}", acc.id, dt.timestamp()),
                                account_id: acc.id.clone(),
                                group_name: Some(group.group_name.clone()),
                                is_weekly: true,
                                target_at: dt,
                            });
                        }
                    }
                }
            }
        } else if let Some(dt) = parse_rfc3339_utc(acc.next_reset_at.as_deref()) {
            targets.push(DueResetTarget {
                key: format!("{}:acct:5h:{}", acc.id, dt.timestamp()),
                account_id: acc.id.clone(),
                group_name: None,
                is_weekly: false,
                target_at: dt,
            });
        }
    }
    targets
}

pub fn should_probe_readonly_on_exact_reset(acc: &AccountProfile, global_mode: TriggerMode) -> bool {
    matches!(global_mode, TriggerMode::Paused | TriggerMode::Manual)
        || matches!(acc.trigger_mode, TriggerMode::Paused | TriggerMode::Manual)
        || matches!(acc.template, StrategyTemplate::NotifyOnly)
        || (acc.circuit_broken && !acc.exhausted)
}

pub fn is_reset_target_resolved(target: &DueResetTarget, updated: Option<&AccountProfile>) -> bool {
    let Some(acc) = updated else {
        return true;
    };
    if !acc.session_healthy {
        return true;
    }
    if let Some(group_name) = target.group_name.as_deref() {
        let Some(group) = acc.quota_groups.iter().find(|g| g.group_name == group_name) else {
            return true;
        };
        let bucket = if target.is_weekly {
            group.weekly.as_ref()
        } else {
            group.five_hour.as_ref()
        };
        let Some(b) = bucket else {
            return true;
        };
        if b.remaining_percent >= 99.99 || b.unstarted {
            return true;
        }
        return parse_rfc3339_utc(b.reset_at.as_deref())
            .is_some_and(|new_dt| (new_dt - target.target_at) >= Duration::seconds(RESET_ROLL_FORWARD_SECS));
    }
    if acc.remaining_percent.is_some_and(|p| p >= 99.99) {
        return true;
    }
    parse_rfc3339_utc(acc.next_reset_at.as_deref())
        .is_some_and(|new_dt| (new_dt - target.target_at) >= Duration::seconds(RESET_ROLL_FORWARD_SECS))
}

pub fn advance_reset_wave(wave: &mut ResetWaveState, resolved: bool, now: DateTime<Utc>) {
    let expired_stale = (now - wave.target_at) > Duration::seconds(RESET_CATCHUP_MAX_AGE_SECS);
    if resolved || expired_stale || wave.next_wave_idx + 1 >= RESET_PROBE_WAVE_OFFSETS_SECS.len() {
        wave.completed = true;
        return;
    }
    wave.next_wave_idx += 1;
    let next_target = wave.target_at + Duration::seconds(RESET_PROBE_WAVE_OFFSETS_SECS[wave.next_wave_idx]);
    wave.next_fire_at = next_target.max(now + Duration::seconds(5));
}

pub fn sync_reset_waves(
    waves: &mut HashMap<String, ResetWaveState>,
    targets: &[DueResetTarget],
    now: DateTime<Utc>,
) {
    let active_accounts: HashSet<&str> = targets.iter().map(|t| t.account_id.as_str()).collect();
    waves.retain(|_, w| {
        active_accounts.contains(w.account_id.as_str())
            && (now - w.target_at) <= Duration::seconds(RESET_CATCHUP_MAX_AGE_SECS * 2)
    });
    for t in targets {
        waves.entry(t.key.clone()).or_insert_with(|| ResetWaveState {
            key: t.key.clone(),
            account_id: t.account_id.clone(),
            target_at: t.target_at,
            next_wave_idx: 0,
            next_fire_at: t.target_at,
            completed: false,
        });
    }
}

pub fn earliest_pending_reset_fire(waves: &HashMap<String, ResetWaveState>) -> Option<DateTime<Utc>> {
    waves
        .values()
        .filter(|w| !w.completed)
        .map(|w| w.next_fire_at)
        .min()
}

impl DesktopEngine {
    pub fn notify_reset_schedule_changed(&self) {
        self.reset_timer_notify.notify_one();
    }

    pub async fn process_due_exact_resets(
        &self,
        app: Option<&AppHandle>,
        now: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        let Ok(accounts) = self.db.list_accounts() else {
            return None;
        };
        let targets = collect_reset_targets(&accounts);
        let due_by_account: HashMap<String, Vec<(DueResetTarget, usize)>> = {
            let mut waves = self
                .reset_waves
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            sync_reset_waves(&mut waves, &targets, now);
            let mut grouped: HashMap<String, Vec<(DueResetTarget, usize)>> = HashMap::new();
            for t in &targets {
                if let Some(w) = waves.get(&t.key) {
                    if !w.completed && now >= w.next_fire_at {
                        grouped
                            .entry(t.account_id.clone())
                            .or_default()
                            .push((t.clone(), w.next_wave_idx));
                    }
                }
            }
            grouped
        };

        if !due_by_account.is_empty() {
            let settings = self.db.get_settings().unwrap_or_default();
            for (account_id, due_targets) in due_by_account {
                let Some(acc) = accounts.iter().find(|a| a.id == account_id) else {
                    continue;
                };
                let readonly = should_probe_readonly_on_exact_reset(acc, settings.global_mode);
                let labels: Vec<String> = due_targets
                    .iter()
                    .map(|(t, idx)| {
                        let kind = if t.is_weekly { "wk" } else { "5h" };
                        let grp = t.group_name.as_deref().unwrap_or("default");
                        format!("{grp}·{kind}({}/{})", idx + 1, RESET_PROBE_WAVE_OFFSETS_SECS.len())
                    })
                    .collect();
                let mode_tag = if readonly { "只读刷新" } else { "核验并开窗" };
                let log_msg = format!(
                    "已到达精确重置时刻 [{}]，立即执行 /usage {}",
                    labels.join(", "),
                    mode_tag
                );
                let _ = self.db.append_log_record(&AuditLogRecord {
                    account_id: Some(&acc.id),
                    provider_id: acc.provider_id,
                    action: "reset_timer",
                    outcome: "ok",
                    message: &log_msg,
                    ..Default::default()
                });

                let probe_ok = if readonly {
                    let _guard = self.lock_account(&acc.id).await;
                    self.probe_account(app, acc).await.is_ok()
                } else {
                    self.probe_and_maybe_warmup(app, &acc.id).await.is_ok()
                };

                let updated_acc = self
                    .db
                    .list_accounts()
                    .ok()
                    .and_then(|list| list.into_iter().find(|a| a.id == account_id));
                let after_now = Utc::now();
                let mut waves = self
                    .reset_waves
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for (target, _) in due_targets {
                    if let Some(w) = waves.get_mut(&target.key) {
                        let resolved =
                            probe_ok && is_reset_target_resolved(&target, updated_acc.as_ref());
                        advance_reset_wave(w, resolved, after_now);
                    }
                }
            }
        }

        // 依据最新落库结果重算下一次精确唤醒时刻
        let refreshed_targets = self
            .db
            .list_accounts()
            .map(|list| collect_reset_targets(&list))
            .unwrap_or_default();
        let mut waves = self
            .reset_waves
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        sync_reset_waves(&mut waves, &refreshed_targets, Utc::now());
        earliest_pending_reset_fire(&waves)
    }
}

pub async fn run_exact_reset_loop(engine: Arc<DesktopEngine>, app: AppHandle) {
    loop {
        let now = Utc::now();
        let next_fire = engine.process_due_exact_resets(Some(&app), now).await;
        tray::refresh_tray_menu(&app, &engine);
        let wait_secs = next_fire
            .map(|dt| (dt - Utc::now()).num_milliseconds())
            .map(|ms| {
                let clamped = ms.clamp(100, RESET_MAX_SLEEP_SECS * 1000);
                StdDuration::from_millis(clamped as u64)
            })
            .unwrap_or_else(|| StdDuration::from_secs(RESET_MAX_SLEEP_SECS as u64));

        tokio::select! {
            _ = tokio::time::sleep(wait_secs) => {}
            _ = engine.reset_timer_notify.notified() => {}
        }
    }
}
