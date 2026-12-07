use std::net::IpAddr;

use reqwest::header::{ETAG, IF_NONE_MATCH};
use reqwest::StatusCode;

use crate::models::{ProviderId, PulseProviderState, PulseResponsePayload};

/// 内置低频官网兜底同步地址（仅当本地 CLI `/usage` 未能覆盖或需要感知厂商级公告时每 15 分钟兜底拉取一次）。
pub const BUILTIN_PULSE_URL: &str = "https://quota-resets.com/api/v1/pulse.json";
pub const BUILTIN_PULSE_FALLBACK_INTERVAL_SECS: u64 = 900;

#[derive(Debug, Clone)]
pub enum PulseSyncOutcome {
    NotModified { etag: Option<String> },
    Updated { providers: Vec<PulseProviderState>, etag: Option<String> },
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_forbidden_ip(IpAddr::V4(mapped_v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

pub fn validate_feed_url_with_opts(raw: &str, allow_loopback: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "Invalid URL format.".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URLs cannot contain embedded credentials.".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if host.is_empty() {
        return Err("URL must contain a valid hostname.".to_string());
    }

    let is_loopback_host = host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host == "[::1]";

    if allow_loopback && is_loopback_host && (parsed.scheme() == "http" || parsed.scheme() == "https") {
        return Ok(parsed.to_string());
    }

    if parsed.scheme() != "https" {
        return Err("Remote URLs must use https://.".to_string());
    }
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".internal") {
        return Err("Local/internal hostnames are blocked.".to_string());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err("Private/loopback IP addresses are blocked.".to_string());
        }
    }
    Ok(parsed.to_string())
}

pub fn validate_feed_url(raw: &str) -> Result<String, String> {
    validate_feed_url_with_opts(raw, false)
}

pub fn sanitize_detail_url(raw: &str, provider_id: ProviderId) -> String {
    if let Ok(parsed) = reqwest::Url::parse(raw.trim()) {
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        if parsed.scheme() == "https"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.port().is_none()
            && host == "quota-resets.com"
            && parsed.path().starts_with("/providers/")
        {
            return parsed.to_string();
        }
    }
    provider_id.detail_url()
}

pub async fn fetch_pulse_json(
    client: &reqwest::Client,
    url: &str,
    previous_etag: Option<&str>,
) -> Result<PulseSyncOutcome, String> {
    fetch_pulse_json_with_opts(client, url, previous_etag, false).await
}

pub async fn fetch_pulse_json_with_opts(
    client: &reqwest::Client,
    url: &str,
    previous_etag: Option<&str>,
    allow_loopback: bool,
) -> Result<PulseSyncOutcome, String> {
    let safe_url = validate_feed_url_with_opts(url, allow_loopback)?;
    let mut req = client
        .get(&safe_url)
        .header("Accept", "application/json")
        .header("User-Agent", "quota-resets-desktop/0.1");
    if let Some(etag) = previous_etag.filter(|s| !s.trim().is_empty()) {
        req = req.header(IF_NONE_MATCH, etag);
    }

    let resp = req.send().await.map_err(|e| format!("pulse fetch: {e}"))?;
    let next_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|h| h.to_str().ok())
        .map(ToString::to_string)
        .or_else(|| previous_etag.map(ToString::to_string));

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(PulseSyncOutcome::NotModified { etag: next_etag });
    }
    if !resp.status().is_success() {
        return Err(format!("pulse HTTP {}", resp.status()));
    }

    let bytes = resp.bytes().await.map_err(|e| format!("pulse read: {e}"))?;
    if bytes.len() > 256 * 1024 {
        return Err("pulse payload exceeded 256KB limit".to_string());
    }
    let parsed: PulseResponsePayload =
        serde_json::from_slice(&bytes).map_err(|e| format!("pulse json parse: {e}"))?;
    if parsed.schema_version != 1 {
        return Err(format!("unsupported pulse schema_version {}", parsed.schema_version));
    }
    let providers = parsed
        .providers
        .into_iter()
        .filter_map(|mut item| {
            let pid = ProviderId::from_str_id(&item.provider_id)?;
            item.detail_url = sanitize_detail_url(&item.detail_url, pid);
            Some(item)
        })
        .collect();
    Ok(PulseSyncOutcome::Updated {
        providers,
        etag: next_etag,
    })
}

