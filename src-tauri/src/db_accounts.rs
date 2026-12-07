use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{ModelQuotaGroup, StrategyTemplate, TriggerMode};

fn derive_restored_trigger_mode(
    provider_id: &str,
    tpl: StrategyTemplate,
    linked_mode: Option<TriggerMode>,
) -> &'static str {
    if provider_id == "grok" {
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
                .unwrap_or(StrategyTemplate::AlwaysRolling);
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

#[allow(clippy::too_many_arguments)]
pub fn record_probe_result(
    conn: &Connection,
    account_id: &str,
    exhausted: bool,
    remaining_percent: Option<f64>,
    weekly_remaining_percent: Option<f64>,
    next_reset_at: Option<&str>,
    session_healthy: bool,
    probed_at: &str,
    account_email: Option<&str>,
    plan_tier: Option<&str>,
    quota_groups: &[ModelQuotaGroup],
) -> Result<bool, String> {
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
    let existing_window_duration: u32 = conn
        .query_row(
            "SELECT window_duration_minutes FROM accounts WHERE id = ?1",
            params![account_id],
            |row| row.get(0),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or(300);
    let window_duration_minutes = if existing_window_duration == 0 {
        0
    } else {
        primary_group_window_mins.unwrap_or(existing_window_duration)
    };
    let all_5h_unstarted = !quota_groups.is_empty()
        && quota_groups
            .iter()
            .filter_map(|g| g.five_hour.as_ref())
            .all(|b| b.unstarted);
    let clear_stale_reset = session_healthy
        && !exhausted
        && next_reset_at.is_none()
        && remaining_percent.map(|p| p >= 99.99).unwrap_or(false);
    let now_utc = Utc::now();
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
    let clear_window_start = clear_stale_reset || all_5h_unstarted;
    let rows = conn
        .execute(
            "UPDATE accounts SET
               exhausted = ?2,
               remaining_percent = COALESCE(?3, remaining_percent),
               weekly_remaining_percent = COALESCE(?4, weekly_remaining_percent),
               window_duration_minutes = ?13,
               window_started_at = CASE
                 WHEN ?14 = 1 THEN NULL
                 ELSE COALESCE(?12, CASE WHEN window_started_at > ?7 THEN NULL ELSE window_started_at END)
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
               quota_groups_json = COALESCE(?10, quota_groups_json)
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
            ],
        )
        .map_err(|e| format!("record probe result: {e}"))?;
    Ok(rows > 0)
}
