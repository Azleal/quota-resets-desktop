use std::path::Path;
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{
    AccountProfile, AppSettings, AuditLogEntry, ProviderId, PulseProviderState, StrategyTemplate,
    TriggerMode,
};

pub struct DbHandle {
    conn: Mutex<Connection>,
}

impl DbHandle {
    pub fn open_file(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create db parent: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("open sqlite: {e}"))?;
        let handle = Self {
            conn: Mutex::new(conn),
        };
        handle.migrate()?;
        handle.ensure_default_accounts()?;
        Ok(handle)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("open memory sqlite: {e}"))?;
        let handle = Self {
            conn: Mutex::new(conn),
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
              circuit_broken INTEGER NOT NULL DEFAULT 0,
              circuit_reason TEXT,
              last_warmup_at TEXT,
              last_probe_at TEXT
            );
            CREATE TABLE IF NOT EXISTS idempotency_locks (
              window_key TEXT PRIMARY KEY,
              account_id TEXT NOT NULL,
              triggered_at TEXT NOT NULL
            );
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
              duration_ms INTEGER
            );
            ",
        )
        .map_err(|e| format!("migrate sqlite: {e}"))?;
        Ok(())
    }

    fn ensure_default_accounts(&self) -> Result<(), String> {
        if !self.list_accounts()?.is_empty() {
            return Ok(());
        }
        let defaults = vec![
            AccountProfile {
                id: "claude-default".to_string(),
                provider_id: ProviderId::Claude,
                alias: "Claude Code · 主力账号".to_string(),
                isolation_dir: String::new(),
                workspace_dir: None,
                trigger_mode: TriggerMode::Auto,
                template: StrategyTemplate::WorkdayPrewarm,
                active_start_hhmm: "07:30".to_string(),
                active_end_hhmm: "21:30".to_string(),
                weekdays_only: true,
                scheduled_times: vec!["08:00".to_string(), "13:30".to_string()],
                window_duration_minutes: 300,
                prompt_text: ".".to_string(),
                window_started_at: None,
                next_reset_at: None,
                exhausted: false,
                circuit_broken: false,
                circuit_reason: None,
                last_warmup_at: None,
                last_probe_at: None,
            },
            AccountProfile {
                id: "codex-default".to_string(),
                provider_id: ProviderId::Codex,
                alias: "Codex · 主力账号".to_string(),
                isolation_dir: String::new(),
                workspace_dir: None,
                trigger_mode: TriggerMode::Auto,
                template: StrategyTemplate::WorkdayPrewarm,
                active_start_hhmm: "07:30".to_string(),
                active_end_hhmm: "21:30".to_string(),
                weekdays_only: true,
                scheduled_times: vec!["08:00".to_string()],
                window_duration_minutes: 300,
                prompt_text: ".".to_string(),
                window_started_at: None,
                next_reset_at: None,
                exhausted: false,
                circuit_broken: false,
                circuit_reason: None,
                last_warmup_at: None,
                last_probe_at: None,
            },
            AccountProfile {
                id: "agy-default".to_string(),
                provider_id: ProviderId::Agy,
                alias: "Antigravity · 主力账号".to_string(),
                isolation_dir: String::new(),
                workspace_dir: None,
                trigger_mode: TriggerMode::Auto,
                template: StrategyTemplate::WorkdayPrewarm,
                active_start_hhmm: "07:30".to_string(),
                active_end_hhmm: "21:30".to_string(),
                weekdays_only: true,
                scheduled_times: vec!["08:00".to_string()],
                window_duration_minutes: 300,
                prompt_text: ".".to_string(),
                window_started_at: None,
                next_reset_at: None,
                exhausted: false,
                circuit_broken: false,
                circuit_reason: None,
                last_warmup_at: None,
                last_probe_at: None,
            },
            AccountProfile {
                id: "grok-notify".to_string(),
                provider_id: ProviderId::Grok,
                alias: "xAI Grok · 周池监控".to_string(),
                isolation_dir: String::new(),
                workspace_dir: None,
                trigger_mode: TriggerMode::Manual,
                template: StrategyTemplate::NotifyOnly,
                active_start_hhmm: "00:00".to_string(),
                active_end_hhmm: "23:59".to_string(),
                weekdays_only: false,
                scheduled_times: vec![],
                window_duration_minutes: 0,
                prompt_text: String::new(),
                window_started_at: None,
                next_reset_at: None,
                exhausted: false,
                circuit_broken: false,
                circuit_reason: None,
                last_warmup_at: None,
                last_probe_at: None,
            },
        ];
        for acc in &defaults {
            self.upsert_account(acc)?;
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
            Some(text) => serde_json::from_str::<AppSettings>(&text)
                .map_err(|e| format!("parse settings: {e}")),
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
                "SELECT id, provider_id, alias, isolation_dir, workspace_dir, trigger_mode, template,
                        active_start_hhmm, active_end_hhmm, weekdays_only, scheduled_times_json,
                        window_duration_minutes, prompt_text, window_started_at, next_reset_at,
                        exhausted, circuit_broken, circuit_reason, last_warmup_at, last_probe_at
                 FROM accounts ORDER BY provider_id ASC, id ASC",
            )
            .map_err(|e| format!("prepare accounts: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let provider_raw: String = row.get(1)?;
                let mode_raw: String = row.get(5)?;
                let tpl_raw: String = row.get(6)?;
                let sched_raw: String = row.get(10)?;
                Ok(AccountProfile {
                    id: row.get(0)?,
                    provider_id: ProviderId::from_str_id(&provider_raw).unwrap_or(ProviderId::Claude),
                    alias: row.get(2)?,
                    isolation_dir: row.get(3)?,
                    workspace_dir: row.get(4)?,
                    trigger_mode: serde_json::from_str(&format!("\"{mode_raw}\"")).unwrap_or(TriggerMode::Auto),
                    template: serde_json::from_str(&format!("\"{tpl_raw}\"")).unwrap_or(StrategyTemplate::WorkdayPrewarm),
                    active_start_hhmm: row.get(7)?,
                    active_end_hhmm: row.get(8)?,
                    weekdays_only: row.get::<_, i64>(9)? != 0,
                    scheduled_times: serde_json::from_str(&sched_raw).unwrap_or_default(),
                    window_duration_minutes: row.get::<_, u32>(11)?,
                    prompt_text: row.get(12)?,
                    window_started_at: row.get(13)?,
                    next_reset_at: row.get(14)?,
                    exhausted: row.get::<_, i64>(15)? != 0,
                    circuit_broken: row.get::<_, i64>(16)? != 0,
                    circuit_reason: row.get(17)?,
                    last_warmup_at: row.get(18)?,
                    last_probe_at: row.get(19)?,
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
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mode_json = serde_json::to_string(&acc.trigger_mode).map_err(|e| e.to_string())?;
        let mode_str = mode_json.trim_matches('"');
        let tpl_json = serde_json::to_string(&acc.template).map_err(|e| e.to_string())?;
        let tpl_str = tpl_json.trim_matches('"');
        let sched_json = serde_json::to_string(&acc.scheduled_times).map_err(|e| e.to_string())?;

        conn.execute(
            "INSERT INTO accounts (
               id, provider_id, alias, isolation_dir, workspace_dir, trigger_mode, template,
               active_start_hhmm, active_end_hhmm, weekdays_only, scheduled_times_json,
               window_duration_minutes, prompt_text, window_started_at, next_reset_at,
               exhausted, circuit_broken, circuit_reason, last_warmup_at, last_probe_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
             ON CONFLICT(id) DO UPDATE SET
               provider_id = excluded.provider_id,
               alias = excluded.alias,
               isolation_dir = excluded.isolation_dir,
               workspace_dir = excluded.workspace_dir,
               trigger_mode = excluded.trigger_mode,
               template = excluded.template,
               active_start_hhmm = excluded.active_start_hhmm,
               active_end_hhmm = excluded.active_end_hhmm,
               weekdays_only = excluded.weekdays_only,
               scheduled_times_json = excluded.scheduled_times_json,
               window_duration_minutes = excluded.window_duration_minutes,
               prompt_text = excluded.prompt_text,
               window_started_at = excluded.window_started_at,
               next_reset_at = excluded.next_reset_at,
               exhausted = excluded.exhausted,
               circuit_broken = excluded.circuit_broken,
               circuit_reason = excluded.circuit_reason,
               last_warmup_at = excluded.last_warmup_at,
               last_probe_at = excluded.last_probe_at",
            params![
                acc.id,
                acc.provider_id.as_str(),
                acc.alias,
                acc.isolation_dir,
                acc.workspace_dir,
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
                if acc.circuit_broken { 1_i64 } else { 0_i64 },
                acc.circuit_reason,
                acc.last_warmup_at,
                acc.last_probe_at,
            ],
        )
        .map_err(|e| format!("upsert account: {e}"))?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute("DELETE FROM accounts WHERE id = ?1", params![id])
            .map_err(|e| format!("delete account: {e}"))?;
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

    /// 原子更新单账号窗口激活状态（避免覆盖并发编辑的别名或触发规则，且不会复活已删除账号）。
    pub fn record_warmup_success(
        &self,
        account_id: &str,
        started_at: &str,
        next_reset_at: Option<&str>,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET
                   window_started_at = ?2,
                   next_reset_at = ?3,
                   exhausted = 0,
                   circuit_broken = 0,
                   circuit_reason = NULL,
                   last_warmup_at = ?2
                 WHERE id = ?1",
                params![account_id, started_at, next_reset_at],
            )
            .map_err(|e| format!("record warmup success: {e}"))?;
        Ok(rows > 0)
    }

    pub fn record_circuit_break(
        &self,
        account_id: &str,
        reason: &str,
        exhausted: bool,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET
                   circuit_broken = 1,
                   circuit_reason = ?2,
                   exhausted = CASE WHEN ?3 = 1 THEN 1 ELSE exhausted END
                 WHERE id = ?1",
                params![account_id, reason, if exhausted { 1_i64 } else { 0_i64 }],
            )
            .map_err(|e| format!("record circuit break: {e}"))?;
        Ok(rows > 0)
    }

    pub fn reset_circuit_breaker(&self, account_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET circuit_broken = 0, circuit_reason = NULL WHERE id = ?1",
                params![account_id],
            )
            .map_err(|e| format!("reset circuit breaker: {e}"))?;
        Ok(rows > 0)
    }

    pub fn record_probe_result(
        &self,
        account_id: &str,
        exhausted: bool,
        probed_at: &str,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET exhausted = ?2, last_probe_at = ?3 WHERE id = ?1",
                params![account_id, if exhausted { 1_i64 } else { 0_i64 }, probed_at],
            )
            .map_err(|e| format!("record probe result: {e}"))?;
        Ok(rows > 0)
    }

    pub fn calibrate_window(
        &self,
        account_id: &str,
        started_at: Option<&str>,
        next_reset_at: Option<&str>,
        exhausted: bool,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let rows = conn
            .execute(
                "UPDATE accounts SET window_started_at = ?2, next_reset_at = ?3, exhausted = ?4 WHERE id = ?1",
                params![account_id, started_at, next_reset_at, if exhausted { 1_i64 } else { 0_i64 }],
            )
            .map_err(|e| format!("calibrate window: {e}"))?;
        Ok(rows > 0)
    }

    pub fn save_pulses(&self, pulses: &[PulseProviderState]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("pulse tx: {e}"))?;
        for p in pulses {
            tx.execute(
                "INSERT INTO pulse_cache (
                   provider_id, display_name, latest_reset_id, latest_reset_at, reset_type,
                   latest_event_at, latest_event_kind, outage_status, detail_url
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(provider_id) DO UPDATE SET
                   display_name = excluded.display_name,
                   latest_reset_id = excluded.latest_reset_id,
                   latest_reset_at = excluded.latest_reset_at,
                   reset_type = excluded.reset_type,
                   latest_event_at = excluded.latest_event_at,
                   latest_event_kind = excluded.latest_event_kind,
                   outage_status = excluded.outage_status,
                   detail_url = excluded.detail_url",
                params![
                    p.provider_id,
                    p.display_name,
                    p.latest_reset_id,
                    p.latest_reset_at,
                    p.reset_type,
                    p.latest_event_at,
                    p.latest_event_kind,
                    p.outage_status,
                    p.detail_url,
                ],
            )
            .map_err(|e| format!("upsert pulse: {e}"))?;
        }
        tx.commit().map_err(|e| format!("commit pulse: {e}"))?;
        Ok(())
    }

    pub fn list_pulses(&self) -> Result<Vec<PulseProviderState>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT provider_id, display_name, latest_reset_id, latest_reset_at, reset_type,
                        latest_event_at, latest_event_kind, outage_status, detail_url
                 FROM pulse_cache ORDER BY provider_id ASC",
            )
            .map_err(|e| format!("prepare pulse: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(PulseProviderState {
                    provider_id: row.get(0)?,
                    display_name: row.get(1)?,
                    latest_reset_id: row.get(2)?,
                    latest_reset_at: row.get(3)?,
                    reset_type: row.get(4)?,
                    latest_event_at: row.get(5)?,
                    latest_event_kind: row.get(6)?,
                    outage_status: row.get(7)?,
                    detail_url: row.get(8)?,
                })
            })
            .map_err(|e| format!("query pulse: {e}"))?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| format!("read pulse: {e}"))?);
        }
        Ok(out)
    }

    pub fn append_log(
        &self,
        account_id: Option<&str>,
        provider_id: ProviderId,
        action: &str,
        outcome: &str,
        message: &str,
        duration_ms: Option<i64>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO audit_logs (created_at, account_id, provider_id, action, outcome, message, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                Utc::now().to_rfc3339(),
                account_id,
                provider_id.as_str(),
                action,
                outcome,
                message,
                duration_ms,
            ],
        )
        .map_err(|e| format!("insert log: {e}"))?;
        conn.execute(
            "DELETE FROM audit_logs WHERE id NOT IN (SELECT id FROM audit_logs ORDER BY id DESC LIMIT 300)",
            [],
        )
        .map_err(|e| format!("prune logs: {e}"))?;
        Ok(())
    }

    pub fn list_logs(&self, limit: usize) -> Result<Vec<AuditLogEntry>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, account_id, provider_id, action, outcome, message, duration_ms
                 FROM audit_logs ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| format!("prepare logs: {e}"))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok(AuditLogEntry {
                    id: row.get(0)?,
                    created_at: row.get(1)?,
                    account_id: row.get(2)?,
                    provider_id: row.get(3)?,
                    action: row.get(4)?,
                    outcome: row.get(5)?,
                    message: row.get(6)?,
                    duration_ms: row.get(7)?,
                })
            })
            .map_err(|e| format!("query logs: {e}"))?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| format!("read log: {e}"))?);
        }
        Ok(out)
    }
}
