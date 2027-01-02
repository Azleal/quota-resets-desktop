use chrono::DateTime;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use reqwest::StatusCode;

use crate::constants::APP_USER_AGENT;
use crate::models::{ProviderId, PulseProviderState};
use crate::pulse::{build_verified_http_client, read_bounded_body, PulseSyncOutcome};

pub async fn fetch_rss_pulse(
    client: &reqwest::Client,
    rss_url: &str,
    previous_etag: Option<&str>,
) -> Result<PulseSyncOutcome, String> {
    let (verified_client, safe_url) = build_verified_http_client(client, rss_url, false).await?;
    let mut req = verified_client
        .get(&safe_url)
        .header("Accept", "application/rss+xml, application/xml")
        .header("User-Agent", APP_USER_AGENT);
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

