use std::sync::Arc;

use chrono::{Duration, Utc};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::engine::DesktopEngine;
use crate::models::{AccountProfile, AppSettings, DashboardSnapshot, TriggerMode};
use crate::notify::send_webhook;
use crate::providers::isolation::{ensure_empty_sandbox_dir, validate_profile_dir};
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

fn is_allowed_external_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "quota-resets.com" | "www.quota-resets.com"
    )
}

#[tauri::command]
pub fn get_dashboard(engine: State<'_, Arc<DesktopEngine>>) -> Result<DashboardSnapshot, String> {
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn upsert_account(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    mut account: AccountProfile,
) -> Result<DashboardSnapshot, String> {
    if account.id.trim().is_empty() || account.alias.trim().is_empty() {
        return Err("Account id and alias are required.".to_string());
    }
    let _ = validate_profile_dir(&account.isolation_dir)?;
    if let Some(ws) = account.workspace_dir.as_deref() {
        let _ = validate_profile_dir(ws)?;
    }
    account.prompt_text = crate::providers::sanitized_prompt(&account.prompt_text);
    engine.db.upsert_account(&account)?;
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn delete_account(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
) -> Result<DashboardSnapshot, String> {
    let mgr = Arc::clone(&pty_mgr);
    let id_clone = account_id.clone();
    let _ = tokio::task::spawn_blocking(move || mgr.close_session(&id_clone)).await;
    engine.db.clear_locks_for_account(&account_id)?;
    engine.db.delete_account(&account_id)?;
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn reset_circuit_breaker(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
) -> Result<DashboardSnapshot, String> {
    if !engine.db.reset_circuit_breaker(&account_id)? {
        return Err("Account not found".to_string());
    }
    engine.db.clear_locks_for_account(&account_id)?;
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn calibrate_account_window(
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
    window_started_at: Option<String>,
    next_reset_at: Option<String>,
    exhausted: bool,
) -> Result<DashboardSnapshot, String> {
    let started = window_started_at.filter(|s| !s.trim().is_empty());
    let mut next_at = next_reset_at.filter(|s| !s.trim().is_empty());
    let accounts = engine.db.list_accounts()?;
    let target = accounts
        .iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "Account not found".to_string())?;

    if next_at.is_none() && started.is_some() && target.window_duration_minutes > 0 {
        if let Some(start_dt) = crate::scheduler::parse_rfc3339_utc(started.as_deref()) {
            next_at = Some(
                (start_dt + Duration::minutes(i64::from(target.window_duration_minutes)))
                    .to_rfc3339(),
            );
        }
    }
    if !engine.db.calibrate_window(
        &account_id,
        started.as_deref(),
        next_at.as_deref(),
        exhausted,
    )? {
        return Err("Account not found".to_string());
    }
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn trigger_account_now(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
) -> Result<String, String> {
    let accounts = engine.db.list_accounts()?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "Account not found".to_string())?;
    let settings = engine.db.get_settings()?;
    let manual_key = format!("{}:manual:{}", acc.id, Utc::now().timestamp_millis());
    let msg = engine
        .execute_warmup(Some(&app), &acc, &manual_key, "manual_trigger", settings.dry_run)
        .await?;
    refresh_tray_menu(&app, &engine);
    Ok(msg)
}

#[tauri::command]
pub async fn probe_account_usage(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    account_id: String,
) -> Result<ProbeActionResponse, String> {
    let accounts = engine.db.list_accounts()?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "Account not found".to_string())?;
    let outcome = engine.probe_account(Some(&app), &acc).await?;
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
    let accounts = engine.db.list_accounts()?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "Account not found".to_string())?;
    let sandbox = ensure_empty_sandbox_dir(&engine.sandbox_root, &acc.id)?;
    let mgr = Arc::clone(&pty_mgr);
    tokio::task::spawn_blocking(move || mgr.start_session(app, &acc, &sandbox, cols, rows))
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
    pty_mgr: State<'_, Arc<AuthPtyManager>>,
    account_id: String,
) -> Result<(), String> {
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
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
    mut settings: AppSettings,
) -> Result<DashboardSnapshot, String> {
    settings.pulse_url = validate_feed_url(&settings.pulse_url)?;
    settings.rss_url = validate_feed_url(&settings.rss_url)?;
    if !settings.webhook_url.trim().is_empty() {
        settings.webhook_url = validate_feed_url(&settings.webhook_url)?;
    }
    settings.poll_interval_seconds = settings.poll_interval_seconds.clamp(60, 3600);
    settings.probe_interval_seconds = settings.probe_interval_seconds.clamp(30, 3600);
    engine.db.save_settings(&settings)?;
    refresh_tray_menu(&app, &engine);
    engine.build_dashboard_snapshot()
}

#[tauri::command]
pub async fn sync_pulse_now(
    app: AppHandle,
    engine: State<'_, Arc<DesktopEngine>>,
) -> Result<DashboardSnapshot, String> {
    engine.sync_pulse(Some(&app)).await?;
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
        "Quota Resets Desktop 测试通知",
        "Webhook 通道工作正常，本地消息送达验证成功。",
    )
    .await?;
    Ok("测试通知已发送成功".to_string())
}

#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| "Invalid URL".to_string())?;
    let host = parsed.host_str().unwrap_or_default();
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || !is_allowed_external_host(host)
    {
        return Err("Only https://quota-resets.com URLs are permitted.".to_string());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| format!("open browser: {e}"))
}
