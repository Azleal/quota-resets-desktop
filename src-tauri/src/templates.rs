use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{StrategyTemplate, StrategyTemplateRecord, TriggerMode};
use crate::providers::sanitized_prompt;

struct BuiltinPreset {
    id: &'static str,
    name: &'static str,
    base: StrategyTemplate,
    mode: TriggerMode,
    start: &'static str,
    end: &'static str,
    weekdays: bool,
    scheduled_json: &'static str,
    sort_order: i64,
}

const BUILTIN_PRESETS: &[BuiltinPreset] = &[
    BuiltinPreset {
        id: "preset:always_rolling",
        name: "全天候滚动（推荐）",
        base: StrategyTemplate::AlwaysRolling,
        mode: TriggerMode::Auto,
        start: "00:00",
        end: "23:59",
        weekdays: false,
        scheduled_json: "[]",
        sort_order: 1,
    },
    BuiltinPreset {
        id: "preset:workday_prewarm",
        name: "工作时段预热",
        base: StrategyTemplate::WorkdayPrewarm,
        mode: TriggerMode::Auto,
        start: "07:30",
        end: "21:30",
        weekdays: true,
        scheduled_json: "[]",
        sort_order: 2,
    },
    BuiltinPreset {
        id: "preset:scheduled_times",
        name: "每日固定时刻触发",
        base: StrategyTemplate::ScheduledTimes,
        mode: TriggerMode::Scheduled,
        start: "00:00",
        end: "23:59",
        weekdays: false,
        scheduled_json: "[\"08:00\",\"13:30\"]",
        sort_order: 3,
    },
    BuiltinPreset {
        id: "preset:notify_only",
        name: "仅通知不发消息",
        base: StrategyTemplate::NotifyOnly,
        mode: TriggerMode::Manual,
        start: "00:00",
        end: "23:59",
        weekdays: false,
        scheduled_json: "[]",
        sort_order: 4,
    },
];

fn serialize_enum_str<T: serde::Serialize>(val: &T) -> Result<String, String> {
    let raw = serde_json::to_string(val).map_err(|e| e.to_string())?;
    Ok(raw.trim_matches('"').to_string())
}

fn find_builtin_preset(id: &str) -> Option<&'static BuiltinPreset> {
    BUILTIN_PRESETS.iter().find(|p| p.id == id)
}

fn preset_to_record(p: &BuiltinPreset) -> StrategyTemplateRecord {
    StrategyTemplateRecord {
        id: p.id.to_string(),
        name: p.name.to_string(),
        builtin: true,
        modified: false,
        base_template: p.base,
        trigger_mode: p.mode,
        active_start_hhmm: p.start.to_string(),
        active_end_hhmm: p.end.to_string(),
        weekdays_only: p.weekdays,
        scheduled_times: serde_json::from_str(p.scheduled_json).unwrap_or_default(),
        prompt_text: ".".to_string(),
    }
}

fn is_preset_modified(rec: &StrategyTemplateRecord) -> bool {
    if !rec.builtin {
        return false;
    }
    let Some(preset) = find_builtin_preset(&rec.id) else {
        return false;
    };
    let def = preset_to_record(preset);
    rec.name != def.name
        || rec.base_template != def.base_template
        || rec.trigger_mode != def.trigger_mode
        || rec.active_start_hhmm != def.active_start_hhmm
        || rec.active_end_hhmm != def.active_end_hhmm
        || rec.weekdays_only != def.weekdays_only
        || rec.scheduled_times != def.scheduled_times
        || rec.prompt_text != def.prompt_text
}

