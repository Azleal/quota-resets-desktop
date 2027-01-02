use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{ModelQuotaGroup, ProviderId, StrategyTemplate, TriggerMode};

fn derive_restored_trigger_mode(
    provider_id: &str,
    tpl: StrategyTemplate,
    linked_mode: Option<TriggerMode>,
) -> &'static str {
    let supports_warmup = ProviderId::from_str_id(provider_id)
        .map(|pid| crate::providers::get_adapter(pid).supports_auto_warmup())
        .unwrap_or(false);
    if !supports_warmup {
        return "manual";
    }
    let resolved = linked_mode.unwrap_or(match tpl {
        StrategyTemplate::ScheduledTimes => TriggerMode::Scheduled,
        StrategyTemplate::NotifyOnly => TriggerMode::Manual,
        StrategyTemplate::AlwaysRolling | StrategyTemplate::WorkdayPrewarm => TriggerMode::Auto,
    });
    match resolved {
        TriggerMode::Auto => "auto",
        TriggerMode::Scheduled => "scheduled",
        TriggerMode::Manual => "manual",
        TriggerMode::Paused => "auto",
    }
}

pub fn backfill_initial_sort_order(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        UPDATE accounts
           SET sort_order = rowid
         WHERE sort_order IS NULL OR sort_order = 0;
        ",
    )
    .map_err(|e| format!("backfill sort_order: {e}"))
}

pub fn backfill_missing_isolation(conn: &mut Connection, app_data_root: &Path) -> Result<(), String> {
    let accounts: Vec<(String, String, String, Option<String>)> = {
        let mut stmt = conn
            .prepare("SELECT id, provider_id, isolation_dir, workspace_dir FROM accounts")
            .map_err(|e| format!("prepare backfill isolation: {e}"))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| format!("query backfill isolation: {e}"))?;
        let mut list = Vec::new();
        for item in rows {
            list.push(item.map_err(|e| format!("read backfill row: {e}"))?);
        }
        list
    };
    let sandbox_root = app_data_root.join("sandbox");
    let tx = conn
        .transaction()
        .map_err(|e| format!("backfill isolation tx: {e}"))?;
    for (id, provider_raw, iso_raw, ws_raw) in accounts {
        let Some(provider_id) = ProviderId::from_str_id(&provider_raw) else {
            continue;
        };
        if provider_id == ProviderId::Grok {
            continue;
        }
        let had_empty_iso = iso_raw.trim().is_empty();
        let had_empty_ws = ws_raw
            .as_deref()
            .map(str::trim)
            .map(|s| s.is_empty())
            .unwrap_or(true);
        if !had_empty_iso && !had_empty_ws {
            continue;
        }
        let (iso_dir, ws_dir) = crate::providers::isolation::ensure_account_isolation_paths(
            app_data_root,
            &sandbox_root,
            provider_id,
            (!had_empty_iso).then_some(iso_raw.as_str()),
            ws_raw.as_deref(),
            "",
            None,
        )?;
        if had_empty_iso {
            tx.execute(
                "UPDATE accounts SET
                   isolation_dir = ?2,
                   workspace_dir = ?3,
                   account_email = NULL,
                   plan_tier = NULL,
                   quota_groups_json = NULL,
                   remaining_percent = NULL,
                   weekly_remaining_percent = NULL,
                   window_started_at = NULL,
                   next_reset_at = NULL,
                   exhausted = 0,
                   session_healthy = 0,
                   circuit_broken = 0,
                   circuit_reason = NULL,
                   last_warmup_at = NULL,
                   last_probe_at = NULL
                 WHERE id = ?1",
                params![id, iso_dir, ws_dir],
            )
            .map_err(|e| format!("backfill unisolated account: {e}"))?;
            tx.execute(
                "DELETE FROM idempotency_locks WHERE account_id = ?1",
                params![id],
            )
            .map_err(|e| format!("clear unisolated locks: {e}"))?;
        } else {
            tx.execute(
                "UPDATE accounts SET workspace_dir = ?2 WHERE id = ?1",
                params![id, ws_dir],
            )
            .map_err(|e| format!("backfill workspace dir: {e}"))?;
        }
    }
    tx.commit().map_err(|e| format!("commit backfill isolation: {e}"))
}

pub fn reorder_accounts(conn: &mut Connection, ordered_ids: &[String]) -> Result<(), String> {
    if ordered_ids.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction().map_err(|e| format!("reorder tx: {e}"))?;
    let mut next_order: i64 = 1;
    for id in ordered_ids {
        let rows = tx
            .execute(
                "UPDATE accounts SET sort_order = ?2 WHERE id = ?1",
                params![id, next_order],
            )
            .map_err(|e| format!("update account sort_order: {e}"))?;
        if rows > 0 {
            next_order += 1;
        }
    }
    tx.commit().map_err(|e| format!("commit reorder: {e}"))
}

