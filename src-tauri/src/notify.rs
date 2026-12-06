use serde_json::json;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::models::AppSettings;
use crate::pulse::validate_feed_url_with_opts;

pub async fn dispatch_notification(
    app: &AppHandle,
    client: &reqwest::Client,
    settings: &AppSettings,
    title: &str,
    body: &str,
) {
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
    let safe_url = validate_feed_url_with_opts(raw_url, allow_loopback)?;
    let payload = json!({
        "title": title,
        "body": body,
        "text": format!("{title}: {body}"),
        "content": format!("**{title}**\n{body}"),
        "msg_type": "text"
    });
    let resp = client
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
