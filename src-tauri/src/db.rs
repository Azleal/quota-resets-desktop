use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::audit_file;
use crate::db_accounts;
use crate::models::{
    AccountProfile, AppSettings, AuditLogEntry, ModelQuotaGroup, ProviderId, PulseProviderState,
    StrategyTemplate, StrategyTemplateRecord, TokenUsage, TriggerMode,
};
use crate::pulse;
use crate::templates;

pub struct DbHandle {
    pub(crate) conn: Mutex<Connection>,
    log_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct AuditLogRecord<'a> {
    pub account_id: Option<&'a str>,
    pub provider_id: ProviderId,
    pub action: &'a str,
    pub outcome: &'a str,
    pub message: &'a str,
    pub sent_prompt: Option<&'a str>,
    pub usage: Option<&'a TokenUsage>,
    pub remaining_percent: Option<f64>,
    pub duration_ms: Option<i64>,
}

impl DbHandle {
    pub fn open_file(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create db parent: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("open sqlite: {e}"))?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;")
            .map_err(|e| format!("configure sqlite pragmas: {e}"))?;
        let log_path = path.parent().map(|p| p.join("logs").join("audit-logs.jsonl"));
        let handle = Self {
            conn: Mutex::new(conn),
            log_path,
        };
        handle.migrate()?;
        if let Some(app_data) = path.parent() {
            handle.backfill_missing_isolation(app_data)?;
        }
        handle.sync_log_file_on_startup()?;
        Ok(handle)
    }

    pub fn log_file_path(&self) -> Option<PathBuf> {
        self.log_path.clone()
    }

    /// 为历史未配置独立隔离目录或随机工作区的 CLI 账号自动补全唯一隔离路径；
    /// 若此前 `isolation_dir` 为空（曾落入系统默认全局 HOME），同步重置受串号污染的缓存态，提示在各自独立环境重新授权。
    pub fn backfill_missing_isolation(&self, app_data_root: &Path) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        db_accounts::backfill_missing_isolation(&mut conn, app_data_root)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("open memory sqlite: {e}"))?;
        let handle = Self {
            conn: Mutex::new(conn),
            log_path: None,
        };
        handle.migrate()?;
        Ok(handle)
    }

    fn migrate(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS kv_store (
              k TEXT PRIMARY KEY,
              v TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS accounts (
              id TEXT PRIMARY KEY,
              provider_id TEXT NOT NULL,
              alias TEXT NOT NULL,
              isolation_dir TEXT NOT NULL,
              workspace_dir TEXT,
              account_email TEXT,
              plan_tier TEXT,
              quota_groups_json TEXT,
              trigger_mode TEXT NOT NULL,
              template TEXT NOT NULL,
              active_start_hhmm TEXT NOT NULL,
              active_end_hhmm TEXT NOT NULL,
              weekdays_only INTEGER NOT NULL,
              scheduled_times_json TEXT NOT NULL,
              window_duration_minutes INTEGER NOT NULL,
              prompt_text TEXT NOT NULL,
              window_started_at TEXT,
              next_reset_at TEXT,
              exhausted INTEGER NOT NULL DEFAULT 0,
              remaining_percent REAL,
              weekly_remaining_percent REAL,
              session_healthy INTEGER NOT NULL DEFAULT 1,
              circuit_broken INTEGER NOT NULL DEFAULT 0,
              circuit_reason TEXT,
              last_warmup_at TEXT,
              last_probe_at TEXT,
              sort_order INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS idempotency_locks (
              window_key TEXT PRIMARY KEY,
              account_id TEXT NOT NULL,
              triggered_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_idempotency_locks_account ON idempotency_locks(account_id);
            CREATE TABLE IF NOT EXISTS pulse_cache (
              provider_id TEXT PRIMARY KEY,
              display_name TEXT NOT NULL,
              latest_reset_id TEXT,
              latest_reset_at TEXT,
              reset_type TEXT,
              latest_event_at TEXT,
              latest_event_kind TEXT,
              outage_status TEXT NOT NULL,
              detail_url TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS audit_logs (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              created_at TEXT NOT NULL,
              account_id TEXT,
              provider_id TEXT NOT NULL,
              action TEXT NOT NULL,
              outcome TEXT NOT NULL,
              message TEXT NOT NULL,
              sent_prompt TEXT,
              input_tokens INTEGER,
              output_tokens INTEGER,
              total_tokens INTEGER,
              cost_usd REAL,
              remaining_percent REAL,
              duration_ms INTEGER
            );
            ",
        )
        .map_err(|e| format!("migrate sqlite: {e}"))?;

        let alters = [
            "ALTER TABLE accounts ADD COLUMN account_email TEXT",
            "ALTER TABLE accounts ADD COLUMN plan_tier TEXT",
            "ALTER TABLE accounts ADD COLUMN quota_groups_json TEXT",
            "ALTER TABLE accounts ADD COLUMN template_id TEXT",
            "ALTER TABLE accounts ADD COLUMN remaining_percent REAL",
            "ALTER TABLE accounts ADD COLUMN weekly_remaining_percent REAL",
            "ALTER TABLE accounts ADD COLUMN session_healthy INTEGER NOT NULL DEFAULT 1",
            "ALTER TABLE audit_logs ADD COLUMN sent_prompt TEXT",
            "ALTER TABLE audit_logs ADD COLUMN input_tokens INTEGER",
            "ALTER TABLE audit_logs ADD COLUMN output_tokens INTEGER",
            "ALTER TABLE audit_logs ADD COLUMN total_tokens INTEGER",
            "ALTER TABLE audit_logs ADD COLUMN cost_usd REAL",
            "ALTER TABLE audit_logs ADD COLUMN remaining_percent REAL",
            "ALTER TABLE accounts ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
        ];
        for sql in alters {
            if let Err(err) = conn.execute(sql, []) {
                let msg = err.to_string().to_ascii_lowercase();
                if !msg.contains("duplicate column") {
                    return Err(format!("alter schema failed ({sql}): {err}"));
                }
            }
        }

        crate::db_backoff::migrate_backoff_table(&conn)?;
        templates::migrate_and_seed_templates(&conn)?;
        db_accounts::backfill_initial_sort_order(&conn)?;

        // 一次性清理早期脚手架预置进既有数据库的 4 个假占位账号及过时占位档位文本（仅执行一次）
        let purged: Option<String> = conn
            .query_row(
                "SELECT v FROM kv_store WHERE k = 'seeded_placeholders_purged_v1'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap_or(None);
        if purged.is_none() {
            let _ = conn.execute_batch(
                "
                DELETE FROM idempotency_locks WHERE account_id IN ('claude-default', 'codex-default', 'agy-default', 'grok-notify');
                DELETE FROM accounts WHERE id IN ('claude-default', 'codex-default', 'agy-default', 'grok-notify');
                UPDATE accounts SET plan_tier = NULL WHERE plan_tier LIKE '%个模型分档池';
                INSERT OR REPLACE INTO kv_store (k, v) VALUES ('seeded_placeholders_purged_v1', '1');
                ",
            );
        }
        Ok(())
    }

    pub fn get_kv(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.query_row("SELECT v FROM kv_store WHERE k = ?1", params![key], |row| row.get(0))
            .optional()
            .map_err(|e| format!("read kv: {e}"))
    }

    pub fn set_kv(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO kv_store (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![key, value],
        )
        .map_err(|e| format!("write kv: {e}"))?;
        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        Self::get_settings_with_conn(&conn)
    }

    fn get_settings_with_conn(conn: &Connection) -> Result<AppSettings, String> {
        let raw: Option<String> = conn
            .query_row("SELECT v FROM kv_store WHERE k = 'app_settings'", [], |row| row.get(0))
            .optional()
            .map_err(|e| format!("read kv: {e}"))?;
        match raw {
            Some(text) => {
                // 兼容读取旧版 settings JSON，只保留当前结构字段，平滑忽略已废弃字段
                let merged = serde_json::from_str::<serde_json::Value>(&text)
                    .map_err(|e| format!("parse settings: {e}"))?;
                let mut base = serde_json::to_value(AppSettings::default()).unwrap();
                if let (Some(base_obj), Some(in_obj)) = (base.as_object_mut(), merged.as_object()) {
                    for (k, v) in in_obj {
                        if base_obj.contains_key(k) {
                            base_obj.insert(k.clone(), v.clone());
                        }
                    }
                }
                serde_json::from_value::<AppSettings>(base).map_err(|e| format!("decode settings: {e}"))
            }
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let raw = serde_json::to_string(settings).map_err(|e| format!("serialize settings: {e}"))?;
        self.set_kv("app_settings", &raw)
    }

    pub fn set_global_mode_atomic(&self, mode: TriggerMode) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut settings = Self::get_settings_with_conn(&conn)?;
        settings.global_mode = mode;
        let raw = serde_json::to_string(&settings).map_err(|e| format!("serialize settings: {e}"))?;
        conn.execute(
            "INSERT INTO kv_store (k, v) VALUES ('app_settings', ?1) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![raw],
        )
        .map_err(|e| format!("save global_mode: {e}"))?;
        Ok(())
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountProfile>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, provider_id, alias, isolation_dir, workspace_dir, account_email, plan_tier, quota_groups_json,
                        trigger_mode, template, active_start_hhmm, active_end_hhmm, weekdays_only, scheduled_times_json,
                        window_duration_minutes, prompt_text, window_started_at, next_reset_at,
                        exhausted, remaining_percent, weekly_remaining_percent, session_healthy,
                        circuit_broken, circuit_reason, last_warmup_at, last_probe_at, template_id
                 FROM accounts ORDER BY sort_order ASC, provider_id ASC, rowid ASC",
            )
            .map_err(|e| format!("prepare accounts: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let provider_raw: String = row.get(1)?;
                let groups_raw: Option<String> = row.get(7)?;
                let mode_raw: String = row.get(8)?;
                let tpl_raw: String = row.get(9)?;
                let sched_raw: String = row.get(13)?;
                let provider_id = ProviderId::from_str_id(&provider_raw).ok_or_else(|| {
                    rusqlite::Error::FromSqlConversionFailure(
                        1,
                        rusqlite::types::Type::Text,
                        format!("unknown provider_id '{provider_raw}'").into(),
                    )
                })?;
                let trigger_mode = serde_json::from_str(&format!("\"{mode_raw}\""))
                    .unwrap_or(TriggerMode::Paused);
                let template = serde_json::from_str(&format!("\"{tpl_raw}\""))
                    .unwrap_or(StrategyTemplate::NotifyOnly);
                Ok(AccountProfile {
                    id: row.get(0)?,
                    provider_id,
                    alias: row.get(2)?,
                    isolation_dir: row.get(3)?,
                    workspace_dir: row.get(4)?,
                    account_email: row.get(5)?,
                    plan_tier: row.get(6)?,
                    quota_groups: groups_raw
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default(),
                    template_id: row.get(26)?,
                    trigger_mode,
                    template,
                    active_start_hhmm: row.get(10)?,
                    active_end_hhmm: row.get(11)?,
                    weekdays_only: row.get::<_, i64>(12)? != 0,
                    scheduled_times: serde_json::from_str(&sched_raw).unwrap_or_default(),
                    window_duration_minutes: row.get::<_, u32>(14)?,
                    prompt_text: row.get(15)?,
                    window_started_at: row.get(16)?,
                    next_reset_at: row.get(17)?,
                    exhausted: row.get::<_, i64>(18)? != 0,
                    remaining_percent: row.get(19)?,
                    weekly_remaining_percent: row.get(20)?,
                    session_healthy: row.get::<_, i64>(21)? != 0,
                    circuit_broken: row.get::<_, i64>(22)? != 0,
                    circuit_reason: row.get(23)?,
                    last_warmup_at: row.get(24)?,
                    last_probe_at: row.get(25)?,
                })
            })
            .map_err(|e| format!("query accounts: {e}"))?;

        let mut list = Vec::new();
        for item in rows {
            list.push(item.map_err(|e| format!("read account row: {e}"))?);
        }
        Ok(list)
    }

    pub fn upsert_account(&self, acc: &AccountProfile) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("upsert account tx: {e}"))?;
        let prev_identity: Option<(String, String)> = tx
            .query_row(
                "SELECT provider_id, isolation_dir FROM accounts WHERE id = ?1",
                params![acc.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("read existing account: {e}"))?;
        if acc.provider_id != ProviderId::Grok && !acc.isolation_dir.trim().is_empty() {
            let norm_target = crate::providers::isolation::normalize_isolation_cmp(&acc.isolation_dir);
            let mut dup_stmt = tx
                .prepare("SELECT id, isolation_dir FROM accounts WHERE id != ?1 AND provider_id != 'grok'")
                .map_err(|e| format!("prepare duplicate isolation check: {e}"))?;
            let others = dup_stmt
                .query_map(params![acc.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| format!("query duplicate isolation check: {e}"))?;
            for row in others {
                let (other_id, other_iso) =
                    row.map_err(|e| format!("read duplicate isolation row: {e}"))?;
                let norm_other = crate::providers::isolation::normalize_isolation_cmp(&other_iso);
                if !norm_other.is_empty() && norm_other == norm_target {
                    return Err(format!(
                        "Isolation directory is already assigned to account '{other_id}'."
                    ));
                }
            }
        }
        let env_changed = prev_identity.as_ref().is_some_and(|(p, iso)| {
            p != acc.provider_id.as_str()
                || crate::providers::isolation::normalize_isolation_cmp(iso)
                    != crate::providers::isolation::normalize_isolation_cmp(&acc.isolation_dir)
        });

        let mode_json = serde_json::to_string(&acc.trigger_mode).map_err(|e| e.to_string())?;
        let mode_str = mode_json.trim_matches('"');
        let tpl_json = serde_json::to_string(&acc.template).map_err(|e| e.to_string())?;
        let tpl_str = tpl_json.trim_matches('"');
        let sched_json = serde_json::to_string(&acc.scheduled_times).map_err(|e| e.to_string())?;
        let groups_json = if acc.quota_groups.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&acc.quota_groups).map_err(|e| e.to_string())?)
        };

        tx.execute(
            "INSERT INTO accounts (
               id, provider_id, alias, isolation_dir, workspace_dir, account_email, plan_tier, quota_groups_json,
               trigger_mode, template, active_start_hhmm, active_end_hhmm, weekdays_only, scheduled_times_json,
               window_duration_minutes, prompt_text, window_started_at, next_reset_at,
               exhausted, remaining_percent, weekly_remaining_percent, session_healthy,
               circuit_broken, circuit_reason, last_warmup_at, last_probe_at, template_id, sort_order
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, COALESCE((SELECT MAX(sort_order) FROM accounts), 0) + 1)
             ON CONFLICT(id) DO UPDATE SET
               provider_id = excluded.provider_id,
               alias = excluded.alias,
               isolation_dir = excluded.isolation_dir,
               workspace_dir = COALESCE(excluded.workspace_dir, accounts.workspace_dir),
               template_id = excluded.template_id,
               trigger_mode = excluded.trigger_mode,
               template = excluded.template,
               active_start_hhmm = excluded.active_start_hhmm,
               active_end_hhmm = excluded.active_end_hhmm,
               weekdays_only = excluded.weekdays_only,
               scheduled_times_json = excluded.scheduled_times_json,
               window_duration_minutes = excluded.window_duration_minutes,
               prompt_text = excluded.prompt_text,
               -- 隔离目录或厂商变更时完整重置运行态；未变更时保留实时探针状态并允许补充/保留邮箱与档位信息
               account_email = CASE
                 WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN excluded.account_email
                 ELSE COALESCE(excluded.account_email, accounts.account_email)
               END,
               plan_tier = CASE
                 WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN excluded.plan_tier
                 ELSE COALESCE(excluded.plan_tier, accounts.plan_tier)
               END,
               quota_groups_json = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.quota_groups_json END,
               remaining_percent = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.remaining_percent END,
               weekly_remaining_percent = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.weekly_remaining_percent END,
               window_started_at = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.window_started_at END,
               next_reset_at = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.next_reset_at END,
               exhausted = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN 0 ELSE accounts.exhausted END,
               circuit_broken = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN 0 ELSE accounts.circuit_broken END,
               circuit_reason = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.circuit_reason END,
               last_warmup_at = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.last_warmup_at END,
               last_probe_at = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN NULL ELSE accounts.last_probe_at END,
               session_healthy = CASE WHEN accounts.isolation_dir != excluded.isolation_dir OR accounts.provider_id != excluded.provider_id THEN 0 ELSE accounts.session_healthy END",
            params![
                acc.id,
                acc.provider_id.as_str(),
                acc.alias,
                acc.isolation_dir,
                acc.workspace_dir,
                acc.account_email,
                acc.plan_tier,
                groups_json,
                mode_str,
                tpl_str,
                acc.active_start_hhmm,
                acc.active_end_hhmm,
                if acc.weekdays_only { 1_i64 } else { 0_i64 },
                sched_json,
                acc.window_duration_minutes,
                acc.prompt_text,
                acc.window_started_at,
                acc.next_reset_at,
                if acc.exhausted { 1_i64 } else { 0_i64 },
                acc.remaining_percent,
                acc.weekly_remaining_percent,
                if acc.session_healthy { 1_i64 } else { 0_i64 },
                if acc.circuit_broken { 1_i64 } else { 0_i64 },
                acc.circuit_reason,
                acc.last_warmup_at,
                acc.last_probe_at,
                acc.template_id,
            ],
        )
        .map_err(|e| format!("upsert account: {e}"))?;
        if env_changed {
            tx.execute(
                "DELETE FROM idempotency_locks WHERE account_id = ?1",
                params![acc.id],
            )
            .map_err(|e| format!("clear stale locks on isolation change: {e}"))?;
            tx.execute(
                "DELETE FROM backoff_state WHERE account_id = ?1",
                params![acc.id],
            )
            .map_err(|e| format!("clear stale backoff on isolation change: {e}"))?;
        }
        tx.commit().map_err(|e| format!("commit upsert account: {e}"))?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("delete account tx: {e}"))?;
        tx.execute("DELETE FROM idempotency_locks WHERE account_id = ?1", params![id])
            .map_err(|e| format!("delete account locks: {e}"))?;
        tx.execute("DELETE FROM backoff_state WHERE account_id = ?1", params![id])
            .map_err(|e| format!("delete account backoff: {e}"))?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", params![id])
            .map_err(|e| format!("delete account: {e}"))?;
        tx.commit().map_err(|e| format!("commit delete account: {e}"))?;
        Ok(())
    }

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

    #[allow(clippy::too_many_arguments)]
    pub fn record_probe_result(
        &self,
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
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        db_accounts::record_probe_result(
            &conn,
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
        )
    }

    pub fn save_pulses(&self, pulses: &[PulseProviderState]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        pulse::save_pulses_db(&mut conn, pulses)
    }

    pub fn list_pulses(&self) -> Result<Vec<PulseProviderState>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        pulse::list_pulses_db(&conn)
    }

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

    fn sync_log_file_on_startup(&self) -> Result<(), String> {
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

    pub fn clear_audit_logs(&self, scope: &str) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        audit_file::clear_logs(&mut conn, self.log_path.as_deref(), scope)
    }

    pub fn list_templates(&self) -> Result<Vec<StrategyTemplateRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        templates::list_templates(&conn)
    }

    pub fn get_template_by_id(&self, id: &str) -> Result<Option<StrategyTemplateRecord>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        templates::get_template_by_id(&conn, id)
    }

    pub fn upsert_template(
        &self,
        tpl: &StrategyTemplateRecord,
        sync_accounts: bool,
    ) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        templates::upsert_template(&mut conn, tpl, sync_accounts)
    }

    pub fn delete_template(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        templates::delete_custom_template(&conn, id)
    }

    pub fn reset_builtin_template(&self, id: &str, sync_accounts: bool) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        templates::reset_builtin_template(&mut conn, id, sync_accounts)
    }

    pub fn reorder_accounts(&self, ordered_ids: &[String]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        db_accounts::reorder_accounts(&mut conn, ordered_ids)
    }

    pub fn set_accounts_paused(&self, account_ids: &[String], paused: bool) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        db_accounts::set_accounts_paused(&mut conn, account_ids, paused)
    }
}
