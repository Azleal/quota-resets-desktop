use std::time::{Duration, Instant};

use serde::Serialize;

use crate::cli_runner::resolve_cli_program;
use crate::constants::{APP_USER_AGENT, GITHUB_LATEST_MANIFEST_URL, WEBSITE_BASE_URL};
use crate::engine::DesktopEngine;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheckItem {
    pub id: String,
    pub label: String,
    pub status: String, // "ok" | "warn" | "error"
    pub detail: String,
    pub latency_ms: Option<u64>,
}

async fn probe_https_endpoint(
    client: &reqwest::Client,
    id: &str,
    label: &str,
    url: &str,
) -> DoctorCheckItem {
    let started = Instant::now();
    let res = client
        .get(url)
        .timeout(Duration::from_secs(6))
        .header("User-Agent", APP_USER_AGENT)
        .header("Range", "bytes=0-128")
        .send()
        .await;
    let latency = started.elapsed().as_millis() as u64;
    match res {
        Ok(resp) if resp.status().is_success() || resp.status().is_redirection() => {
            DoctorCheckItem {
                id: id.to_string(),
                label: label.to_string(),
                status: "ok".to_string(),
                detail: format!("HTTP {}", resp.status().as_u16()),
                latency_ms: Some(latency),
            }
        }
        Ok(resp) => DoctorCheckItem {
            id: id.to_string(),
            label: label.to_string(),
            status: "warn".to_string(),
            detail: format!("HTTP {}", resp.status().as_u16()),
            latency_ms: Some(latency),
        },
        Err(err) => {
            let reason = if err.is_timeout() {
                "timeout"
            } else if err.is_connect() {
                "connect_failed"
            } else {
                "request_failed"
            };
            DoctorCheckItem {
                id: id.to_string(),
                label: label.to_string(),
                status: "error".to_string(),
                detail: reason.to_string(),
                latency_ms: Some(latency),
            }
        }
    }
}

/// 只读环境自检：检测本地官方 CLI 可用性与关键远程端点连通性（绝不回传私有绝对路径或环境变量值）。
pub async fn run_environment_doctor(engine: &DesktopEngine) -> Vec<DoctorCheckItem> {
    let mut items = Vec::with_capacity(6);

    for (cli, label) in [
        ("agy", "AGY CLI"),
        ("codex", "Codex CLI"),
        ("claude", "Claude CLI"),
    ] {
        let resolved = resolve_cli_program(cli);
        let available = resolved.is_file();
        items.push(DoctorCheckItem {
            id: format!("cli-{cli}"),
            label: label.to_string(),
            status: if available { "ok" } else { "warn" }.to_string(),
            detail: if available { "installed" } else { "not_found" }.to_string(),
            latency_ms: None,
        });
    }

    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        let target = attempt.url();
        let host = target.host_str().unwrap_or_default().to_ascii_lowercase();
        let allowed_host = matches!(
            host.as_str(),
            "quota-resets.com" | "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
        );
        if target.scheme() == "https" && allowed_host {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    let doctor_client = reqwest::Client::builder()
        .redirect(redirect_policy)
        .timeout(Duration::from_secs(6))
        .build()
        .unwrap_or_else(|_| engine.http.clone());

    let health_url = format!("{WEBSITE_BASE_URL}/api/v1/health");
    let (site_check, gh_check) = tokio::join!(
        probe_https_endpoint(
            &doctor_client,
            "net-site",
            "quota-resets.com",
            &health_url,
        ),
        probe_https_endpoint(
            &doctor_client,
            "net-github",
            "GitHub Releases",
            GITHUB_LATEST_MANIFEST_URL,
        ),
    );
    items.push(site_check);
    items.push(gh_check);

    let last_pulse = engine.db.get_kv("pulse_last_status").ok().flatten();
    items.push(DoctorCheckItem {
        id: "pulse-sync".to_string(),
        label: "Pulse Sync".to_string(),
        status: match last_pulse.as_deref() {
            Some(s) if s.starts_with("error") => "warn".to_string(),
            Some(_) => "ok".to_string(),
            None => "warn".to_string(),
        },
        detail: last_pulse.unwrap_or_else(|| "pending".to_string()),
        latency_ms: None,
    });

    items
}
