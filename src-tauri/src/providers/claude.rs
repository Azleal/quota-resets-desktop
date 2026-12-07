use std::path::Path;

use chrono::{Duration, Local, NaiveTime, TimeZone, Utc};
use serde_json::Value;

use crate::models::{AccountProfile, ModelQuotaGroup, ProviderId, QuotaBucketInfo, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
use super::{
    parse_json_lines_tail, round_two_decimals, sanitized_prompt, strip_ansi, CliInvocation,
    ProbeOutcome, ProbeSpec, ProbeTransport, ProviderAdapter, FIVE_HOUR_EXHAUSTED_PCT,
    WEEKLY_EXHAUSTED_PCT,
};

pub struct ClaudeAdapter;

impl ClaudeAdapter {
    fn build_env(&self, account: &AccountProfile) -> Result<Vec<(String, String)>, String> {
        let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? else {
            return Err("Claude 账号缺少独立隔离目录，已阻止执行以防串号".to_string());
        };
        let dir_str = dir.to_string_lossy().into_owned();
        let xdg_config = dir.join(".config");
        let xdg_data = dir.join(".local").join("share");
        let xdg_cache = dir.join(".cache");
        for sub in [&xdg_config, &xdg_data, &xdg_cache] {
            let _ = std::fs::create_dir_all(sub);
        }
        let claude_json = dir.join(".claude.json");
        if !claude_json.exists() {
            let _ = std::fs::write(&claude_json, "{\"hasCompletedOnboarding\":true}\n");
        }
        // 锁定 CLAUDE_CONFIG_DIR 与 CLAUDE_SECURESTORAGE_CONFIG_DIR，确保 .credentials.json/.claude.json
        // 与 macOS Keychain sha256 分桶（Claude Code-credentials-<hash>）在多账号间完全物理隔离
        Ok(vec![
            ("CLAUDE_CONFIG_DIR".to_string(), dir_str.clone()),
            ("CLAUDE_SECURESTORAGE_CONFIG_DIR".to_string(), dir_str),
            (
                "XDG_CONFIG_HOME".to_string(),
                xdg_config.to_string_lossy().into_owned(),
            ),
            (
                "XDG_DATA_HOME".to_string(),
                xdg_data.to_string_lossy().into_owned(),
            ),
            (
                "XDG_CACHE_HOME".to_string(),
                xdg_cache.to_string_lossy().into_owned(),
            ),
        ])
    }
}

impl ProviderAdapter for ClaudeAdapter {
    fn provider_id(&self) -> ProviderId {
        ProviderId::Claude
    }

    fn supports_auto_warmup(&self) -> bool {
        true
    }

    fn isolation_env_var(&self) -> Option<&'static str> {
        Some("CLAUDE_CONFIG_DIR")
    }

    fn build_warmup_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        let env_vars = self.build_env(account)?;
        let prompt = sanitized_prompt(&account.prompt_text);
        Ok(CliInvocation {
            program: "claude".to_string(),
            args: vec![
                "-p".to_string(),
                prompt,
                "--output-format".to_string(),
                "json".to_string(),
                "--no-session-persistence".to_string(),
            ],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn parse_warmup_usage(&self, stdout: &str) -> TokenUsage {
        let val = serde_json::from_str::<Value>(stdout.trim())
            .ok()
            .or_else(|| {
                parse_json_lines_tail(stdout)
                    .into_iter()
                    .rev()
                    .find(|v| v.get("usage").is_some())
            });
        let Some(root) = val else {
            return TokenUsage::default();
        };
        let usage_obj = root.get("usage");
        let input = usage_obj.and_then(|u| u.get("input_tokens")).and_then(Value::as_u64);
        let output = usage_obj.and_then(|u| u.get("output_tokens")).and_then(Value::as_u64);
        let cache_create = usage_obj
            .and_then(|u| u.get("cache_creation_input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_read = usage_obj
            .and_then(|u| u.get("cache_read_input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total = usage_obj
            .and_then(|u| u.get("total_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| match (input, output) {
                (Some(i), Some(o)) => Some(i + o + cache_create + cache_read),
                _ => None,
            });
        let cost_usd = root
            .get("total_cost_usd")
            .or_else(|| root.get("cost_usd"))
            .and_then(Value::as_f64);

        TokenUsage {
            input_tokens: input,
            output_tokens: output,
            total_tokens: total,
            cost_usd,
        }
    }

    fn build_auth_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        let env_vars = self.build_env(account)?;
        Ok(CliInvocation {
            program: "claude".to_string(),
            args: vec!["auth".to_string(), "login".to_string()],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn build_identity_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<Option<CliInvocation>, String> {
        let env_vars = self.build_env(account)?;
        Ok(Some(CliInvocation {
            program: "claude".to_string(),
            args: vec!["auth".to_string(), "status".to_string()],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        }))
    }

    fn parse_identity_stdout(&self, stdout: &str) -> (Option<String>, Option<String>) {
        let Ok(val) = serde_json::from_str::<Value>(stdout.trim()) else {
            return (None, None);
        };
        let email = val
            .pointer("/account/email")
            .or_else(|| val.get("email"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let tier = val
            .pointer("/account/subscriptionType")
            .or_else(|| val.get("subscriptionType"))
            .and_then(Value::as_str)
            .map(format_subscription_label);
        (email, tier)
    }

    fn build_probe_spec(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<Option<ProbeSpec>, String> {
        let env_vars = self.build_env(account)?;
        Ok(Some(ProbeSpec {
            invocation: CliInvocation {
                program: "claude".to_string(),
                args: vec![],
                env_vars,
                cwd: sandbox_dir.to_path_buf(),
            },
            transport: ProbeTransport::PtySlashCommand {
                pre_command: None,
                command: "/usage\r".to_string(),
            },
        }))
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        parse_claude_usage_screen(stdout)
    }
}

fn format_subscription_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude_max" | "max" => "Claude Max".to_string(),
        "claude_pro" | "pro" => "Claude Pro".to_string(),
        "team" | "claude_team" => "Claude Team".to_string(),
        "enterprise" | "claude_enterprise" => "Claude Enterprise".to_string(),
        other => other.to_string(),
    }
}

/// 解析 `claude` CLI `/usage` 屏幕文本中的剩余百分比（5h 会话与周限）及重置提示。
pub fn parse_claude_usage_screen(raw: &str) -> ProbeOutcome {
    let cleaned = strip_ansi(raw);
    let lower_full = cleaned.to_ascii_lowercase();
    if lower_full.contains("not logged in")
        || lower_full.contains("please run /login")
        || lower_full.contains("please log in")
        || lower_full.contains("authentication required")
        || lower_full.contains("invalid api key")
    {
        return ProbeOutcome::AuthRequired("Claude CLI 需要先完成登录授权".to_string());
    }

    let mut session_remaining: Option<f64> = None;
    let mut weekly_remaining: Option<f64> = None;
    let mut next_reset_at: Option<String> = None;
    let mut weekly_reset_at: Option<String> = None;
    let mut section: Option<&'static str> = None;

    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("current session") || lower.contains("5-hour") || lower.contains("5 hour") {
            section = Some("session");
        } else if lower.contains("current week") || lower.contains("weekly") {
            section = Some("weekly");
        } else if lower.contains("extra usage") {
            section = Some("extra");
        }

        if let Some(pct) = extract_remaining_percent_from_line(&lower) {
            match section {
                Some("weekly") if weekly_remaining.is_none() => weekly_remaining = Some(pct),
                Some("extra") => {}
                _ if session_remaining.is_none() => session_remaining = Some(pct),
                _ => {}
            }
        }

        if lower.contains("reset") {
            if section == Some("weekly") && weekly_reset_at.is_none() {
                weekly_reset_at = extract_reset_iso_hint(line);
            } else if section != Some("weekly") && next_reset_at.is_none() {
                next_reset_at = extract_reset_iso_hint(line);
            }
        }
    }

    if session_remaining.is_none() && weekly_remaining.is_none() {
        if lower_full.contains("rate limit") || lower_full.contains("limit reached") {
            return ProbeOutcome::RateLimited(
                cleaned.lines().last().unwrap_or("Rate limited").trim().to_string(),
            );
        }
        let tail: String = cleaned
            .lines()
            .rev()
            .filter(|l| !l.trim().is_empty())
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return ProbeOutcome::Failed(if tail.is_empty() {
            "Claude `/usage` 未返回可识别的额度屏幕信息".to_string()
        } else {
            tail.chars().take(160).collect()
        });
    }

    let weekly_depleted = weekly_remaining.is_some_and(|w| w <= WEEKLY_EXHAUSTED_PCT);
    let session_depleted = session_remaining.is_some_and(|p| p <= FIVE_HOUR_EXHAUSTED_PCT);
    let exhausted = session_depleted || weekly_depleted;
    let blocking_reset = if weekly_depleted {
        weekly_reset_at.clone().or_else(|| next_reset_at.clone())
    } else {
        next_reset_at.clone()
    };
    let summary = match (session_remaining, weekly_remaining) {
        (Some(s), Some(w)) => format!("5h 剩余 {s:.2}% · 周剩余 {w:.2}%"),
        (Some(s), None) => format!("5h 剩余 {s:.2}%"),
        (None, Some(w)) => format!("周剩余 {w:.2}%"),
        (None, None) => "已读取 Claude `/usage`".to_string(),
    };

    let group = ModelQuotaGroup {
        group_name: "Claude Session Pool".to_string(),
        models_summary: "Sonnet / Opus / Haiku (Shared Session)".to_string(),
        warmup_model: None,
        five_hour: session_remaining.map(|rem| QuotaBucketInfo {
            id: "claude-5h".to_string(),
            label: "5h".to_string(),
            remaining_percent: rem,
            reset_at: next_reset_at.clone(),
            unstarted: rem >= 99.99 && next_reset_at.is_none(),
            window_duration_minutes: Some(300),
        }),
        weekly: weekly_remaining.map(|rem| QuotaBucketInfo {
            id: "claude-weekly".to_string(),
            label: "weekly".to_string(),
            remaining_percent: rem,
            reset_at: weekly_reset_at,
            unstarted: false,
            window_duration_minutes: Some(10_080),
        }),
    };

    ProbeOutcome::UsageSnapshot {
        exhausted,
        remaining_percent: session_remaining,
        weekly_remaining_percent: weekly_remaining,
        next_reset_at: blocking_reset,
        account_email: None,
        plan_tier: None,
        quota_groups: vec![group],
        summary,
    }
}

fn extract_remaining_percent_from_line(lower: &str) -> Option<f64> {
    let pct_idx = lower.find('%')?;
    let prefix = lower[..pct_idx].trim_end();
    let num_str: String = prefix
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if num_str.is_empty() {
        return None;
    }
    let val: f64 = num_str.parse().ok()?;
    let clamped = val.clamp(0.0, 100.0);
    let after = lower[pct_idx + 1..].trim_start();
    if after.starts_with("used") || after.contains("% used") || lower.contains("used") {
        Some(round_two_decimals((100.0 - clamped).clamp(0.0, 100.0)))
    } else if after.starts_with("left")
        || after.starts_with("remaining")
        || lower.contains("left")
        || lower.contains("remaining")
    {
        Some(round_two_decimals(clamped))
    } else {
        None
    }
}

fn extract_reset_iso_hint(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| c == ',' || c == ')' || c == '(');
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(cleaned) {
            return Some(dt.with_timezone(&Utc).to_rfc3339());
        }
    }
    let lower = line.to_ascii_lowercase();
    if let Some(idx) = lower.find("in ") {
        let mut mins_total: i64 = 0;
        for part in lower[idx + 3..].split_whitespace() {
            if let Some(h) = part.strip_suffix('h') {
                if let Ok(v) = h.parse::<i64>() {
                    mins_total += v * 60;
                }
            } else if let Some(m) = part.strip_suffix('m') {
                if let Ok(v) = m.parse::<i64>() {
                    mins_total += v;
                }
            }
        }
        if mins_total > 0 {
            return Some((Utc::now() + Duration::minutes(mins_total)).to_rfc3339());
        }
    }

    // 兼容 Claude `/usage` 形如 "Resets 6pm"、"Resets 11:30pm" 或 "Resets 18:00" 的人类可读时刻
    for token in lower.split_whitespace() {
        let tok = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
        if let Some(naive_time) = parse_human_clock(tok) {
            let now_local = Local::now();
            let today = now_local.date_naive();
            let candidate_naive = today.and_time(naive_time);
            let target_local = match Local.from_local_datetime(&candidate_naive).earliest() {
                Some(dt) if dt > now_local => dt,
                _ => {
                    let tomorrow = today + Duration::days(1);
                    Local
                        .from_local_datetime(&tomorrow.and_time(naive_time))
                        .earliest()?
                }
            };
            return Some(target_local.with_timezone(&Utc).to_rfc3339());
        }
    }
    None
}

fn parse_human_clock(tok: &str) -> Option<NaiveTime> {
    if let Some(rest) = tok.strip_suffix("am").or_else(|| tok.strip_suffix("pm")) {
        let is_pm = tok.ends_with("pm");
        let (h_raw, m_raw) = rest.split_once(':').unwrap_or((rest, "0"));
        let h: u32 = h_raw.parse().ok()?;
        let m: u32 = m_raw.parse().ok()?;
        if !(1..=12).contains(&h) || m >= 60 {
            return None;
        }
        let h24 = match (h, is_pm) {
            (12, false) => 0,
            (12, true) => 12,
            (v, true) => v + 12,
            (v, false) => v,
        };
        return NaiveTime::from_hms_opt(h24, m, 0);
    }
    if tok.contains(':') {
        return NaiveTime::parse_from_str(tok, "%H:%M").ok();
    }
    None
}
