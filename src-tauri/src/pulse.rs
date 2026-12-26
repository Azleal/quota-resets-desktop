use std::net::{IpAddr, Ipv4Addr};

use chrono::{DateTime, Duration, Utc};
use reqwest::header::{ETAG, IF_NONE_MATCH};
use reqwest::StatusCode;

use crate::models::{ProviderId, PulseProviderState, PulseResponsePayload};

/// 内置低频官网脉冲同步地址：每 5 分钟同步一次并叠加 ±10s 随机偏移，配合 ETag / 304 边缘缓存实现低延迟感知。
pub const BUILTIN_PULSE_URL: &str = "https://quota-resets.com/api/v1/pulse.json";
pub const BUILTIN_PULSE_FALLBACK_INTERVAL_SECS: u64 = 300;
pub const PULSE_JITTER_MAX_SECS: u64 = 10;
pub const PULSE_RESET_FRESH_WINDOW_SECS: i64 = 24 * 3600;

/// 生成 `300 ± 10` 秒（`290..=310` 秒）的随机轮询间隔，避免多客户端整齐撞击边缘节点。
pub fn next_pulse_interval_secs() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let seed = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    compute_jittered_pulse_interval(seed)
}

pub fn compute_jittered_pulse_interval(seed: u64) -> u64 {
    let span = PULSE_JITTER_MAX_SECS * 2 + 1;
    let offset = (seed % span) as i64 - PULSE_JITTER_MAX_SECS as i64;
    (BUILTIN_PULSE_FALLBACK_INTERVAL_SECS as i64 + offset).max(60) as u64
}

#[derive(Debug, Clone)]
pub enum PulseSyncOutcome {
    NotModified { etag: Option<String> },
    Updated { providers: Vec<PulseProviderState>, etag: Option<String> },
}

pub(crate) fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            let is_cgnat = a == 100 && (b & 0b1100_0000) == 64;
            let is_benchmark = a == 198 && (b & 0xfe) == 18;
            let is_ietf_protocol = a == 192 && b == 0 && c == 0;
            let is_relay_6to4 = a == 192 && b == 88 && c == 99;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_documentation()
                || a == 0
                || a >= 240
                || is_cgnat
                || is_benchmark
                || is_ietf_protocol
                || is_relay_6to4
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_forbidden_ip(IpAddr::V4(mapped_v4));
            }
            let segs = v6.segments();
            if segs[..6] == [0; 6] {
                if let Some(compat_v4) = v6.to_ipv4() {
                    if compat_v4 != Ipv4Addr::UNSPECIFIED {
                        return is_forbidden_ip(IpAddr::V4(compat_v4));
                    }
                }
            }
            // 6to4 (2002::/16), Teredo (2001:0000::/32), NAT64 (64:ff9b::/96), doc (2001:db8::/32)
            if segs[0] == 0x2002 {
                let embedded_v4 = Ipv4Addr::new(
                    (segs[1] >> 8) as u8,
                    (segs[1] & 0xff) as u8,
                    (segs[2] >> 8) as u8,
                    (segs[2] & 0xff) as u8,
                );
                return is_forbidden_ip(IpAddr::V4(embedded_v4));
            }
            let is_nat64 = segs[0] == 0x0064 && (segs[1] == 0xff9b);
            let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;
            let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8;
            let is_discard = segs[..4] == [0x0100, 0, 0, 0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_nat64
                || is_teredo
                || is_doc
                || is_discard
                || (segs[0] & 0xfe00) == 0xfc00
                || (segs[0] & 0xffc0) == 0xfe80
        }
    }
}

pub fn validate_feed_url_with_opts(raw: &str, allow_loopback: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "Invalid URL format.".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URLs cannot contain embedded credentials.".to_string());
    }
    let raw_host = parsed.host_str().unwrap_or_default();
    if raw_host.ends_with('.') {
        return Err("Trailing dot in hostname is not allowed.".to_string());
    }
    let host = raw_host.to_ascii_lowercase();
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
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "localhost.localdomain"
        || host.ends_with(".localhost.localdomain")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
    {
        return Err("Local/internal hostnames are blocked.".to_string());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err("Private/loopback IP addresses are blocked.".to_string());
        }
    }
    Ok(parsed.to_string())
}

