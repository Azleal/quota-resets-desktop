use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;

use crate::engine::DesktopEngine;
use crate::pulse::build_verified_http_client;

pub const BUILTIN_TELEMETRY_URL: &str = "https://quota-resets.com/api/v1/desktop/telemetry";
pub const KV_TELEMETRY_INSTALL_ID: &str = "anonymous_install_id_v1";
pub const KV_TELEMETRY_LAST_VERSION: &str = "telemetry_last_version_v1";
pub const KV_TELEMETRY_LAST_ACTIVE_DATE: &str = "telemetry_last_active_date_v1";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TelemetryPayload<'a> {
    event_type: &'a str,
    os: &'a str,
    arch: &'a str,
    app_version: &'a str,
    install_hash: &'a str,
}

pub fn map_os_name(os: &str) -> Option<&'static str> {
    match os {
        "macos" => Some("macos"),
        "windows" => Some("windows"),
        "linux" => Some("linux"),
        _ => None,
    }
}

pub fn map_arch_name(arch: &str) -> Option<&'static str> {
    match arch {
        "aarch64" => Some("aarch64"),
        "x86_64" => Some("x86_64"),
        "x86" => Some("x86"),
        "arm" => Some("arm"),
        _ => None,
    }
}

pub fn generate_install_id() -> String {
    let mut h1 = RandomState::new().build_hasher();
    let mut h2 = RandomState::new().build_hasher();
    let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
    let pid = std::process::id() as u64;
    h1.write_u64(nanos);
    h1.write_u64(pid);
    h2.write_u64(nanos.rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15);
    h2.write_u64(pid.wrapping_mul(0x517c_c1b7_2722_0a95));
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

pub fn plan_telemetry_events(
    has_install_id: bool,
    prev_version: Option<&str>,
    current_version: &str,
    last_active_date: Option<&str>,
    today_utc: &str,
) -> Vec<&'static str> {
    let mut events = Vec::new();
    if !has_install_id || prev_version.is_none() {
        events.push("install");
    } else if prev_version != Some(current_version) {
        events.push("upgrade");
    }
    if last_active_date != Some(today_utc) {
        events.push("active");
    }
    events
}

pub async fn report_telemetry_with_opts(
    engine: &DesktopEngine,
    endpoint_url: &str,
    current_version: &str,
    today_utc: &str,
    allow_loopback: bool,
) -> Result<usize, String> {
    let settings = engine.db.get_settings()?;
    if !settings.telemetry_enabled {
        // 用户关闭匿名统计后直接跳过，不生成安装 ID 也不发起任何网络请求
        return Ok(0);
    }

    let (Some(os), Some(arch)) = (
        map_os_name(std::env::consts::OS),
        map_arch_name(std::env::consts::ARCH),
    ) else {
        return Ok(0);
    };

    let existing_id = engine.db.get_kv(KV_TELEMETRY_INSTALL_ID)?;
    let prev_version = engine.db.get_kv(KV_TELEMETRY_LAST_VERSION)?;
    let last_active_date = engine.db.get_kv(KV_TELEMETRY_LAST_ACTIVE_DATE)?;
    let events = plan_telemetry_events(
        existing_id.is_some(),
        prev_version.as_deref(),
        current_version,
        last_active_date.as_deref(),
        today_utc,
    );
    if events.is_empty() {
        return Ok(0);
    }

    let install_id = existing_id.unwrap_or_else(generate_install_id);
    let (verified_client, safe_url) =
        build_verified_http_client(&engine.http, endpoint_url, allow_loopback).await?;

    let mut sent = 0usize;
    for event_type in events {
        let payload = TelemetryPayload {
            event_type,
            os,
            arch,
            app_version: current_version,
            install_hash: &install_id,
        };
        let resp = verified_client
            .post(&safe_url)
            .timeout(Duration::from_secs(8))
            .header("User-Agent", "quota-resets-desktop/0.1")
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("telemetry send: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("telemetry HTTP {}", resp.status()));
        }

        // 仅在服务端 2xx 接收后持久化标记，保证失败可在后续周期重试且不重复计 install
        engine.db.set_kv(KV_TELEMETRY_INSTALL_ID, &install_id)?;
        if event_type == "install" || event_type == "upgrade" {
            engine.db.set_kv(KV_TELEMETRY_LAST_VERSION, current_version)?;
        } else if event_type == "active" {
            engine.db.set_kv(KV_TELEMETRY_LAST_ACTIVE_DATE, today_utc)?;
        }
        sent += 1;
    }

    Ok(sent)
}

pub async fn run_telemetry_loop(engine: Arc<DesktopEngine>, current_version: &'static str) {
    tokio::time::sleep(Duration::from_secs(3)).await;
    loop {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let _ = report_telemetry_with_opts(
            &engine,
            BUILTIN_TELEMETRY_URL,
            current_version,
            &today,
            false,
        )
        .await;
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}
