use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

use crate::constants::{
    ALLOWED_EXTERNAL_URL_ERR, GITHUB_HOST, GITHUB_ISSUES_PATH, GITHUB_RELEASES_PATH, WEBSITE_HOST,
    WEBSITE_WWW_HOST,
};
use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::{
    AccountProfile, AppSettings, DashboardSnapshot, ProviderId, StrategyTemplate,
    StrategyTemplateRecord, TriggerMode,
};
use crate::notify::send_webhook;
use crate::providers::isolation::{
    cleanup_internal_account_dirs, ensure_account_isolation_paths, resolve_account_sandbox_dir,
    validate_profile_dir,
};
use crate::providers::ProbeOutcome;
use crate::pty_auth::{AuthPtyManager, AuthSessionInfo};
use crate::pulse::validate_feed_url;
use crate::tray::refresh_tray_menu;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeActionResponse {
    pub dashboard: DashboardSnapshot,
    pub summary: String,
    pub auth_required: bool,
}

fn is_allowed_external_url(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if host == WEBSITE_HOST || host == WEBSITE_WWW_HOST {
        return true;
    }
    if host == GITHUB_HOST {
        let path = url.path();
        return path == GITHUB_RELEASES_PATH
            || path
                .strip_prefix(GITHUB_RELEASES_PATH)
                .is_some_and(|rest| rest.starts_with('/'))
            || path == GITHUB_ISSUES_PATH
            || path
                .strip_prefix(GITHUB_ISSUES_PATH)
                .is_some_and(|rest| rest.starts_with('/'));
    }
    false
}

#[tauri::command]
pub fn get_dashboard(engine: State<'_, Arc<DesktopEngine>>) -> Result<DashboardSnapshot, String> {
    engine.build_dashboard_snapshot()
}

const ALIAS_MAX_CHARS: usize = 24;