/// 校检 URL 与解析后的远端 IP，并构造强制禁重定向且绑定已校验 SocketAddr 的 HTTP 客户端（消除 DNS Rebinding TOCTOU 与 302 跳转 SSRF）。
pub async fn build_verified_http_client(
    fallback_client: &reqwest::Client,
    raw_url: &str,
    allow_loopback: bool,
) -> Result<(reqwest::Client, String), String> {
    let safe_url = validate_feed_url_with_opts(raw_url, allow_loopback)?;
    if allow_loopback {
        return Ok((fallback_client.clone(), safe_url));
    }
    let parsed = reqwest::Url::parse(&safe_url).map_err(|_| "Invalid URL format.".to_string())?;
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .trim_matches(['[', ']']);

    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15));

    if host.parse::<IpAddr>().is_err() {
        let port = parsed.port_or_known_default().unwrap_or(443);
        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| format!("DNS lookup failed for '{host}': {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("DNS lookup returned no addresses for '{host}'"));
        }
        for addr in &addrs {
            if is_forbidden_ip(addr.ip()) {
                return Err(format!(
                    "Resolved host '{host}' targets blocked IP address {}",
                    addr.ip()
                ));
            }
        }
        builder = builder.resolve_to_addrs(host, &addrs);
    }

    let pinned_client = builder
        .build()
        .map_err(|e| format!("http client build: {e}"))?;
    Ok((pinned_client, safe_url))
}

async fn read_bounded_body(
    mut resp: reqwest::Response,
    max_bytes: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(format!("{label} payload exceeded {}KB limit", max_bytes / 1024));
        }
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("{label} read: {e}"))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("{label} payload exceeded {}KB limit", max_bytes / 1024));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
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
    let (verified_client, safe_url) =
        build_verified_http_client(client, url, allow_loopback).await?;
    let mut req = verified_client
        .get(&safe_url)
        .header("Accept", "application/json")
        .header("User-Agent", "quota-resets-desktop/0.1");
    if let Some(etag) = previous_etag.filter(|s| !s.trim().is_empty()) {
        req = req.header(IF_NONE_MATCH, etag);
    }

    let resp = req.send().await.map_err(|e| format!("pulse fetch: {e}"))?;
    let resp_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|h| h.to_str().ok())
        .map(ToString::to_string);

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(PulseSyncOutcome::NotModified {
            etag: resp_etag.or_else(|| previous_etag.map(ToString::to_string)),
        });
    }
    if !resp.status().is_success() {
        return Err(format!("pulse HTTP {}", resp.status()));
    }

    let bytes = read_bounded_body(resp, 256 * 1024, "pulse").await?;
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
        etag: resp_etag,
    })
}

pub async fn fetch_rss_pulse(
    client: &reqwest::Client,
    rss_url: &str,
    previous_etag: Option<&str>,
) -> Result<PulseSyncOutcome, String> {
    let (verified_client, safe_url) = build_verified_http_client(client, rss_url, false).await?;
    let mut req = verified_client
        .get(&safe_url)
        .header("Accept", "application/rss+xml, application/xml")
        .header("User-Agent", "quota-resets-desktop/0.1");
    if let Some(etag) = previous_etag.filter(|s| !s.trim().is_empty()) {
        req = req.header(IF_NONE_MATCH, etag);
    }
    let resp = req.send().await.map_err(|e| format!("rss fetch: {e}"))?;
    let resp_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|h| h.to_str().ok())
        .map(ToString::to_string);

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(PulseSyncOutcome::NotModified {
            etag: resp_etag.or_else(|| previous_etag.map(ToString::to_string)),
        });
    }
    if !resp.status().is_success() {
        return Err(format!("rss HTTP {}", resp.status()));
    }
    let bytes = read_bounded_body(resp, 512 * 1024, "rss").await?;
    let xml = String::from_utf8(bytes).map_err(|e| format!("rss utf8: {e}"))?;
    Ok(PulseSyncOutcome::Updated {
        providers: parse_rss_to_pulse(&xml),
        etag: resp_etag,
    })
}

fn unescape_xml_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        let mut matched = false;
        for (entity, ch) in [
            ("&amp;", "&"),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&apos;", "'"),
            ("&#39;", "'"),
        ] {
            if let Some(tail) = after.strip_prefix(entity) {
                out.push_str(ch);
                rest = tail;
                matched = true;
                break;
            }
        }
        if !matched {
            out.push('&');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

fn unwrap_cdata(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix("<![CDATA[") {
        if let Some(body) = inner.strip_suffix("]]>") {
            return body.trim().to_string();
        }
    }
    unescape_xml_entities(trimmed)
}

fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let open_exact = format!("<{tag}>");
    let open_attr_prefix = format!("<{tag} ");
    let start_tag = match (block.find(&open_exact), block.find(&open_attr_prefix)) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let gt_rel = block[start_tag..].find('>')?;
    let content_start = start_tag + gt_rel + 1;
    let close = format!("</{tag}>");
    let content_end = block[content_start..].find(&close)? + content_start;
    Some(unwrap_cdata(&block[content_start..content_end]))
}

