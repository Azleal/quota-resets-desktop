use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tauri::{AppHandle, Emitter};
use tokio::time::{Instant, MissedTickBehavior};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

use crate::db::AuditLogRecord;
use crate::engine::DesktopEngine;
use crate::models::{ProviderId, PulseProviderState};
use crate::notify::{dispatch_notification_with_category, NotificationCategory};
use crate::pulse::{is_forbidden_hostname, is_forbidden_ip, PULSE_RESET_FRESH_WINDOW_SECS};

/// 匿名只读全局 Reset 实时推送通道（CF Durable Object WebSocket Hibernation）。
pub use crate::constants::BUILTIN_PULSE_STREAM_URL;
pub const STREAM_RECONNECT_BACKOFF_SECS: [u64; 5] = [5, 15, 45, 120, 300];
pub const STREAM_PING_INTERVAL_SECS: u64 = 55;
const STREAM_IDLE_TIMEOUT_SECS: u64 = 130;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulseStreamResetEvent {
    #[serde(rename = "type")]
    pub kind: String,
    pub provider_id: String,
    pub reset_id: String,
    pub announced_at: String,
    #[serde(default)]
    pub reset_type: Option<String>,
}

pub fn compute_reconnect_delay_secs(attempt: usize, seed: u64) -> u64 {
    let base = STREAM_RECONNECT_BACKOFF_SECS
        [attempt.min(STREAM_RECONNECT_BACKOFF_SECS.len() - 1)];
    let jitter = seed % 6; // +0..=5s 随机抖动，防止断线重连风暴
    base + jitter
}

fn next_jitter_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

pub fn validate_stream_url_with_opts(raw: &str, allow_loopback: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "Invalid stream URL.".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Stream URLs cannot contain embedded credentials.".to_string());
    }
    let raw_host = parsed.host_str().unwrap_or_default();
    if raw_host.is_empty() || raw_host.ends_with('.') {
        return Err("Invalid stream hostname.".to_string());
    }
    let host = raw_host.to_ascii_lowercase();
    let is_loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]");
    if allow_loopback && is_loopback && matches!(parsed.scheme(), "ws" | "wss") {
        return Ok(parsed.to_string());
    }
    if parsed.scheme() != "wss" {
        return Err("Remote pulse stream must use wss://.".to_string());
    }
    if is_forbidden_hostname(&host) {
        return Err("Local/internal hostnames are blocked for pulse stream.".to_string());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err("Private/loopback IP addresses are blocked for pulse stream.".to_string());
        }
    }
    Ok(parsed.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopReleaseEvent {
    pub tag: String,
    pub published_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PulseStreamEvent {
    Reset(PulseStreamResetEvent),
    DesktopRelease(DesktopReleaseEvent),
}

pub fn compute_release_check_jitter_secs(seed: u64) -> u64 {
    seed % 31 // 0..=30s 随机抖动，防止发版瞬间惊群请求 GitHub latest.json
}

fn is_valid_release_tag(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.len() < 6 || trimmed.len() > 32 {
        return false;
    }
    let Some(rest) = trimmed.strip_prefix('v') else {
        return false;
    };
    let core = rest.split('-').next().unwrap_or("");
    let mut parts = core.split('.');
    let valid_core = matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(a), Some(b), Some(c), None)
            if !a.is_empty()
                && !b.is_empty()
                && !c.is_empty()
                && a.chars().all(|ch| ch.is_ascii_digit())
                && b.chars().all(|ch| ch.is_ascii_digit())
                && c.chars().all(|ch| ch.is_ascii_digit())
    );
    if !valid_core {
        return false;
    }
    if let Some((_, pre)) = rest.split_once('-') {
        return !pre.is_empty()
            && pre
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-');
    }
    true
}

