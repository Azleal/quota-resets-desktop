use chrono::{DateTime, Datelike, Duration, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};

use crate::models::{AccountProfile, QuotaBucketInfo, StrategyTemplate, TokenUsage, TriggerMode, WindowStatus};
use crate::providers::{get_adapter, UNSTARTED_RESET_GRACE_SECS};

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

    let mut five_hours = account
        .quota_groups
        .iter()
        .filter_map(|g| g.five_hour.as_ref())
        .peekable();
    if !account.exhausted && five_hours.peek().is_some() && five_hours.all(|b| b.unstarted) {
        return WindowEval {
            status: WindowStatus::ReadyIdle,
            remaining_seconds: None,
        };
    }

    let explicit_next = parse_rfc3339_utc(account.next_reset_at.as_deref());
    let started = parse_rfc3339_utc(account.window_started_at.as_deref())
        .filter(|s| *s <= now + Duration::minutes(1));
    let computed_next = explicit_next.or_else(|| {
        started.map(|s| s + Duration::minutes(i64::from(account.window_duration_minutes)))
    });

    let Some(next_at) = computed_next else {
        return WindowEval {
            status: if account.exhausted {
                WindowStatus::ExhaustedWaiting
            } else {
                WindowStatus::Unknown
            },
            remaining_seconds: None,
        };
    };

    let rem = (next_at - now).num_seconds();
    if account.exhausted {
        return WindowEval {
            status: WindowStatus::ExhaustedWaiting,
            remaining_seconds: Some(rem.max(0)),
        };
    }
    let grace = Duration::seconds(UNSTARTED_RESET_GRACE_SECS);
    if rem <= 0
        || (next_at <= now + grace && account.remaining_percent.is_some_and(|p| p >= 99.99))
    {
        return WindowEval {
            status: WindowStatus::ReadyIdle,
            remaining_seconds: Some(0),
        };
    }

    WindowEval {
        status: WindowStatus::ActiveCounting,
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
    if start == NaiveTime::from_hms_opt(0, 0, 0).unwrap()
        && end == NaiveTime::from_hms_opt(23, 59, 0).unwrap()
    {
        return true;
    }
    if start < end {
        now_time >= start && now_time <= end
    } else {
        now_time >= start || now_time <= end
    }
}

