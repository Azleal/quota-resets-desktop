use chrono::{DateTime, Duration, Utc};

use crate::models::{AccountProfile, ScopeBackoffState, ScopeBackoffView};
use crate::scheduler::{parse_rfc3339_utc, slugify_group};

pub const ACCOUNT_BACKOFF_SCOPE: &str = "__account__";
pub const RETRY_BACKOFF_MINS: [i64; 4] = [2, 5, 15, 30];
pub const HALF_OPEN_INTERVALS_MINS: [i64; 4] = [60, 120, 240, 360];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    AuthRequired,
    RateLimited,
    SelfHealable,
    Retryable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeAttemptGate {
    Allowed { is_half_open: bool },
    BackoffWaiting,
    CircuitWaiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackoffTransition {
    pub next_state: ScopeBackoffState,
    pub delay_minutes: i64,
    pub tripped_breaker: bool,
    pub should_notify: bool,
}

const FAILURE_PATTERN_TABLE: &[(&[&str], FailureClass)] = &[
    (
        &[
            "folder isn't trusted",
            "this folder isn't trusted",
            "trust this folder",
            "yes, i trust this folder",
        ],
        FailureClass::SelfHealable,
    ),
    (
        &[
            "not logged in",
            "please run /login",
            "please log in",
            "authentication required",
            "authentication failed",
            "invalid authentication",
            "login required",
            "expired token",
            "invalid api key",
            "unauthorized",
            "http 401",
            "status 401",
            "status: 401",
            "401 unauthorized",
        ],
        FailureClass::AuthRequired,
    ),
    (
        &[
            "rate limit",
            "rate_limit",
            "usage limit",
            "quota exceeded",
            "quota exhausted",
            "out of quota",
            "quota limit",
            "insufficient quota",
            "too many requests",
            "http 429",
            "status 429",
            "status: 429",
            "429 too many",
            "exhausted",
        ],
        FailureClass::RateLimited,
    ),
];

/// 按声明式规则表归类 CLI 失败原因，避免无限堆砌分支判断。
pub fn classify_cli_failure(exit_code: Option<i32>, stdout: &str, stderr: &str) -> FailureClass {
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    for (patterns, class) in FAILURE_PATTERN_TABLE {
        if patterns.iter().any(|pat| combined.contains(pat)) {
            return *class;
        }
    }
    if exit_code == Some(401) {
        return FailureClass::AuthRequired;
    }
    if exit_code == Some(429) {
        return FailureClass::RateLimited;
    }
    FailureClass::Retryable
}

/// 根据已有退避状态计算下一次失败后的有界指数退避或半开试探周期。
pub fn compute_next_retry_outcome(
    account_id: &str,
    scope_key: &str,
    prev: Option<&ScopeBackoffState>,
    now: DateTime<Utc>,
    err_detail: &str,
) -> BackoffTransition {
    compute_next_retry_with_reason(account_id, scope_key, prev, now, err_detail, None)
}

pub fn compute_next_retry_with_reason(
    account_id: &str,
    scope_key: &str,
    prev: Option<&ScopeBackoffState>,
    now: DateTime<Utc>,
    err_detail: &str,
    pending_reason: Option<&str>,
) -> BackoffTransition {
    let summary = err_detail.chars().take(180).collect::<String>();
    let resolved_reason = pending_reason
        .map(ToString::to_string)
        .or_else(|| prev.and_then(|s| s.pending_reason.clone()));
    if let Some(prev_state) = prev {
        if prev_state.circuit_broken {
            let next_stage = (prev_state.half_open_stage + 1)
                .min((HALF_OPEN_INTERVALS_MINS.len() - 1) as u32);
            let delay_minutes = HALF_OPEN_INTERVALS_MINS[next_stage as usize];
            return BackoffTransition {
                next_state: ScopeBackoffState {
                    account_id: account_id.to_string(),
                    scope_key: scope_key.to_string(),
                    consecutive_failures: prev_state.consecutive_failures.saturating_add(1),
                    next_retry_at: Some((now + Duration::minutes(delay_minutes)).to_rfc3339()),
                    half_open_stage: next_stage,
                    circuit_broken: true,
                    last_error: Some(summary),
                    pending_reason: resolved_reason,
                    updated_at: now.to_rfc3339(),
                },
                delay_minutes,
                tripped_breaker: true,
                should_notify: false,
            };
        }
    }

    let next_failures = prev.map_or(1, |s| s.consecutive_failures.saturating_add(1));
    if (next_failures as usize) <= RETRY_BACKOFF_MINS.len() {
        let delay_minutes = RETRY_BACKOFF_MINS[(next_failures - 1) as usize];
        return BackoffTransition {
            next_state: ScopeBackoffState {
                account_id: account_id.to_string(),
                scope_key: scope_key.to_string(),
                consecutive_failures: next_failures,
                next_retry_at: Some((now + Duration::minutes(delay_minutes)).to_rfc3339()),
                half_open_stage: 0,
                circuit_broken: false,
                last_error: Some(summary),
                pending_reason: resolved_reason,
                updated_at: now.to_rfc3339(),
            },
            delay_minutes,
            tripped_breaker: false,
            should_notify: false,
        };
    }

    let delay_minutes = HALF_OPEN_INTERVALS_MINS[0];
    BackoffTransition {
        next_state: ScopeBackoffState {
            account_id: account_id.to_string(),
            scope_key: scope_key.to_string(),
            consecutive_failures: next_failures,
            next_retry_at: Some((now + Duration::minutes(delay_minutes)).to_rfc3339()),
            half_open_stage: 0,
            circuit_broken: true,
            last_error: Some(summary),
            pending_reason: resolved_reason,
            updated_at: now.to_rfc3339(),
        },
        delay_minutes,
        tripped_breaker: true,
        should_notify: true,
    }
}

pub fn is_scope_attempt_due(
    scope_state: Option<&ScopeBackoffState>,
    account_state: Option<&ScopeBackoffState>,
    now: DateTime<Utc>,
) -> ScopeAttemptGate {
    let mut any_half_open = false;
    for state in [scope_state, account_state].into_iter().flatten() {
        let due = parse_rfc3339_utc(state.next_retry_at.as_deref())
            .map(|dt| dt <= now)
            .unwrap_or(false);
        if !due {
            return if state.circuit_broken {
                ScopeAttemptGate::CircuitWaiting
            } else {
                ScopeAttemptGate::BackoffWaiting
            };
        }
        if state.circuit_broken {
            any_half_open = true;
        }
    }
    ScopeAttemptGate::Allowed {
        is_half_open: any_half_open,
    }
}

pub fn should_trip_account_circuit(
    acc: &AccountProfile,
    all_states: &[ScopeBackoffState],
) -> bool {
    let broken_keys: Vec<&str> = all_states
        .iter()
        .filter(|s| s.circuit_broken)
        .map(|s| s.scope_key.as_str())
        .collect();
    if broken_keys.contains(&ACCOUNT_BACKOFF_SCOPE) {
        return true;
    }
    if acc.quota_groups.len() <= 1 {
        return !broken_keys.is_empty();
    }
    acc.quota_groups
        .iter()
        .all(|g| broken_keys.contains(&slugify_group(&g.group_name).as_str()))
}

pub fn to_backoff_views(states: Vec<ScopeBackoffState>) -> Vec<ScopeBackoffView> {
    let max_retries = RETRY_BACKOFF_MINS.len() as u32;
    states
        .into_iter()
        .filter(|s| s.consecutive_failures > 0 || s.circuit_broken)
        .map(|s| ScopeBackoffView {
            scope_key: s.scope_key,
            consecutive_failures: s.consecutive_failures,
            max_retries,
            next_retry_at: s.next_retry_at,
            half_open_stage: s.half_open_stage,
            circuit_broken: s.circuit_broken,
            last_error: s.last_error,
        })
        .collect()
}
