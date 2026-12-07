use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{StrategyTemplate, TriggerMode};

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