pub async fn fetch_rss_pulse(
    client: &reqwest::Client,
    rss_url: &str,
    previous_etag: Option<&str>,
) -> Result<PulseSyncOutcome, String> {
    let safe_url = validate_feed_url_with_opts(rss_url, false)?;
    let mut req = client
        .get(&safe_url)
        .header("Accept", "application/rss+xml, application/xml")
        .header("User-Agent", "quota-resets-desktop/0.1");
    if let Some(etag) = previous_etag.filter(|s| !s.trim().is_empty()) {
        req = req.header(IF_NONE_MATCH, etag);
    }
    let resp = req.send().await.map_err(|e| format!("rss fetch: {e}"))?;
    let next_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|h| h.to_str().ok())
        .map(ToString::to_string)
        .or_else(|| previous_etag.map(ToString::to_string));

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(PulseSyncOutcome::NotModified { etag: next_etag });
    }
    if !resp.status().is_success() {
        return Err(format!("rss HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("rss read: {e}"))?;
    if bytes.len() > 512 * 1024 {
        return Err("rss payload exceeded 512KB limit".to_string());
    }
    let xml = String::from_utf8(bytes.to_vec()).map_err(|e| format!("rss utf8: {e}"))?;
    Ok(PulseSyncOutcome::Updated {
        providers: parse_rss_to_pulse(&xml),
        etag: next_etag,
    })
}

fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&close)? + start;
    Some(block[start..end].trim().to_string())
}

/// 仅提取标准 RSS 中的厂商识别、时间戳与官网跳转链接，不保留任何推文正文。
pub fn parse_rss_to_pulse(xml: &str) -> Vec<PulseProviderState> {
    let mut map: std::collections::HashMap<String, PulseProviderState> =
        std::collections::HashMap::new();
    let mut rest = xml;
    while let Some(item_start) = rest.find("<item>") {
        let after_open = &rest[item_start + 6..];
        let Some(item_end) = after_open.find("</item>") else {
            break;
        };
        let block = &after_open[..item_end];
        rest = &after_open[item_end + 7..];

        let category = extract_tag(block, "category").unwrap_or_default();
        let Some(pid) = ProviderId::from_str_id(&category) else {
            continue;
        };
        if map.contains_key(pid.as_str()) {
            continue;
        }
        let pub_date = extract_tag(block, "pubDate").and_then(|d| {
            chrono::DateTime::parse_from_rfc2822(&d)
                .ok()
                .map(|dt| dt.with_timezone(&chrono::Utc).to_rfc3339())
        });
        let guid = extract_tag(block, "guid");
        map.insert(
            pid.as_str().to_string(),
            PulseProviderState {
                provider_id: pid.as_str().to_string(),
                display_name: category,
                latest_reset_id: guid,
                latest_reset_at: pub_date.clone(),
                reset_type: Some("regular".to_string()),
                latest_event_at: pub_date,
                latest_event_kind: Some("reset".to_string()),
                outage_status: "unknown".to_string(),
                detail_url: pid.detail_url(),
            },
        );
    }
    let mut out: Vec<PulseProviderState> = map.into_values().collect();
    out.sort_by(|a, b| a.provider_id.cmp(&b.provider_id));
    out
}

pub fn detect_newly_reset_providers(
    previous: &[PulseProviderState],
    next: &[PulseProviderState],
) -> Vec<PulseProviderState> {
    let prev_map: std::collections::HashMap<&str, &PulseProviderState> =
        previous.iter().map(|p| (p.provider_id.as_str(), p)).collect();
    let mut changed = Vec::new();
    for item in next {
        let Some(new_id) = item.latest_reset_id.as_deref() else {
            continue;
        };
        let old_id = prev_map
            .get(item.provider_id.as_str())
            .and_then(|p| p.latest_reset_id.as_deref());
        if Some(new_id) != old_id {
            changed.push(item.clone());
        }
    }
    changed
}

pub fn save_pulses_db(conn: &mut rusqlite::Connection, pulses: &[PulseProviderState]) -> Result<(), String> {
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
            rusqlite::params![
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
    tx.commit().map_err(|e| format!("commit pulse: {e}"))
}

pub fn list_pulses_db(conn: &rusqlite::Connection) -> Result<Vec<PulseProviderState>, String> {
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