fn infer_provider_from_title(title: &str) -> Option<ProviderId> {
    let trimmed = title.trim();
    let inner = trimmed.strip_prefix('[')?.split(']').next()?.trim();
    ProviderId::from_str_id(inner)
}

/// 仅提取标准 RSS 中的厂商识别、时间戳与官网跳转链接，不保留任何推文正文。
pub fn parse_rss_to_pulse(xml: &str) -> Vec<PulseProviderState> {
    let mut map: std::collections::HashMap<String, (Option<DateTime<chrono::Utc>>, PulseProviderState)> =
        std::collections::HashMap::new();
    let mut rest = xml;
    while let Some(item_start) = match (rest.find("<item>"), rest.find("<item ")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    } {
        let Some(gt_rel) = rest[item_start..].find('>') else {
            break;
        };
        let after_open = &rest[item_start + gt_rel + 1..];
        let Some(item_end) = after_open.find("</item>") else {
            break;
        };
        let block = &after_open[..item_end];
        rest = &after_open[item_end + 7..];

        let category = extract_tag(block, "category").unwrap_or_default();
        let pid = ProviderId::from_str_id(&category).or_else(|| {
            extract_tag(block, "title").and_then(|t| infer_provider_from_title(&t))
        });
        let Some(pid) = pid else {
            continue;
        };
        let pub_dt = extract_tag(block, "pubDate")
            .and_then(|d| DateTime::parse_from_rfc2822(&d).ok())
            .map(|dt| dt.with_timezone(&chrono::Utc));
        let pub_iso = pub_dt.map(|dt| dt.to_rfc3339());
        if let Some((existing_dt, _)) = map.get(pid.as_str()) {
            let is_newer = match (existing_dt, pub_dt) {
                (Some(prev), Some(curr)) => curr > *prev,
                (None, Some(_)) => true,
                _ => false,
            };
            if !is_newer {
                continue;
            }
        }
        let guid = extract_tag(block, "guid");
        map.insert(
            pid.as_str().to_string(),
            (
                pub_dt,
                PulseProviderState {
                    provider_id: pid.as_str().to_string(),
                    display_name: pid.display_name().to_string(),
                    latest_reset_id: guid,
                    latest_reset_at: pub_iso.clone(),
                    reset_type: Some("regular".to_string()),
                    latest_event_at: pub_iso,
                    latest_event_kind: Some("reset".to_string()),
                    outage_status: "unknown".to_string(),
                    detail_url: pid.detail_url(),
                },
            ),
        );
    }
    let mut out: Vec<PulseProviderState> = map.into_values().map(|(_, state)| state).collect();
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

/// 仅筛选适合触发主动探测抢跑的新鲜全局 Reset：
/// - 首次冷启动（`previous` 为空）时仅建立基线缓存，绝不为历史事件群发唤醒；
/// - 拒绝过期（>24h）、异常未来（>10m）或时间戳倒退的旧事件。
pub fn detect_fresh_global_resets(
    previous: &[PulseProviderState],
    next: &[PulseProviderState],
    now: DateTime<Utc>,
) -> Vec<PulseProviderState> {
    if previous.is_empty() {
        return Vec::new();
    }
    let prev_map: std::collections::HashMap<&str, &PulseProviderState> =
        previous.iter().map(|p| (p.provider_id.as_str(), p)).collect();
    let max_age = Duration::seconds(PULSE_RESET_FRESH_WINDOW_SECS);
    let max_future = Duration::minutes(10);
    let mut fresh = Vec::new();
    for item in next {
        let Some(new_id) = item.latest_reset_id.as_deref() else {
            continue;
        };
        let prev_entry = prev_map.get(item.provider_id.as_str()).copied();
        let old_id = prev_entry.and_then(|p| p.latest_reset_id.as_deref());
        if Some(new_id) == old_id {
            continue;
        }
        let Some(new_dt) = item
            .latest_reset_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
        else {
            continue;
        };
        if (now - new_dt) > max_age || (new_dt - now) > max_future {
            continue;
        }
        if let Some(prev_dt) = prev_entry
            .and_then(|p| p.latest_reset_at.as_deref())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
        {
            if new_dt < prev_dt {
                continue;
            }
        }
        fresh.push(item.clone());
    }
    fresh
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