pub fn set_accounts_paused(
    conn: &mut Connection,
    account_ids: &[String],
    paused: bool,
) -> Result<usize, String> {
    if account_ids.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction().map_err(|e| format!("pause tx: {e}"))?;
    let mut updated = 0_usize;

    for id in account_ids {
        if paused {
            updated += tx
                .execute(
                    "UPDATE accounts SET trigger_mode = 'paused' WHERE id = ?1",
                    params![id],
                )
                .map_err(|e| format!("pause account: {e}"))?;
        } else {
            let row: Option<(String, String, Option<String>)> = tx
                .query_row(
                    "SELECT a.provider_id, a.template, t.trigger_mode
                       FROM accounts a
                       LEFT JOIN strategy_templates t ON t.id = a.template_id
                      WHERE a.id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| format!("load account for resume: {e}"))?;

            let Some((provider_id, tpl_raw, linked_mode_raw)) = row else {
                continue;
            };
            let tpl: StrategyTemplate = serde_json::from_str(&format!("\"{tpl_raw}\""))
                .map_err(|e| format!("invalid strategy template '{tpl_raw}': {e}"))?;
            let linked_mode: Option<TriggerMode> = linked_mode_raw
                .as_deref()
                .and_then(|s| serde_json::from_str(&format!("\"{s}\"")).ok());
            let target_mode = derive_restored_trigger_mode(&provider_id, tpl, linked_mode);

            updated += tx
                .execute(
                    "UPDATE accounts SET trigger_mode = ?2 WHERE id = ?1",
                    params![id, target_mode],
                )
                .map_err(|e| format!("resume account: {e}"))?;
        }
    }

    tx.commit().map_err(|e| format!("commit pause/resume: {e}"))?;
    Ok(updated)
}

#[derive(Debug, Clone, Default)]
pub struct ProbeResultRecord<'a> {
    pub account_id: &'a str,
    pub exhausted: bool,
    pub remaining_percent: Option<f64>,
    pub weekly_remaining_percent: Option<f64>,
    pub next_reset_at: Option<&'a str>,
    pub session_healthy: bool,
    pub probed_at: &'a str,
    pub account_email: Option<&'a str>,
    pub plan_tier: Option<&'a str>,
    pub quota_groups: &'a [ModelQuotaGroup],
}