pub fn parse_pulse_stream_event(raw: &str) -> Option<PulseStreamEvent> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "pong" || trimmed.len() > 8192 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let kind = value.get("type")?.as_str()?;
    match kind {
        "reset" => {
            let ev: PulseStreamResetEvent = serde_json::from_value(value).ok()?;
            let _ = ProviderId::from_str_id(&ev.provider_id)?;
            let rid = ev.reset_id.trim();
            if rid.is_empty() || rid.len() > 160 {
                return None;
            }
            let _ = DateTime::parse_from_rfc3339(ev.announced_at.trim()).ok()?;
            Some(PulseStreamEvent::Reset(ev))
        }
        "desktop_release" => {
            let tag = value.get("tag")?.as_str()?.trim();
            let published_at = value.get("publishedAt")?.as_str()?.trim();
            if !is_valid_release_tag(tag) {
                return None;
            }
            let _ = DateTime::parse_from_rfc3339(published_at).ok()?;
            Some(PulseStreamEvent::DesktopRelease(DesktopReleaseEvent {
                tag: tag.to_string(),
                published_at: published_at.to_string(),
            }))
        }
        _ => None,
    }
}

pub fn parse_pulse_stream_message(raw: &str) -> Option<PulseStreamResetEvent> {
    match parse_pulse_stream_event(raw) {
        Some(PulseStreamEvent::Reset(ev)) => Some(ev),
        _ => None,
    }
}

impl DesktopEngine {
    /// 处理通过匿名只读 WebSocket 推送到达的单条 Reset 信号：严格校验新鲜度与去重后立即核验开窗。
    pub async fn apply_stream_reset_event(
        &self,
        app: Option<&AppHandle>,
        ev: &PulseStreamResetEvent,
        now: DateTime<Utc>,
    ) -> Result<bool, String> {
        let Some(pid) = ProviderId::from_str_id(&ev.provider_id) else {
            return Ok(false);
        };
        let Ok(announced_dt) = DateTime::parse_from_rfc3339(ev.announced_at.trim()) else {
            return Ok(false);
        };
        let announced_utc = announced_dt.with_timezone(&Utc);
        if (now - announced_utc).num_seconds() > PULSE_RESET_FRESH_WINDOW_SECS
            || (announced_utc - now).num_seconds() > 600
        {
            return Ok(false);
        }

        let mut pulses = self.db.list_pulses()?;
        let existing_idx = pulses.iter().position(|p| p.provider_id == pid.as_str());
        if let Some(idx) = existing_idx {
            let prev = &pulses[idx];
            if prev.latest_reset_id.as_deref() == Some(ev.reset_id.as_str()) {
                return Ok(false);
            }
            if let Some(prev_dt) = prev
                .latest_reset_at
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc))
            {
                if announced_utc < prev_dt {
                    return Ok(false);
                }
            }
        }

        let outage_status = existing_idx
            .map(|i| pulses[i].outage_status.clone())
            .unwrap_or_else(|| "unknown".to_string());
        let updated = PulseProviderState {
            provider_id: pid.as_str().to_string(),
            display_name: pid.display_name().to_string(),
            latest_reset_id: Some(ev.reset_id.clone()),
            latest_reset_at: Some(announced_utc.to_rfc3339()),
            reset_type: ev.reset_type.clone().or_else(|| Some("regular".to_string())),
            latest_event_at: Some(announced_utc.to_rfc3339()),
            latest_event_kind: Some("reset".to_string()),
            outage_status,
            detail_url: pid.detail_url(),
        };
        if let Some(idx) = existing_idx {
            pulses[idx] = updated.clone();
        } else {
            pulses.push(updated.clone());
        }
        self.db.save_pulses(&pulses)?;

        let msg = format!(
            "实时推送检测到官方最新 Reset ({})，详情请访问 {}",
            announced_utc.to_rfc3339(),
            updated.detail_url
        );
        let _ = self.db.append_log_record(&AuditLogRecord {
            account_id: None,
            provider_id: pid,
            action: "pulse_stream",
            outcome: "ok",
            message: &msg,
            ..Default::default()
        });

        if let Some(handle) = app {
            if let Ok(settings) = self.db.get_settings() {
                let h_clone = handle.clone();
                let http_clone = self.http.clone();
                let title = format!("{} 官方 Reset 实时推送", updated.display_name);
                let body = msg.clone();
                tokio::spawn(async move {
                    dispatch_notification_with_category(
                        &h_clone,
                        &http_clone,
                        &settings,
                        NotificationCategory::PulseReset,
                        &title,
                        &body,
                    )
                    .await;
                });
            }
        }

        self.enqueue_pulse_resets(&[updated], now);
        let _ = self.process_due_pulse_resets(app).await;
        if let Some(handle) = app {
            let _ = handle.emit("dashboard-updated", ());
        }
        Ok(true)
    }
}

