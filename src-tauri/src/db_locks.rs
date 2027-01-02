use chrono::Utc;
use rusqlite::{params, OptionalExtension};

use crate::db::DbHandle;

impl DbHandle {
    pub fn has_idempotency_lock(&self, window_key: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let found: Option<String> = conn
            .query_row(
                "SELECT window_key FROM idempotency_locks WHERE window_key = ?1",
                params![window_key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("check lock: {e}"))?;
        Ok(found.is_some())
    }

    pub fn record_idempotency_lock(&self, window_key: &str, account_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let inserted = conn
            .execute(
                "INSERT OR IGNORE INTO idempotency_locks (window_key, account_id, triggered_at) VALUES (?1, ?2, ?3)",
                params![window_key, account_id, Utc::now().to_rfc3339()],
            )
            .map_err(|e| format!("insert lock: {e}"))?;
        Ok(inserted > 0)
    }

    pub fn delete_idempotency_lock(&self, window_key: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute("DELETE FROM idempotency_locks WHERE window_key = ?1", params![window_key])
            .map_err(|e| format!("delete lock: {e}"))?;
        Ok(())
    }

    pub fn clear_locks_for_account(&self, account_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute("DELETE FROM idempotency_locks WHERE account_id = ?1", params![account_id])
            .map_err(|e| format!("clear account locks: {e}"))?;
        Ok(())
    }

    pub fn latest_lock_time_for_prefix(&self, key_prefix: &str) -> Result<Option<String>, String> {
        Ok(self
            .latest_lock_entry_for_prefix(key_prefix)?
            .map(|(_, triggered_at)| triggered_at))
    }

    pub fn latest_lock_entry_for_prefix(
        &self,
        key_prefix: &str,
    ) -> Result<Option<(String, String)>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let escaped = key_prefix
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("{escaped}%");
        conn.query_row(
            "SELECT window_key, triggered_at FROM idempotency_locks WHERE window_key LIKE ?1 ESCAPE '\\' ORDER BY triggered_at DESC LIMIT 1",
            params![pattern],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("query latest lock: {e}"))
    }

    pub fn record_warmup_success(
        &self,
        account_id: &str,
        started_at: &str,
        next_reset_at: Option<&str>,
        last_warmup_at: &str,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET
                   window_started_at = ?2,
                   next_reset_at = ?3,
                   exhausted = 0,
                   remaining_percent = NULL,
                   session_healthy = 1,
                   circuit_broken = 0,
                   circuit_reason = NULL,
                   last_warmup_at = ?4
                 WHERE id = ?1",
                params![account_id, started_at, next_reset_at, last_warmup_at],
            )
            .map_err(|e| format!("record warmup success: {e}"))?;
        Ok(rows > 0)
    }

    pub fn record_circuit_break(
        &self,
        account_id: &str,
        reason: &str,
        exhausted: bool,
        session_healthy: bool,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET
                   circuit_broken = 1,
                   circuit_reason = ?2,
                   exhausted = CASE WHEN ?3 = 1 THEN 1 ELSE exhausted END,
                   session_healthy = ?4
                 WHERE id = ?1",
                params![
                    account_id,
                    reason,
                    if exhausted { 1_i64 } else { 0_i64 },
                    if session_healthy { 1_i64 } else { 0_i64 }
                ],
            )
            .map_err(|e| format!("record circuit break: {e}"))?;
        Ok(rows > 0)
    }

    pub fn reset_circuit_breaker(&self, account_id: &str) -> Result<bool, String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("reset breaker tx: {e}"))?;
        let rows = tx
            .execute(
                "UPDATE accounts SET circuit_broken = 0, circuit_reason = NULL, session_healthy = 1 WHERE id = ?1",
                params![account_id],
            )
            .map_err(|e| format!("reset circuit breaker: {e}"))?;
        tx.execute(
            "DELETE FROM idempotency_locks WHERE account_id = ?1",
            params![account_id],
        )
        .map_err(|e| format!("clear locks on reset breaker: {e}"))?;
        tx.execute(
            "DELETE FROM backoff_state WHERE account_id = ?1",
            params![account_id],
        )
        .map_err(|e| format!("clear backoff on reset breaker: {e}"))?;
        tx.commit().map_err(|e| format!("commit reset breaker: {e}"))?;
        Ok(rows > 0)
    }
}