pub fn migrate_and_seed_templates(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS strategy_templates (
          id TEXT PRIMARY KEY,
          name TEXT NOT NULL,
          builtin INTEGER NOT NULL DEFAULT 0,
          base_template TEXT NOT NULL,
          trigger_mode TEXT NOT NULL,
          active_start_hhmm TEXT NOT NULL,
          active_end_hhmm TEXT NOT NULL,
          weekdays_only INTEGER NOT NULL DEFAULT 0,
          scheduled_times_json TEXT NOT NULL,
          prompt_text TEXT NOT NULL,
          sort_order INTEGER NOT NULL DEFAULT 100
        );
        ",
    )
    .map_err(|e| format!("create strategy_templates: {e}"))?;

    for p in BUILTIN_PRESETS {
        let base_str = serialize_enum_str(&p.base)?;
        let mode_str = serialize_enum_str(&p.mode)?;
        conn.execute(
            "INSERT OR IGNORE INTO strategy_templates (
               id, name, builtin, base_template, trigger_mode, active_start_hhmm,
               active_end_hhmm, weekdays_only, scheduled_times_json, prompt_text, sort_order
             ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, '.', ?9)",
            params![
                p.id,
                p.name,
                base_str,
                mode_str,
                p.start,
                p.end,
                if p.weekdays { 1_i64 } else { 0_i64 },
                p.scheduled_json,
                p.sort_order,
            ],
        )
        .map_err(|e| format!("seed template {}: {e}", p.id))?;
    }

    // 清理早期内置“工作时段预热”名称里写死的默认时段后缀，避免用户修改起止时间后名称仍误导展示
    let _ = conn.execute(
        "UPDATE strategy_templates
            SET name = '工作时段预热'
          WHERE id = 'preset:workday_prewarm'
            AND name IN ('工作时段预热（07:30–21:30）', '工作日早间预热（07:30–21:30）')",
        [],
    );

    let backfilled: Option<String> = conn
        .query_row(
            "SELECT v FROM kv_store WHERE k = 'account_template_id_backfilled_v1'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap_or(None);
    if backfilled.is_none() {
        let _ = conn.execute_batch(
            "
            UPDATE accounts
               SET template_id = 'preset:' || template
             WHERE template_id IS NULL
               AND template IN ('always_rolling', 'workday_prewarm', 'scheduled_times', 'notify_only');
            INSERT OR REPLACE INTO kv_store (k, v) VALUES ('account_template_id_backfilled_v1', '1');
            ",
        );
    }
    Ok(())
}

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StrategyTemplateRecord> {
    let base_raw: String = row.get(3)?;
    let mode_raw: String = row.get(4)?;
    let sched_raw: String = row.get(8)?;
    let mut rec = StrategyTemplateRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        builtin: row.get::<_, i64>(2)? != 0,
        modified: false,
        base_template: serde_json::from_str(&format!("\"{base_raw}\""))
            .unwrap_or(StrategyTemplate::AlwaysRolling),
        trigger_mode: serde_json::from_str(&format!("\"{mode_raw}\"")).unwrap_or(TriggerMode::Auto),
        active_start_hhmm: row.get(5)?,
        active_end_hhmm: row.get(6)?,
        weekdays_only: row.get::<_, i64>(7)? != 0,
        scheduled_times: serde_json::from_str(&sched_raw).unwrap_or_default(),
        prompt_text: row.get(9)?,
    };
    rec.modified = is_preset_modified(&rec);
    Ok(rec)
}

pub fn list_templates(conn: &Connection) -> Result<Vec<StrategyTemplateRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, builtin, base_template, trigger_mode, active_start_hhmm,
                    active_end_hhmm, weekdays_only, scheduled_times_json, prompt_text
             FROM strategy_templates
             ORDER BY builtin DESC, sort_order ASC, name ASC",
        )
        .map_err(|e| format!("prepare list templates: {e}"))?;
    let rows = stmt
        .query_map([], map_row)
        .map_err(|e| format!("query templates: {e}"))?;
    let mut list = Vec::new();
    for item in rows {
        list.push(item.map_err(|e| format!("read template row: {e}"))?);
    }
    Ok(list)
}

pub fn get_template_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<StrategyTemplateRecord>, String> {
    conn.query_row(
        "SELECT id, name, builtin, base_template, trigger_mode, active_start_hhmm,
                active_end_hhmm, weekdays_only, scheduled_times_json, prompt_text
         FROM strategy_templates WHERE id = ?1",
        params![id],
        map_row,
    )
    .optional()
    .map_err(|e| format!("get template: {e}"))
}

