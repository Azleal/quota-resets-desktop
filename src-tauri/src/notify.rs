use chrono::{Local, NaiveTime};
use serde_json::json;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::models::AppSettings;
use crate::pulse::build_verified_http_client;
use crate::scheduler::parse_hhmm;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationCategory {
    Critical,
    PulseReset,
    Warmup,
}

/// 判断指定本地时刻是否落在免打扰时段 `[start, end)` 内（支持跨午夜，如 `23:00 -> 08:00`）。
pub fn is_in_quiet_hours(start_raw: &str, end_raw: &str, now_time: NaiveTime) -> bool {
    let (Some(start), Some(end)) = (parse_hhmm(start_raw), parse_hhmm(end_raw)) else {
        return false;
    };
    if start == end {
        return false;
    }
    if start < end {
        now_time >= start && now_time < end
    } else {
        now_time >= start || now_time < end
    }
}

/// 按事件分级与免打扰时段决策是否发出通知；高危告警（熔断/需重新授权）不受免打扰拦截。
pub fn should_dispatch_notification(
    settings: &AppSettings,
    category: NotificationCategory,
    now_time: NaiveTime,
) -> bool {
    let category_enabled = match category {
        NotificationCategory::Critical => settings.notify_on_critical,
        NotificationCategory::PulseReset => settings.notify_on_pulse_reset,
        NotificationCategory::Warmup => settings.notify_on_warmup,
    };
    if !category_enabled {
        return false;
    }
    if settings.quiet_hours_enabled
        && category != NotificationCategory::Critical
        && is_in_quiet_hours(&settings.quiet_hours_start, &settings.quiet_hours_end, now_time)
    {
        return false;
    }
    true
}

pub async fn dispatch_notification(
    app: &AppHandle,
    client: &reqwest::Client,
    settings: &AppSettings,
    title: &str,
    body: &str,
) {
    dispatch_notification_with_category(
        app,
        client,
        settings,
        NotificationCategory::Critical,
        title,
        body,
    )
    .await;
}

pub async fn dispatch_notification_with_category(
    app: &AppHandle,
    client: &reqwest::Client,
    settings: &AppSettings,
    category: NotificationCategory,
    title: &str,
    body: &str,
) {
    if !should_dispatch_notification(settings, category, Local::now().time()) {
        return;
    }
    if settings.os_notifications {
        let _ = app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
    }

    let webhook = settings.webhook_url.trim();
    if !webhook.is_empty() {
        let _ = send_webhook(client, webhook, title, body).await;
    }
}

pub async fn send_webhook(
    client: &reqwest::Client,
    raw_url: &str,
    title: &str,
    body: &str,
) -> Result<(), String> {
    send_webhook_with_opts(client, raw_url, title, body, false).await
}

pub async fn send_webhook_with_opts(
    client: &reqwest::Client,
    raw_url: &str,
    title: &str,
    body: &str,
    allow_loopback: bool,
) -> Result<(), String> {
    let (verified_client, safe_url) =
        build_verified_http_client(client, raw_url, allow_loopback).await?;
    let payload = json!({
        "title": title,
        "body": body,
        "text": format!("{title}: {body}"),
        "content": format!("**{title}**\n{body}"),
        "msg_type": "text"
    });
    let resp = verified_client
        .post(&safe_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("webhook send: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("webhook HTTP {}", resp.status()));
    }
    Ok(())
}
