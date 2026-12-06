use chrono::{DateTime, Datelike, Duration, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};

use crate::models::{AccountProfile, StrategyTemplate, TriggerMode, WindowStatus};
use crate::providers::get_adapter;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowEval {
    pub status: WindowStatus,
    pub remaining_seconds: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoDecision {
    Trigger { window_key: String, reason: String },
    Skip(&'static str),
}

pub fn parse_rfc3339_utc(raw: Option<&str>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

pub fn evaluate_account_window(account: &AccountProfile, now: DateTime<Utc>) -> WindowEval {
    let adapter = get_adapter(account.provider_id);
    if !adapter.supports_auto_warmup() || account.window_duration_minutes == 0 {
        return WindowEval {
            status: WindowStatus::FixedAuto,
            remaining_seconds: parse_rfc3339_utc(account.next_reset_at.as_deref())
                .map(|t| (t - now).num_seconds().max(0)),
        };
    }

    let explicit_next = parse_rfc3339_utc(account.next_reset_at.as_deref());
    let started = parse_rfc3339_utc(account.window_started_at.as_deref());
    let computed_next = explicit_next.or_else(|| {
        started.map(|s| s + Duration::minutes(i64::from(account.window_duration_minutes)))
    });

    let Some(next_at) = computed_next else {
        return WindowEval {
            status: WindowStatus::Unknown,
            remaining_seconds: None,
        };
    };

    let rem = (next_at - now).num_seconds();
    if rem <= 0 {
        return WindowEval {
            status: WindowStatus::ReadyIdle,
            remaining_seconds: Some(0),
        };
    }

    WindowEval {
        status: if account.exhausted {
            WindowStatus::ExhaustedWaiting
        } else {
            WindowStatus::ActiveCounting
        },
        remaining_seconds: Some(rem),
    }
}

pub fn parse_hhmm(raw: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(raw.trim(), "%H:%M").ok()
}

pub fn is_weekday(day: Weekday) -> bool {
    !matches!(day, Weekday::Sat | Weekday::Sun)
}

pub fn is_within_hhmm_range(now_time: NaiveTime, start_raw: &str, end_raw: &str) -> bool {
    let Some(start) = parse_hhmm(start_raw) else {
        return true;
    };
    let Some(end) = parse_hhmm(end_raw) else {
        return true;
    };
    if start == end {
        return true;
    }
    if start < end {
        now_time >= start && now_time <= end
    } else {
        now_time >= start || now_time <= end
    }
}

pub fn matching_scheduled_slot(account: &AccountProfile, local_dt: NaiveDateTime) -> Option<String> {
    let now_time = local_dt.time();
    for slot in &account.scheduled_times {
        let Some(target) = parse_hhmm(slot) else {
            continue;
        };
        let diff_secs = (now_time - target).num_seconds();
        if (0..=300).contains(&diff_secs) {
            return Some(format!("{}:{}", local_dt.format("%Y-%m-%d"), slot.trim()));
        }
    }
    None
}

pub fn build_idempotency_key(account: &AccountProfile, local_dt: NaiveDateTime, slot_key: Option<&str>) -> String {
    if let Some(slot) = slot_key {
        return format!("{}:sched:{}", account.id, slot);
    }
    if let Some(next_at) = account.next_reset_at.as_deref() {
        return format!("{}:win:{}", account.id, next_at);
    }
    if let Some(started) = account.window_started_at.as_deref() {
        return format!("{}:start:{}", account.id, started);
    }
    format!("{}:day:{}", account.id, local_dt.format("%Y-%m-%d-%H"))
}

/// 评估当前时刻（不看窗口校准时间，仅校验服务能力、熔断状态与激活时段/排班策略）是否允许自动唤醒。
pub fn is_auto_policy_permitted<Tz: TimeZone>(
    account: &AccountProfile,
    global_mode: TriggerMode,
    now_utc: DateTime<Utc>,
    local_tz: &Tz,
    lock_exists: impl Fn(&str) -> bool,
) -> Result<(Option<String>, String), &'static str> {
    let adapter = get_adapter(account.provider_id);
    if !adapter.supports_auto_warmup() {
        return Err("provider_fixed_schedule");
    }
    if account.circuit_broken {
        return Err("circuit_broken");
    }
    if !account.session_healthy {
        return Err("auth_required");
    }
    if matches!(global_mode, TriggerMode::Paused | TriggerMode::Manual) {
        return Err("global_mode_blocked");
    }
    if matches!(account.trigger_mode, TriggerMode::Paused | TriggerMode::Manual)
        || matches!(account.template, StrategyTemplate::NotifyOnly)
    {
        return Err("account_mode_manual_or_paused");
    }

    let local_naive = now_utc.with_timezone(local_tz).naive_local();
    if account.weekdays_only && !is_weekday(local_naive.weekday()) {
        return Err("weekend_quiet");
    }

    let effective_scheduled = matches!(global_mode, TriggerMode::Scheduled)
        || matches!(account.trigger_mode, TriggerMode::Scheduled)
        || matches!(account.template, StrategyTemplate::ScheduledTimes);

    if effective_scheduled {
        let Some(slot_id) = matching_scheduled_slot(account, local_naive) else {
            return Err("outside_scheduled_slot");
        };
        let key = format!("{}:sched:{}", account.id, slot_id);
        if lock_exists(&key) {
            return Err("idempotent_locked");
        }
        return Ok((Some(key), "scheduled_slot_ready".to_string()));
    }

    if matches!(account.template, StrategyTemplate::WorkdayPrewarm)
        && !is_within_hhmm_range(
            local_naive.time(),
            &account.active_start_hhmm,
            &account.active_end_hhmm,
        )
    {
        return Err("outside_active_hours");
    }

    Ok((None, "window_ready_idle".to_string()))
}

/// 基于官方 `usage` 探针回报的真实剩余百分比与重置时间，判断是否已重置为 100% 且需要立即唤醒开窗。
/// 防止同一活跃周期因微量 token 仍显示 100% 而反复触发：若当前已持有未来的 `next_reset_at` 且并非刚从 `<99.9%` 跃迁回 `100%`，返回 false。
pub fn should_trigger_after_probe(
    prev_remaining: Option<f64>,
    new_remaining: Option<f64>,
    effective_next_reset_at: Option<&str>,
    now_utc: DateTime<Utc>,
) -> bool {
    let Some(curr) = new_remaining else {
        return false;
    };
    if curr < 99.9 {
        return false;
    }
    if prev_remaining.map(|p| p < 99.9).unwrap_or(false) {
        return true;
    }
    let has_active_future_window = parse_rfc3339_utc(effective_next_reset_at)
        .map(|dt| dt > now_utc)
        .unwrap_or(false);
    !has_active_future_window
}

pub fn evaluate_auto_trigger<Tz: TimeZone>(
    account: &AccountProfile,
    global_mode: TriggerMode,
    now_utc: DateTime<Utc>,
    local_tz: &Tz,
    lock_exists: impl Fn(&str) -> bool,
) -> AutoDecision {
    let policy = match is_auto_policy_permitted(account, global_mode, now_utc, local_tz, &lock_exists) {
        Ok(p) => p,
        Err(reason) => return AutoDecision::Skip(reason),
    };

    let eval = evaluate_account_window(account, now_utc);
    if matches!(eval.status, WindowStatus::Unknown) {
        return AutoDecision::Skip("window_uncalibrated");
    }
    if !matches!(eval.status, WindowStatus::ReadyIdle) {
        return AutoDecision::Skip("window_already_active_or_waiting");
    }

    let local_naive = now_utc.with_timezone(local_tz).naive_local();
    let key = policy
        .0
        .unwrap_or_else(|| build_idempotency_key(account, local_naive, None));
    if lock_exists(&key) {
        return AutoDecision::Skip("idempotent_locked");
    }

    AutoDecision::Trigger {
        window_key: key,
        reason: policy.1,
    }
}