#[tauri::command]
pub async fn upsert_account(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    mut account: AccountProfile,
) -> Result<DashboardSnapshot, String> {
    if account.id.trim().is_empty() || account.alias.trim().is_empty() {
        return Err("Account id and alias are required.".to_string());
    }
    if account.alias.trim().chars().count() > ALIAS_MAX_CHARS {
        return Err(format!("账号备注名称不能超过 {ALIAS_MAX_CHARS} 个字符"));
    }
    let _guard = engine.lock_account(&account.id).await;
    let _ = validate_profile_dir(&account.isolation_dir)?;
    if let Some(ws) = account.workspace_dir.as_deref() {
        let _ = validate_profile_dir(ws)?;
    }
    let existing = engine
        .db
        .list_accounts()?
        .into_iter()
        .find(|a| a.id == account.id);
    let app_data_root = engine.sandbox_root.parent().unwrap_or(&engine.sandbox_root);
    let (resolved_iso, resolved_ws) = ensure_account_isolation_paths(
        app_data_root,
        &engine.sandbox_root,
        account.provider_id,
        existing.as_ref().map(|a| a.isolation_dir.as_str()),
        existing.as_ref().and_then(|a| a.workspace_dir.as_deref()),
        &account.isolation_dir,
        account.workspace_dir.as_deref(),
    )?;
    let env_changed = existing.as_ref().is_some_and(|prev| {
        prev.provider_id != account.provider_id
            || crate::providers::isolation::normalize_isolation_cmp(&prev.isolation_dir)
                != crate::providers::isolation::normalize_isolation_cmp(&resolved_iso)
    });
    if env_changed {
        let mgr = Arc::clone(&pty_mgr);
        let id_clone = account.id.clone();
        let _ = tokio::task::spawn_blocking(move || mgr.close_session(&id_clone)).await;
        engine.reset_auth_failure_streak(&account.id);
        account.account_email = None;
        account.plan_tier = None;
    }
    account.isolation_dir = resolved_iso;
    account.workspace_dir = resolved_ws;
    account.prompt_text = crate::providers::sanitized_prompt(&account.prompt_text);
    let was_paused = account.trigger_mode == TriggerMode::Paused;
    if account.provider_id == ProviderId::Grok {
        account.template_id = Some("preset:notify_only".to_string());
        account.trigger_mode = if was_paused {
            TriggerMode::Paused
        } else {
            TriggerMode::Manual
        };
        account.template = StrategyTemplate::NotifyOnly;
    } else if let Some(tid) = account.template_id.clone() {
        let tpl = engine
            .db
            .get_template_by_id(&tid)?
            .ok_or_else(|| format!("Strategy template '{tid}' not found"))?;
        account.trigger_mode = if was_paused {
            TriggerMode::Paused
        } else {
            tpl.trigger_mode
        };
        account.template = tpl.base_template;
        account.active_start_hhmm = tpl.active_start_hhmm;
        account.active_end_hhmm = tpl.active_end_hhmm;
        account.weekdays_only = tpl.weekdays_only;
        account.scheduled_times = tpl.scheduled_times;
        account.prompt_text = tpl.prompt_text;
    }
    account.account_email = account
        .account_email
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    account.plan_tier = account
        .plan_tier
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // 禁止通过 IPC 传入或篡改服务端下发的模型组定义与模型参数
    account.quota_groups.clear();
    let saved_id = account.id.clone();
    engine.db.upsert_account(&account)?;
    engine.notify_reset_schedule_changed();
    refresh_tray_menu(&app, &engine);

    // 若账号未处于暂停态，保存后立即后台探测一次真实 /usage，并在就绪时当场触发开窗
    if account.trigger_mode != TriggerMode::Paused {
        let bg_engine = Arc::clone(&engine);
        let bg_app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = bg_engine
                .probe_and_maybe_warmup(Some(&bg_app), &saved_id)
                .await;
            refresh_tray_menu(&bg_app, &bg_engine);
        });
    }

    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn delete_account(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
) -> Result<DashboardSnapshot, String> {
    {
        let _guard = engine.lock_account(&account_id).await;
        let existing = engine
            .db
            .list_accounts()?
            .into_iter()
            .find(|a| a.id == account_id);
        let mgr = Arc::clone(&pty_mgr);
        let id_clone = account_id.clone();
        let _ = tokio::task::spawn_blocking(move || mgr.close_session(&id_clone)).await;
        engine.db.delete_account(&account_id)?;
        if let Some(acc) = existing {
            let app_data_root = engine.sandbox_root.parent().unwrap_or(&engine.sandbox_root);
            cleanup_internal_account_dirs(
                app_data_root,
                &engine.sandbox_root,
                &acc.isolation_dir,
                acc.workspace_dir.as_deref(),
            );
        }
    }
    engine.remove_account_runtime_state(&account_id);
    engine.notify_reset_schedule_changed();
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn reset_circuit_breaker(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
) -> Result<DashboardSnapshot, String> {
    let _guard = engine.lock_account(&account_id).await;
    let existing = engine
        .db
        .list_accounts()?
        .into_iter()
        .find(|a| a.id == account_id);
    if !engine.db.reset_circuit_breaker(&account_id)? {
        return Err("Account not found".to_string());
    }
    engine.reset_auth_failure_streak(&account_id);
    if let Some(acc) = existing {
        let _ = engine.db.append_log_record(&AuditLogRecord {
            account_id: Some(&acc.id),
            provider_id: acc.provider_id,
            action: "reset_breaker",
            outcome: "ok",
            message: "手动解除限流熔断状态",
            ..Default::default()
        });
    }
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn trigger_account_now(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
) -> Result<ProbeActionResponse, String> {
    let (msg, probe_outcome) = engine
        .trigger_manual_warmup(Some(&app), &account_id)
        .await?;
    let (summary, auth_required) = match &probe_outcome {
        Some(ProbeOutcome::UsageSnapshot { summary, .. }) => (format!("{msg} · {summary}"), false),
        Some(ProbeOutcome::AuthRequired(warn)) => (format!("{msg} · {warn}"), true),
        _ => (msg, false),
    };
    refresh_tray_menu(&app, &engine);
    let dashboard = engine.build_dashboard_snapshot()?;
    Ok(ProbeActionResponse {
        dashboard,
        summary,
        auth_required,
    })
}

#[tauri::command]
pub async fn probe_account_usage(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
) -> Result<ProbeActionResponse, String> {
    let outcome = engine
        .probe_and_maybe_warmup(Some(&app), &account_id)
        .await?;
    let (summary, auth_required) = match &outcome {
        ProbeOutcome::UsageSnapshot { summary, .. } => (summary.clone(), false),
        ProbeOutcome::AuthRequired(msg) => (msg.clone(), true),
        ProbeOutcome::RateLimited(msg) => (msg.clone(), false),
        ProbeOutcome::Failed(msg) => (msg.clone(), false),
        ProbeOutcome::Unsupported => ("该服务商暂不支持 CLI 余量探针".to_string(), false),
    };
    refresh_tray_menu(&app, &engine);
    let dashboard = engine.build_dashboard_snapshot()?;
    Ok(ProbeActionResponse {
        dashboard,
        summary,
        auth_required,
    })
}

#[tauri::command]
pub async fn start_auth_session(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
    cols: u16,
    rows: u16,
) -> Result<AuthSessionInfo, String> {
    let _guard = engine.lock_account(&account_id).await;
    let accounts = engine.db.list_accounts()?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "Account not found".to_string())?;
    let sandbox = resolve_account_sandbox_dir(&engine.sandbox_root, &acc)?;
    let login_msg = format!("打开官方 {} CLI 登录终端（独立隔离环境）", acc.provider_id.as_str());
    let _ = engine.db.append_log_record(&AuditLogRecord {
        account_id: Some(&acc.id),
        provider_id: acc.provider_id,
        action: "auth_login",
        outcome: "ok",
        message: &login_msg,
        ..Default::default()
    });
    let _ = app.emit("dashboard-updated", ());
    let app_for_session = app.clone();
    let mgr = Arc::clone(&pty_mgr);
    tokio::task::spawn_blocking(move || mgr.start_session(app_for_session, &acc, &sandbox, cols, rows))
        .await
        .map_err(|e| format!("auth session task failed: {e}"))?
}

#[tauri::command]
pub fn write_auth_input(
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
    data: String,
) -> Result<(), String> {
    pty_mgr.write_input(&account_id, &data)
}

#[tauri::command]
pub fn resize_auth_pty(
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    pty_mgr.resize(&account_id, cols, rows)
}

#[tauri::command]
pub async fn close_auth_session(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
) -> Result<(), String> {
    let _guard = engine.lock_account(&account_id).await;
    if let Ok(Some(acc)) = engine
        .db
        .list_accounts()
        .map(|list| list.into_iter().find(|a| a.id == account_id))
    {
        let _ = engine.db.append_log_record(&AuditLogRecord {
            account_id: Some(&acc.id),
            provider_id: acc.provider_id,
            action: "auth_complete",
            outcome: "ok",
            message: "关闭 CLI 登录终端并准备校验授权会话",
            ..Default::default()
        });
        let _ = app.emit("dashboard-updated", ());
    }
    let mgr = Arc::clone(&pty_mgr);
    tokio::task::spawn_blocking(move || mgr.close_session(&account_id))
        .await
        .map_err(|e| format!("close auth session failed: {e}"))?
}

#[tauri::command]
pub fn set_global_mode(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    mode: TriggerMode,
) -> Result<DashboardSnapshot, String> {
    engine.db.set_global_mode_atomic(mode)?;
    engine.notify_reset_schedule_changed();
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    mut settings: AppSettings,
) -> Result<DashboardSnapshot, String> {
    if !settings.webhook_url.trim().is_empty() {
        settings.webhook_url = validate_feed_url(&settings.webhook_url)?;
    }
    if settings.quiet_hours_enabled
        && (crate::scheduler::parse_hhmm(&settings.quiet_hours_start).is_none()
            || crate::scheduler::parse_hhmm(&settings.quiet_hours_end).is_none())
    {
        return Err("免打扰时段格式无效，请使用 00:00–23:59 (HH:MM)".to_string());
    }
    settings.probe_interval_seconds = settings.probe_interval_seconds.clamp(30, 3600);
    engine.db.save_settings(&settings)?;
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn test_webhook(
    engine: State<'_, Arc<DesktopEngine>>,
    webhook_url: String,
) -> Result<String, String> {
    send_webhook(
        &engine.http,
        &webhook_url,
        "Quota Resets 测试通知",
        "Webhook 通道工作正常，本地消息送达验证成功。",
    )
    .await?;
    Ok("测试通知已发送成功".to_string())
}

#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| "Invalid URL".to_string())?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || !is_allowed_external_url(&parsed)
    {
        return Err(ALLOWED_EXTERNAL_URL_ERR.to_string());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| format!("open browser: {e}"))
}

#[tauri::command]
pub fn clear_audit_logs(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    scope: Option<String>,
) -> Result<DashboardSnapshot, String> {
    let target_scope = scope.as_deref().unwrap_or("all");
    engine.db.clear_audit_logs(target_scope)?;
    let _ = app.emit("dashboard-updated", ());
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn upsert_strategy_template(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    template: StrategyTemplateRecord,
    sync_accounts: Option<bool>,
) -> Result<DashboardSnapshot, String> {
    engine
        .db
        .upsert_template(&template, sync_accounts.unwrap_or(true))?;
    refresh_tray_menu(&app, &engine);
    let _ = app.emit("dashboard-updated", ());
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn delete_strategy_template(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    template_id: String,
) -> Result<DashboardSnapshot, String> {
    engine.db.delete_template(&template_id)?;
    refresh_tray_menu(&app, &engine);
    let _ = app.emit("dashboard-updated", ());
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn reset_builtin_strategy_template(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    template_id: String,
    sync_accounts: Option<bool>,
) -> Result<DashboardSnapshot, String> {
    engine
        .db
        .reset_builtin_template(&template_id, sync_accounts.unwrap_or(true))?;
    refresh_tray_menu(&app, &engine);
    let _ = app.emit("dashboard-updated", ());
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn reorder_accounts(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_ids: Vec<String>,
) -> Result<DashboardSnapshot, String> {
    engine.db.reorder_accounts(&account_ids)?;
    refresh_tray_menu(&app, &engine);
    let _ = app.emit("dashboard-updated", ());
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn set_accounts_paused(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_ids: Vec<String>,
    paused: bool,
) -> Result<DashboardSnapshot, String> {
    if account_ids.is_empty() {
        return Err("请至少选择一个账号".to_string());
    }
    engine.db.set_accounts_paused(&account_ids, paused)?;
    engine.notify_reset_schedule_changed();
    refresh_tray_menu(&app, &engine);
    let _ = app.emit("dashboard-updated", ());
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn open_audit_log_dir(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
) -> Result<(), String> {
    let Some(log_path) = engine.db.log_file_path() else {
        return Err("日志文件路径尚未就绪".to_string());
    };
    let dir = log_path
        .parent()
        .ok_or_else(|| "无法解析日志目录".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("创建日志目录失败: {e}"))?;
    app.opener()
        .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| format!("打开日志目录失败: {e}"))
}

#[tauri::command]
pub async fn run_environment_doctor(
    engine: State<'_, Arc<DesktopEngine>>,
) -> Result<Vec<crate::doctor::DoctorCheckItem>, String> {
    Ok(crate::doctor::run_environment_doctor(&engine).await)
}

#[tauri::command]
pub fn get_autostart_enabled(app: AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch()
        .is_enabled()
        .map_err(|e| format!("读取开机启动状态失败: {e}"))
}

#[tauri::command]
pub fn set_autostart_enabled(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let mgr = app.autolaunch();
    if enabled {
        mgr.enable().map_err(|e| format!("开启开机启动失败: {e}"))?;
    } else {
        mgr.disable().map_err(|e| format!("关闭开机启动失败: {e}"))?;
    }
    mgr.is_enabled()
        .map_err(|e| format!("校验开机启动状态失败: {e}"))
}
