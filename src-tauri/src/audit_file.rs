use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rusqlite::{params, Connection};

use crate::models::{AuditLogEntry, LogSummary7d};

fn open_private_file(opts: &mut OpenOptions, path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        opts.mode(0o600);
    }
    opts.open(path)
}

pub fn append_entry(path: &Path, entry: &AuditLogEntry) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create audit log dir: {e}"))?;
    }
    let line = serde_json::to_string(entry).map_err(|e| format!("serialize audit log: {e}"))?;
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    let mut file = open_private_file(&mut opts, path)
        .map_err(|e| format!("open audit log file: {e}"))?;
    writeln!(file, "{line}").map_err(|e| format!("write audit log file: {e}"))?;
    Ok(())
}

pub fn read_entries(path: &Path) -> Result<Vec<AuditLogEntry>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = OpenOptions::new()
        .read(true)
        .open(path)
        .map_err(|e| format!("read audit log file: {e}"))?;
    let reader = BufReader::new(file);
    let mut entries = Vec::new();
    for line in reader.lines() {
        let Ok(raw) = line else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(item) = serde_json::from_str::<AuditLogEntry>(trimmed) {
            entries.push(item);
        }
    }
    Ok(entries)
}

pub fn write_all_entries(path: &Path, entries: &[AuditLogEntry]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create audit log dir: {e}"))?;
    }
    let tmp = path.with_extension(format!("jsonl.{}.tmp", std::process::id()));
    {
        let mut opts = OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        let mut file = open_private_file(&mut opts, &tmp)
            .map_err(|e| format!("create temp audit log file: {e}"))?;
        for entry in entries {
            let line = serde_json::to_string(entry).map_err(|e| format!("serialize log: {e}"))?;
            writeln!(file, "{line}").map_err(|e| format!("write temp log: {e}"))?;
        }
        file.flush().map_err(|e| format!("flush temp log: {e}"))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("replace audit log file: {e}"))?;
    Ok(())
}

/// 启动时将历史 SQLite 与持久化 `audit-logs.jsonl` 日志文件对齐：
/// - 若首次启用日志文件（文件不存在或为空），把库内已有历史导出至日志文件；
/// - 若库内记录少于文件记录（例如曾被旧版本截断或换库），从日志文件补全回数据库，确保重启不丢历史。
pub fn hydrate_and_sync(
    conn: &mut Connection,
    log_path: &Path,
    db_rows_asc: Vec<AuditLogEntry>,
) -> Result<(), String> {
    if !log_path.exists() {
        write_all_entries(log_path, &db_rows_asc)?;
        return Ok(());
    }

    let file_rows = read_entries(log_path)?;
    if file_rows.is_empty() && !db_rows_asc.is_empty() {
        write_all_entries(log_path, &db_rows_asc)?;
        return Ok(());
    }

    let db_ids: std::collections::HashSet<i64> = db_rows_asc.iter().map(|r| r.id).collect();
    let max_file_id = file_rows.iter().map(|r| r.id).max().unwrap_or(0);

    let tx = conn
        .transaction()
        .map_err(|e| format!("hydrate audit logs tx: {e}"))?;
    for entry in &file_rows {
        if !db_ids.contains(&entry.id) {
            tx.execute(
                "INSERT OR IGNORE INTO audit_logs (
                   id, created_at, account_id, provider_id, action, outcome, message,
                   sent_prompt, input_tokens, output_tokens, total_tokens, cost_usd, remaining_percent, duration_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    entry.id,
                    entry.created_at,
                    entry.account_id,
                    entry.provider_id,
                    entry.action,
                    entry.outcome,
                    entry.message,
                    entry.sent_prompt,
                    entry.input_tokens.map(|v| v as i64),
                    entry.output_tokens.map(|v| v as i64),
                    entry.total_tokens.map(|v| v as i64),
                    entry.cost_usd,
                    entry.remaining_percent,
                    entry.duration_ms,
                ],
            )
            .map_err(|e| format!("hydrate audit log row {}: {e}", entry.id))?;
        }
    }
    tx.commit().map_err(|e| format!("commit hydrate audit logs: {e}"))?;

    // 将库内新于日志文件最大 ID 的记录追加写入日志文件
    for entry in &db_rows_asc {
        if entry.id > max_file_id {
            append_entry(log_path, entry)?;
        }
    }
    Ok(())
}

pub fn map_audit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditLogEntry> {
    Ok(AuditLogEntry {
        id: row.get(0)?,
        created_at: row.get(1)?,
        account_id: row.get(2)?,
        provider_id: row.get(3)?,
        action: row.get(4)?,
        outcome: row.get(5)?,
        message: row.get(6)?,
        sent_prompt: row.get(7)?,
        input_tokens: row.get::<_, Option<i64>>(8)?.and_then(|v| u64::try_from(v).ok()),
        output_tokens: row.get::<_, Option<i64>>(9)?.and_then(|v| u64::try_from(v).ok()),
        total_tokens: row.get::<_, Option<i64>>(10)?.and_then(|v| u64::try_from(v).ok()),
        cost_usd: row.get(11)?,
        remaining_percent: row.get(12)?,
        duration_ms: row.get(13)?,
    })
}