pub fn record_probe_result(conn: &Connection, rec: &ProbeResultRecord<'_>) -> Result<bool, String> {
    let ProbeResultRecord {
        account_id,
        exhausted,
        remaining_percent,
        weekly_remaining_percent,
        next_reset_at,
        session_healthy,
        probed_at,
        account_email,
        plan_tier,
        quota_groups,
    } = *rec;
    let groups_json = if quota_groups.is_empty() {
        None
    } else {
        Some(serde_json::to_string(quota_groups).map_err(|e| e.to_string())?)
    };
    let primary_group_window_mins = quota_groups
        .iter()
        .filter_map(|g| g.five_hour.as_ref()?.window_duration_minutes)
        .filter(|&m| m > 0)
        .min();
    struct PrevAccountProbeState {
        window_duration_minutes: u32,
        window_started_at: Option<String>,
        next_reset_at: Option<String>,
        session_healthy: bool,
        circuit_broken: bool,
        circuit_reason: Option<String>,
    }
    let prev_state = conn
        .query_row(
            "SELECT window_duration_minutes, window_started_at, next_reset_at, session_healthy, circuit_broken, circuit_reason FROM accounts WHERE id = ?1",
            params![account_id],
            |row| {
                Ok(PrevAccountProbeState {
                    window_duration_minutes: row.get(0)?,
                    window_started_at: row.get(1)?,
                    next_reset_at: row.get(2)?,
                    session_healthy: row.get::<_, i64>(3)? != 0,
                    circuit_broken: row.get::<_, i64>(4)? != 0,
                    circuit_reason: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|e| format!("load account probe state: {e}"))?
        .unwrap_or(PrevAccountProbeState {
            window_duration_minutes: 300,
            window_started_at: None,
            next_reset_at: None,
            session_healthy: true,
            circuit_broken: false,
            circuit_reason: None,
        });
    let existing_window_duration = prev_state.window_duration_minutes;
    let existing_started_raw = prev_state.window_started_at;
    let existing_next_raw = prev_state.next_reset_at;
    let prev_session_healthy = prev_state.session_healthy;
    let prev_circuit_broken = prev_state.circuit_broken;
    let prev_circuit_reason = prev_state.circuit_reason;
    let window_duration_minutes = if existing_window_duration == 0 {
        0
    } else {
        primary_group_window_mins.unwrap_or(existing_window_duration)
    };
    let five_hour_buckets: Vec<_> = quota_groups
        .iter()
        .filter_map(|g| g.five_hour.as_ref())
        .collect();
    let all_5h_unstarted =
        !five_hour_buckets.is_empty() && five_hour_buckets.iter().all(|b| b.unstarted);
    let now_utc = chrono::DateTime::parse_from_rfc3339(probed_at)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let existing_next_expired = existing_next_raw
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|dt| dt.with_timezone(&Utc) <= now_utc);
    let existing_started_future = existing_started_raw
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .is_some_and(|dt| dt.with_timezone(&Utc) > now_utc + chrono::Duration::minutes(1));
    let clear_stale_reset = (session_healthy
        && !exhausted
        && next_reset_at.is_none()
        && remaining_percent.map(|p| p >= 99.99).unwrap_or(false))
        || (!exhausted && next_reset_at.is_none() && existing_next_expired);
    let derived_window_started = if window_duration_minutes == 0 || all_5h_unstarted {
        None
    } else {
        let from_groups = quota_groups
            .iter()
            .filter_map(|g| {
                let b = g.five_hour.as_ref()?;
                if b.unstarted {
                    return None;
                }
                let dt = chrono::DateTime::parse_from_rfc3339(b.reset_at.as_deref()?)
                    .ok()?
                    .with_timezone(&Utc);
                let mins = b.window_duration_minutes.unwrap_or(window_duration_minutes);
                let started_dt = dt - chrono::Duration::minutes(i64::from(mins));
                (started_dt <= now_utc + chrono::Duration::minutes(1)).then_some(started_dt)
            })
            .min();
        from_groups
            .or_else(|| {
                if exhausted {
                    return None;
                }
                next_reset_at.and_then(|iso| {
                    let dt = chrono::DateTime::parse_from_rfc3339(iso)
                        .ok()?
                        .with_timezone(&Utc);
                    let started_dt =
                        dt - chrono::Duration::minutes(i64::from(window_duration_minutes));
                    (started_dt <= now_utc + chrono::Duration::minutes(1))
                        .then_some(started_dt)
                })
            })
            .map(|dt| dt.to_rfc3339())
    };
    let clear_window_start = clear_stale_reset || all_5h_unstarted || existing_started_future;
    let clear_groups_json = exhausted && quota_groups.is_empty();
    let rows = conn
        .execute(
            "UPDATE accounts SET
               exhausted = ?2,
               remaining_percent = COALESCE(?3, remaining_percent),
               weekly_remaining_percent = COALESCE(?4, weekly_remaining_percent),
               window_duration_minutes = ?13,
               window_started_at = CASE
                 WHEN ?12 IS NOT NULL THEN ?12
                 WHEN ?14 = 1 THEN NULL
                 ELSE window_started_at
               END,
               next_reset_at = CASE WHEN ?11 = 1 THEN NULL ELSE COALESCE(?5, next_reset_at) END,
               session_healthy = ?6,
               circuit_broken = CASE
                 WHEN ?6 = 1 AND session_healthy = 0 AND circuit_reason = 'CLI 需要重新授权登录' THEN 0
                 WHEN ?6 = 1 AND ?2 = 0 AND circuit_reason = '仍处于官方限流中，已熔断等待下次 Reset' THEN 0
                 ELSE circuit_broken
               END,
               circuit_reason = CASE
                 WHEN ?6 = 1 AND session_healthy = 0 AND circuit_reason = 'CLI 需要重新授权登录' THEN NULL
                 WHEN ?6 = 1 AND ?2 = 0 AND circuit_reason = '仍处于官方限流中，已熔断等待下次 Reset' THEN NULL
                 ELSE circuit_reason
               END,
               last_probe_at = ?7,
               account_email = COALESCE(?8, account_email),
               plan_tier = COALESCE(?9, plan_tier),
               quota_groups_json = CASE
                 WHEN ?15 = 1 THEN NULL
                 ELSE COALESCE(?10, quota_groups_json)
               END
             WHERE id = ?1",
            params![
                account_id,
                if exhausted { 1_i64 } else { 0_i64 },
                remaining_percent,
                weekly_remaining_percent,
                next_reset_at,
                if session_healthy { 1_i64 } else { 0_i64 },
                probed_at,
                account_email,
                plan_tier,
                groups_json,
                if clear_stale_reset { 1_i64 } else { 0_i64 },
                derived_window_started,
                window_duration_minutes,
                if clear_window_start { 1_i64 } else { 0_i64 },
                if clear_groups_json { 1_i64 } else { 0_i64 },
            ],
        )
        .map_err(|e| format!("record probe result: {e}"))?;
    // 仅当本次探针确实把「鉴权失效」或「官方限流」导致的账号级熔断从 1 恢复为 0 时，才清理对应退避记录；
    // 绝不在账号级 circuit_broken 本就为 0（例如 AGY 仅单组熔断）时误删局部模型组的 backoff_state。
    let cleared_auth_or_rate_breaker = rows > 0
        && prev_circuit_broken
        && ((session_healthy
            && !prev_session_healthy
            && prev_circuit_reason.as_deref() == Some("CLI 需要重新授权登录"))
            || (session_healthy
                && !exhausted
                && prev_circuit_reason.as_deref() == Some("仍处于官方限流中，已熔断等待下次 Reset")));
    if cleared_auth_or_rate_breaker {
        let _ = conn.execute(
            "DELETE FROM backoff_state WHERE account_id = ?1",
            params![account_id],
        );
    }
    Ok(rows > 0)
}