pub async fn run_pulse_stream_once(
    engine: &DesktopEngine,
    app: Option<&AppHandle>,
    url: &str,
    allow_loopback: bool,
    sync_on_connect: bool,
) -> Result<(), String> {
    let safe_url = validate_stream_url_with_opts(url, allow_loopback)?;
    if !allow_loopback {
        let parsed = reqwest::Url::parse(&safe_url).map_err(|_| "Invalid stream URL.".to_string())?;
        let host = parsed.host_str().unwrap_or_default();
        let port = parsed.port_or_known_default().unwrap_or(443);
        let addrs = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| format!("pulse stream dns: {e}"))?;
        for addr in addrs {
            if is_forbidden_ip(addr.ip()) {
                return Err("pulse stream resolved to forbidden IP".to_string());
            }
        }
    }

    let mut ws_cfg = WebSocketConfig::default();
    ws_cfg.max_message_size = Some(16 * 1024);
    ws_cfg.max_frame_size = Some(16 * 1024);
    let (ws_stream, _) = tokio::time::timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async_with_config(&safe_url, Some(ws_cfg), false),
    )
    .await
    .map_err(|_| "pulse stream connect timeout".to_string())?
    .map_err(|e| format!("pulse stream connect: {e}"))?;

    if sync_on_connect {
        let _ = engine.sync_pulse(app).await;
    }

    let (mut write, mut read) = ws_stream.split();
    let mut ping_timer = tokio::time::interval(Duration::from_secs(STREAM_PING_INTERVAL_SECS));
    ping_timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ping_timer.tick().await;
    let mut last_activity = Instant::now();

    loop {
        tokio::select! {
            _ = ping_timer.tick() => {
                if last_activity.elapsed() > Duration::from_secs(STREAM_IDLE_TIMEOUT_SECS) {
                    return Err("pulse stream idle timeout".to_string());
                }
                if write.send(Message::Text("ping".into())).await.is_err() {
                    return Err("pulse stream ping send failed".to_string());
                }
            }
            incoming = read.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        last_activity = Instant::now();
                        if let Some(stream_ev) = parse_pulse_stream_event(&text) {
                            match stream_ev {
                                PulseStreamEvent::Reset(ev) => {
                                    let _ = engine.apply_stream_reset_event(app, &ev, Utc::now()).await;
                                }
                                PulseStreamEvent::DesktopRelease(rel) => {
                                    if let Some(handle) = app {
                                        let h_clone = handle.clone();
                                        let tag = rel.tag;
                                        let delay_secs = compute_release_check_jitter_secs(next_jitter_seed());
                                        // 仅作敲门信号：随机抖动后通知前端绕过冷却去官方 latest.json 验签检查
                                        tokio::spawn(async move {
                                            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
                                            let _ = h_clone.emit("desktop-release-available", tag);
                                        });
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Ping(_))) => {
                        last_activity = Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return Ok(());
                    }
                    Some(Err(err)) => {
                        return Err(format!("pulse stream read: {err}"));
                    }
                    _ => {}
                }
            }
        }
    }
}

pub async fn run_pulse_stream_loop(engine: Arc<DesktopEngine>, app: AppHandle) {
    let mut attempt: usize = 0;
    let mut ever_connected = false;
    loop {
        let started = Instant::now();
        let res = run_pulse_stream_once(
            &engine,
            Some(&app),
            BUILTIN_PULSE_STREAM_URL,
            false,
            ever_connected,
        )
        .await;
        if res.is_ok() {
            ever_connected = true;
        }
        if started.elapsed() >= Duration::from_secs(60) {
            ever_connected = true;
            attempt = 0;
        }
        let wait_secs = compute_reconnect_delay_secs(attempt, next_jitter_seed());
        attempt = attempt.saturating_add(1);
        tokio::time::sleep(Duration::from_secs(wait_secs)).await;
    }
}