pub fn sync_on_startup(conn: &mut Connection, log_path: &Path) -> Result<(), String> {
    let list = {
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, account_id, provider_id, action, outcome, message,
                        sent_prompt, input_tokens, output_tokens, total_tokens, cost_usd, remaining_percent, duration_ms
                 FROM audit_logs ORDER BY id ASC",
            )
            .map_err(|e| format!("prepare sync logs: {e}"))?;
        let rows = stmt
            .query_map([], map_audit_row)
            .map_err(|e| format!("query sync logs: {e}"))?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| format!("read sync log: {e}"))?);
        }
        out
    };
    hydrate_and_sync(conn, log_path, list)
}

fn query_bucket(conn: &Connection, filter_sql: &str, limit: usize) -> Result<Vec<AuditLogEntry>, String> {
    let sql = format!(
        "SELECT id, created_at, account_id, provider_id, action, outcome, message,
                sent_prompt, input_tokens, output_tokens, total_tokens, cost_usd, remaining_percent, duration_ms
         FROM audit_logs WHERE {filter_sql} ORDER BY id DESC LIMIT ?1"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("prepare logs: {e}"))?;
    let rows = stmt
        .query_map(params![limit as i64], map_audit_row)
        .map_err(|e| format!("query logs: {e}"))?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item.map_err(|e| format!("read log: {e}"))?);
    }
    Ok(out)
}

pub fn list_balanced_logs(conn: &Connection, limit: usize) -> Result<Vec<AuditLogEntry>, String> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let ops = query_bucket(conn, "action != 'probe'", limit)?;
    let probes = query_bucket(conn, "action = 'probe'", limit)?;

    let (ops_take, probes_take) = if ops.len() + probes.len() <= limit {
        (ops.len(), probes.len())
    } else {
        let half = limit / 2;
        if ops.len() <= half {
            (ops.len(), (limit - ops.len()).min(probes.len()))
        } else if probes.len() <= limit - half {
            ((limit - probes.len()).min(ops.len()), probes.len())
        } else {
            (half, limit - half)
        }
    };

    let mut out = Vec::with_capacity(ops_take + probes_take);
    out.extend(ops.into_iter().take(ops_take));
    out.extend(probes.into_iter().take(probes_take));
    out.sort_by_key(|b| std::cmp::Reverse(b.id));
    Ok(out)
}

pub fn compute_log_summary_7d(conn: &Connection, cutoff_iso: &str) -> Result<LogSummary7d, String> {
    let (warmups, blocks, probes): (i64, i64, i64) = conn
        .query_row(
            "SELECT
               COALESCE(SUM(CASE WHEN outcome = 'ok' AND action IN ('warmup_sent', 'manual_trigger', 'circuit_auto_recovered') THEN 1 ELSE 0 END), 0),
               COALESCE(SUM(CASE WHEN outcome IN ('error', 'warn') THEN 1 ELSE 0 END), 0),
               COALESCE(SUM(CASE WHEN action IN ('probe', 'pulse_probe') THEN 1 ELSE 0 END), 0)
             FROM audit_logs
             WHERE created_at >= ?1",
            params![cutoff_iso],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| format!("compute 7d log summary: {e}"))?;
    Ok(LogSummary7d {
        warmups: warmups.max(0) as u64,
        blocks: blocks.max(0) as u64,
        probes: probes.max(0) as u64,
    })
}

pub fn clear_logs(conn: &mut Connection, log_path: Option<&Path>, scope: &str) -> Result<usize, String> {
    let tx = conn.transaction().map_err(|e| format!("clear logs tx: {e}"))?;
    let deleted = match scope {
        "probe" => tx.execute("DELETE FROM audit_logs WHERE action = 'probe'", []),
        "operations" => tx.execute("DELETE FROM audit_logs WHERE action != 'probe'", []),
        "all" => tx.execute("DELETE FROM audit_logs", []),
        other => return Err(format!("Unknown log clear scope: {other}")),
    }
    .map_err(|e| format!("clear logs: {e}"))?;
    // 仅在数据库事务提交成功后再覆盖本地 JSONL 文件，避免事务回滚导致双端不一致
    tx.commit().map_err(|e| format!("commit clear logs: {e}"))?;
    if let Some(lp) = log_path {
        if scope == "all" {
            write_all_entries(lp, &[])?;
        } else {
            let existing = read_entries(lp)?;
            let kept: Vec<AuditLogEntry> = existing
                .into_iter()
                .filter(|e| match scope {
                    "probe" => e.action != "probe",
                    "operations" => e.action == "probe",
                    _ => true,
                })
                .collect();
            write_all_entries(lp, &kept)?;
        }
    }
    Ok(deleted)
}
