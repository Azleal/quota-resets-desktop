use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::db::DbHandle;
use crate::models::ScopeBackoffState;

pub fn migrate_backoff_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS backoff_state (
          account_id TEXT NOT NULL,
          scope_key TEXT NOT NULL,
          consecutive_failures INTEGER NOT NULL DEFAULT 0,
          next_retry_at TEXT,
          half_open_stage INTEGER NOT NULL DEFAULT 0,
          circuit_broken INTEGER NOT NULL DEFAULT 0,
          last_error TEXT,
          pending_reason TEXT,
          updated_at TEXT NOT NULL,
          PRIMARY KEY (account_id, scope_key)
        );
        CREATE INDEX IF NOT EXISTS idx_backoff_account ON backoff_state(account_id);
        ",
    )
    .map_err(|e| format!("migrate backoff_state: {e}"))?;
    if let Err(err) = conn.execute("ALTER TABLE backoff_state ADD COLUMN pending_reason TEXT", []) {
        if !err.to_string().to_ascii_lowercase().contains("duplicate column") {
            return Err(format!("alter backoff_state pending_reason: {err}"));
        }
    }
    Ok(())
}

fn map_backoff_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScopeBackoffState> {
    Ok(ScopeBackoffState {
        account_id: row.get(0)?,
        scope_key: row.get(1)?,
        consecutive_failures: row.get::<_, u32>(2)?,
        next_retry_at: row.get(3)?,
        half_open_stage: row.get::<_, u32>(4)?,
        circuit_broken: row.get::<_, i64>(5)? != 0,
        last_error: row.get(6)?,
        pending_reason: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

impl DbHandle {
    pub fn get_backoff_state(
        &self,
        account_id: &str,
        scope_key: &str,
    ) -> Result<Option<ScopeBackoffState>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.query_row(
            "SELECT account_id, scope_key, consecutive_failures, next_retry_at,
                    half_open_stage, circuit_broken, last_error, pending_reason, updated_at
             FROM backoff_state WHERE account_id = ?1 AND scope_key = ?2",
            params![account_id, scope_key],
            map_backoff_row,
        )
        .optional()
        .map_err(|e| format!("get backoff state: {e}"))
    }

    pub fn list_backoff_states_for_account(
        &self,
        account_id: &str,
    ) -> Result<Vec<ScopeBackoffState>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT account_id, scope_key, consecutive_failures, next_retry_at,
                        half_open_stage, circuit_broken, last_error, pending_reason, updated_at
                 FROM backoff_state WHERE account_id = ?1 ORDER BY scope_key ASC",
            )
            .map_err(|e| format!("prepare backoff list: {e}"))?;
        let rows = stmt
            .query_map(params![account_id], map_backoff_row)
            .map_err(|e| format!("query backoff list: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect backoff list: {e}"))
    }

    pub fn upsert_backoff_state(&self, state: &ScopeBackoffState) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO backoff_state (
               account_id, scope_key, consecutive_failures, next_retry_at,
               half_open_stage, circuit_broken, last_error, pending_reason, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(account_id, scope_key) DO UPDATE SET
               consecutive_failures = excluded.consecutive_failures,
               next_retry_at = excluded.next_retry_at,
               half_open_stage = excluded.half_open_stage,
               circuit_broken = excluded.circuit_broken,
               last_error = excluded.last_error,
               pending_reason = COALESCE(excluded.pending_reason, backoff_state.pending_reason),
               updated_at = excluded.updated_at",
            params![
                state.account_id,
                state.scope_key,
                state.consecutive_failures,
                state.next_retry_at,
                state.half_open_stage,
                if state.circuit_broken { 1_i64 } else { 0_i64 },
                state.last_error,
                state.pending_reason,
                state.updated_at,
            ],
        )
        .map_err(|e| format!("upsert backoff state: {e}"))?;
        Ok(())
    }

    pub fn clear_backoff_scope(&self, account_id: &str, scope_key: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "DELETE FROM backoff_state WHERE account_id = ?1 AND scope_key = ?2",
            params![account_id, scope_key],
        )
        .map_err(|e| format!("clear backoff scope: {e}"))?;
        Ok(())
    }

    pub fn clear_backoff_for_account(&self, account_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "DELETE FROM backoff_state WHERE account_id = ?1",
            params![account_id],
        )
        .map_err(|e| format!("clear account backoff: {e}"))?;
        Ok(())
    }

    pub fn clear_account_circuit_flag(&self, account_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "UPDATE accounts SET circuit_broken = 0, circuit_reason = NULL WHERE id = ?1",
            params![account_id],
        )
        .map_err(|e| format!("clear account circuit flag: {e}"))?;
        Ok(())
    }

    pub fn has_due_half_open(&self, account_id: &str, now: DateTime<Utc>) -> bool {
        let Ok(states) = self.list_backoff_states_for_account(account_id) else {
            return false;
        };
        states.iter().any(|s| {
            s.circuit_broken
                && s.next_retry_at
                    .as_deref()
                    .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
                    .is_some_and(|dt| dt.with_timezone(&Utc) <= now)
        })
    }
}