pub fn matching_scheduled_slot(account: &AccountProfile, local_dt: NaiveDateTime) -> Option<String> {
    let today = local_dt.date();
    let yesterday = today - Duration::days(1);
    for slot in &account.scheduled_times {
        let Some(target) = parse_hhmm(slot) else {
            continue;
        };
        for date in [today, yesterday] {
            let candidate = date.and_time(target);
            let diff_secs = (local_dt - candidate).num_seconds();
            if (0..=300).contains(&diff_secs) {
                return Some(format!("{}:{}", date.format("%Y-%m-%d"), slot.trim()));
            }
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

/// 评估当前时刻基础安全/开关权限（不含模板时间窗口限制）：
/// 用于周额度刷新立即开窗，以及作为 5h 窗口权限的前置门禁。
pub fn is_base_auto_permitted(
    account: &AccountProfile,
    global_mode: TriggerMode,
) -> Result<(), &'static str> {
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
    Ok(())
}

/// 评估模板时间规则（仅工作日 / 活跃时段 / 固定触发点）：仅约束 5h 窗口，不影响周额度刷新开窗。
pub fn is_five_hour_time_permitted<Tz: TimeZone>(
    account: &AccountProfile,
    global_mode: TriggerMode,
    now_utc: DateTime<Utc>,
    local_tz: &Tz,
    lock_exists: impl Fn(&str) -> bool,
) -> Result<(Option<String>, String), &'static str> {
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

    if matches!(
        account.template,
        StrategyTemplate::WorkdayPrewarm | StrategyTemplate::AlwaysRolling
    ) && !is_within_hhmm_range(
        local_naive.time(),
        &account.active_start_hhmm,
        &account.active_end_hhmm,
    ) {
        return Err("outside_active_hours");
    }

    Ok((None, "window_ready_idle".to_string()))
}

/// 评估当前时刻（不看窗口校准时间，仅校验服务能力、熔断状态与激活时段/排班策略）是否允许自动唤醒。
pub fn is_auto_policy_permitted<Tz: TimeZone>(
    account: &AccountProfile,
    global_mode: TriggerMode,
    now_utc: DateTime<Utc>,
    local_tz: &Tz,
    lock_exists: impl Fn(&str) -> bool,
) -> Result<(Option<String>, String), &'static str> {
    is_base_auto_permitted(account, global_mode)?;
    is_five_hour_time_permitted(account, global_mode, now_utc, local_tz, lock_exists)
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
    if curr < 99.99 {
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

pub const WEEKLY_CYCLE_MATCH_SECS: i64 = 15 * 60;
pub const WEEKLY_MISSING_RESET_COOLDOWN_HOURS: i64 = 6;

/// 若 CLI 报告该模型组已恢复满额（>=99.99%）：
/// - 未开窗 (`unstarted`) 或倒计时已到期/距今不足 30s/缺失 (`!has_future_reset`) -> 返回 true 立即自动激活；
/// - 相比上次有显著回升（>=1.0% 跳变回满额，覆盖官方原地重置未变 `reset_at` 的场景）-> 返回 true；
/// - `reset_at` 向未来跃迁 >=20 分钟（覆盖官方重置时账号本就空闲 100% 或 >=99.0% 的场景）-> 返回 true；
/// - 同一活跃周期内的微量浮点抖动返回 false，避免重复开窗。
pub fn should_trigger_group_bucket(
    prev: Option<&QuotaBucketInfo>,
    curr: &QuotaBucketInfo,
    now: DateTime<Utc>,
) -> bool {
    should_trigger_group_bucket_with_hint(prev, curr, now, false)
}

pub fn should_trigger_group_bucket_with_hint(
    prev: Option<&QuotaBucketInfo>,
    curr: &QuotaBucketInfo,
    now: DateTime<Utc>,
    pulse_reset_active: bool,
) -> bool {
    if curr.remaining_percent < 99.99 {
        return false;
    }
    if curr.unstarted {
        return true;
    }
    let curr_reset = parse_rfc3339_utc(curr.reset_at.as_deref());
    let has_future_reset = curr_reset
        .map(|dt| dt > now + Duration::seconds(UNSTARTED_RESET_GRACE_SECS))
        .unwrap_or(false);
    if !has_future_reset {
        return true;
    }

    if let Some(p) = prev {
        if curr.remaining_percent - p.remaining_percent >= 1.0 {
            return true;
        }
        let prev_reset = parse_rfc3339_utc(p.reset_at.as_deref());
        let reset_rolled_forward = match (prev_reset, curr_reset) {
            (Some(pr), Some(cr)) => pr <= now || (cr - pr) >= Duration::minutes(20),
            (None, Some(_)) => true,
            _ => false,
        };
        if reset_rolled_forward && (p.remaining_percent < 99.99 || pulse_reset_active || curr_reset.is_some()) {
            return true;
        }
        if pulse_reset_active && p.remaining_percent < 99.9 {
            return true;
        }
    }

    false
}

pub fn has_weekly_bucket_transitioned(prev: Option<&QuotaBucketInfo>, curr: &QuotaBucketInfo) -> bool {
    let Some(p) = prev else {
        return false;
    };
    if curr.remaining_percent < 99.99 {
        return false;
    }
    if curr.remaining_percent - p.remaining_percent >= 1.0 {
        return true;
    }
    match (
        parse_rfc3339_utc(p.reset_at.as_deref()),
        parse_rfc3339_utc(curr.reset_at.as_deref()),
    ) {
        (Some(pr), Some(cr)) => (cr - pr) >= Duration::minutes(20),
        _ => false,
    }
}

pub fn build_weekly_lock_key(
    account_id: &str,
    group_slug: &str,
    curr_wk: &QuotaBucketInfo,
    now: DateTime<Utc>,
) -> String {
    if let Some(dt) = parse_rfc3339_utc(curr_wk.reset_at.as_deref()) {
        format!(
            "{account_id}:{group_slug}:wk:cyc:{}:{}",
            dt.timestamp(),
            now.timestamp_millis()
        )
    } else {
        format!("{account_id}:{group_slug}:wk:ts:{}", now.timestamp_millis())
    }
}

pub fn extract_weekly_cycle_reset_secs(window_key: &str) -> Option<i64> {
    let rest = window_key.split(":wk:cyc:").nth(1)?;
    let secs_str = rest.split(':').next()?;
    secs_str.parse::<i64>().ok()
}

/// 语义化判断周额度锁是否应阻止本次开窗（废除盲目 7 天时间戳锁）：
/// - 若本次官方全局重置 `pulse_reset_id` 已被锁定 -> 阻止重复开窗；
/// - 任意 `:wk:` 锁在 2 分钟内 -> 短防抖阻止紧邻重复开窗；
/// - 有新 `pulse_reset_id` 或真实跃迁 (`wk_transitioned`) -> 放行；
/// - 若最近 `:wk:cyc:` 锁对应的周期 `reset_at` 与当前 `curr_wk.reset_at` 相差 <= 15 分钟 -> 同周期幂等阻止；
/// - 若 `curr_wk.reset_at` 缺失且最近 `:wk:ts:` 锁在 6 小时内 -> 有界防重复，避免上游长期不更新 `reset_at` 时死循环唤醒。
pub fn is_weekly_lock_blocking(
    latest_any_lock_at: Option<DateTime<Utc>>,
    latest_cycle_lock: Option<(&str, DateTime<Utc>)>,
    curr_wk: &QuotaBucketInfo,
    now: DateTime<Utc>,
    wk_transitioned: bool,
    pulse_reset_id: Option<&str>,
    pulse_already_locked: bool,
) -> bool {
    if pulse_already_locked {
        return true;
    }
    if latest_any_lock_at.is_some_and(|t| (now - t) < Duration::minutes(2)) {
        return true;
    }
    if pulse_reset_id.is_some() || wk_transitioned {
        return false;
    }
    if let Some(curr_dt) = parse_rfc3339_utc(curr_wk.reset_at.as_deref()) {
        if let Some((lock_key, _)) = latest_cycle_lock {
            if let Some(locked_secs) = extract_weekly_cycle_reset_secs(lock_key) {
                return (curr_dt.timestamp() - locked_secs).abs() <= WEEKLY_CYCLE_MATCH_SECS;
            }
        }
        return false;
    }
    latest_cycle_lock
        .is_some_and(|(key, lock_at)| key.contains(":wk:ts:") && (now - lock_at) < Duration::hours(WEEKLY_MISSING_RESET_COOLDOWN_HOURS))
}

pub fn slugify_group(name: &str) -> String {
    let s: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    s.trim_matches('-').to_string()
}

pub fn format_policy_block_reason(acc: &AccountProfile, code: &'static str) -> Option<String> {
    match code {
        "weekend_quiet" => Some("策略限制：仅工作日激活（当前周末休眠中）".to_string()),
        "outside_active_hours" => Some(format!(
            "策略限制：当前不在活跃时段 {}-{}",
            acc.active_start_hhmm, acc.active_end_hhmm
        )),
        "outside_scheduled_slot" => Some("定时模式：等待下一个 HH:MM 触发点".to_string()),
        "global_mode_blocked" => Some("全局处于手动或暂停模式".to_string()),
        "account_mode_manual_or_paused" => Some("当前账号处于手动/暂停模式".to_string()),
        _ => None,
    }
}

pub fn format_usage_summary(usage: &TokenUsage) -> String {
    let mut parts = Vec::new();
    if let Some(t) = usage.total_tokens {
        parts.push(format!("{t} tokens"));
    } else if let (Some(i), Some(o)) = (usage.input_tokens, usage.output_tokens) {
        parts.push(format!("in:{i} out:{o}"));
    }
    if let Some(c) = usage.cost_usd {
        parts.push(format!("${c:.4}"));
    }
    parts.join(" · ")
}

/// 若账号当前仍处于有效活跃周期内（`next_reset_at > now + 30s`），保留服务端已开启的真实窗口起止时间；
/// 若未开窗、旧窗口已过期、或距到期不足 30s（按未开窗立即激活），按本次触发时刻推导新的周期起止时间。
pub fn resolve_warmup_window_timestamps(
    acc: &AccountProfile,
    now: DateTime<Utc>,
) -> (String, Option<String>) {
    if acc.window_duration_minutes == 0 {
        return (now.to_rfc3339(), None);
    }
    let dur = Duration::minutes(i64::from(acc.window_duration_minutes));
    if let Some(existing_next) = parse_rfc3339_utc(acc.next_reset_at.as_deref()) {
        if existing_next > now + Duration::seconds(UNSTARTED_RESET_GRACE_SECS) {
            let real_start = (existing_next - dur).to_rfc3339();
            return (real_start, Some(existing_next.to_rfc3339()));
        }
    }
    (now.to_rfc3339(), Some((now + dur).to_rfc3339()))
}
