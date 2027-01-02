use chrono::Utc;
use rusqlite::params;

use crate::audit_file;
use crate::db::{AuditLogRecord, DbHandle};
use crate::models::{AuditLogEntry, LogSummary7d};

impl DbHandle {
    pub fn append_log_record(&self, rec: &AuditLogRecord<'_>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let u = rec.usage;
        let created_at = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO audit_logs (
               created_at, account_id, provider_id, action, outcome, message,
               sent_prompt, input_tokens, output_tokens, total_tokens, cost_usd, remaining_percent, duration_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                created_at,
                rec.account_id,
                rec.provider_id.as_str(),
                rec.action,
                rec.outcome,
                rec.message,
                rec.sent_prompt,
                u.and_then(|x| x.input_tokens.map(|v| v as i64)),
                u.and_then(|x| x.output_tokens.map(|v| v as i64)),
                u.and_then(|x| x.total_tokens.map(|v| v as i64)),
                u.and_then(|x| x.cost_usd),
                rec.remaining_percent,
                rec.duration_ms,
            ],
        )
        .map_err(|e| format!("insert log: {e}"))?;
        let row_id = conn.last_insert_rowid();
        if let Some(ref lp) = self.log_path {
            let entry = AuditLogEntry {
                id: row_id,
                created_at,
                account_id: rec.account_id.map(ToString::to_string),
                provider_id: rec.provider_id.as_str().to_string(),
                action: rec.action.to_string(),
                outcome: rec.outcome.to_string(),
                message: rec.message.to_string(),
                sent_prompt: rec.sent_prompt.map(ToString::to_string),
                input_tokens: u.and_then(|x| x.input_tokens),
                output_tokens: u.and_then(|x| x.output_tokens),
                total_tokens: u.and_then(|x| x.total_tokens),
                cost_usd: u.and_then(|x| x.cost_usd),
                remaining_percent: rec.remaining_percent,
                duration_ms: rec.duration_ms,
            };
            if let Err(err) = audit_file::append_entry(lp, &entry) {
                eprintln!("[quota-resets] failed to append audit log file '{}': {err}", lp.display());
            }
        }
        Ok(())
    }

    pub(crate) fn sync_log_file_on_startup(&self) -> Result<(), String> {
        let Some(ref lp) = self.log_path else {
            return Ok(());
        };
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        audit_file::sync_on_startup(&mut conn, lp)
    }

    pub fn list_logs(&self, limit: usize) -> Result<Vec<AuditLogEntry>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        audit_file::list_balanced_logs(&conn, limit)
    }

    pub fn log_summary_7d(&self, cutoff_iso: &str) -> Result<LogSummary7d, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        audit_file::compute_log_summary_7d(&conn, cutoff_iso)
    }

    pub fn clear_audit_logs(&self, scope: &str) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        audit_file::clear_logs(&mut conn, self.log_path.as_deref(), scope)
    }

}