pub fn upsert_template(
    conn: &mut Connection,
    tpl: &StrategyTemplateRecord,
    sync_accounts: bool,
) -> Result<(), String> {
    let id = tpl.id.trim();
    let name = tpl.name.trim();
    if id.is_empty() || name.is_empty() {
        return Err("模板 ID 与名称不能为空".to_string());
    }
    let existing = get_template_by_id(conn, id)?;
    if existing.is_none() && (tpl.builtin || id.starts_with("preset:")) {
        return Err("不能使用内置预置 ID 新建模板".to_string());
    }
    let is_builtin = existing.as_ref().map(|e| e.builtin).unwrap_or(false);

    let base_str = serialize_enum_str(&tpl.base_template)?;
    let mode_str = serialize_enum_str(&tpl.trigger_mode)?;
    let sched_json = serde_json::to_string(&tpl.scheduled_times).map_err(|e| e.to_string())?;
    let safe_prompt = sanitized_prompt(&tpl.prompt_text);

    let tx = conn.transaction().map_err(|e| format!("template tx: {e}"))?;
    tx.execute(
        "INSERT INTO strategy_templates (
           id, name, builtin, base_template, trigger_mode, active_start_hhmm,
           active_end_hhmm, weekdays_only, scheduled_times_json, prompt_text, sort_order
         ) VALUES (?1, ?2, ?10, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 100)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           base_template = excluded.base_template,
           trigger_mode = excluded.trigger_mode,
           active_start_hhmm = excluded.active_start_hhmm,
           active_end_hhmm = excluded.active_end_hhmm,
           weekdays_only = excluded.weekdays_only,
           scheduled_times_json = excluded.scheduled_times_json,
           prompt_text = excluded.prompt_text",
        params![
            id,
            name,
            base_str,
            mode_str,
            tpl.active_start_hhmm,
            tpl.active_end_hhmm,
            if tpl.weekdays_only { 1_i64 } else { 0_i64 },
            sched_json,
            safe_prompt,
            if is_builtin { 1_i64 } else { 0_i64 },
        ],
    )
    .map_err(|e| format!("save template: {e}"))?;

    if sync_accounts {
        tx.execute(
            "UPDATE accounts SET
               trigger_mode = CASE WHEN trigger_mode = 'paused' THEN 'paused' ELSE ?2 END,
               template = ?3,
               active_start_hhmm = ?4,
               active_end_hhmm = ?5,
               weekdays_only = ?6,
               scheduled_times_json = ?7,
               prompt_text = ?8
             WHERE template_id = ?1 AND provider_id != 'grok'",
            params![
                id,
                mode_str,
                base_str,
                tpl.active_start_hhmm,
                tpl.active_end_hhmm,
                if tpl.weekdays_only { 1_i64 } else { 0_i64 },
                sched_json,
                safe_prompt,
            ],
        )
        .map_err(|e| format!("sync accounts from template: {e}"))?;
    }

    tx.commit().map_err(|e| format!("commit template: {e}"))?;
    Ok(())
}

pub fn reset_builtin_template(
    conn: &mut Connection,
    id: &str,
    sync_accounts: bool,
) -> Result<(), String> {
    let Some(preset) = find_builtin_preset(id.trim()) else {
        return Err("未找到对应的内置策略模板".to_string());
    };
    let def = preset_to_record(preset);
    upsert_template(conn, &def, sync_accounts)
}

pub fn delete_custom_template(conn: &Connection, id: &str) -> Result<(), String> {
    let Some(existing) = get_template_by_id(conn, id)? else {
        return Err("未找到指定策略模板".to_string());
    };
    if existing.builtin || id.starts_with("preset:") {
        return Err("内置模板不可删除".to_string());
    }
    let bound_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM accounts WHERE template_id = ?1",
            params![id],
            |row| row.get(0),
        )
        .map_err(|e| format!("count bound accounts: {e}"))?;
    if bound_count > 0 {
        return Err(format!(
            "仍有 {bound_count} 个账号正在使用「{}」，请先切换这些账号的模板后再删除",
            existing.name
        ));
    }
    conn.execute("DELETE FROM strategy_templates WHERE id = ?1", params![id])
        .map_err(|e| format!("delete template: {e}"))?;
    Ok(())
}
