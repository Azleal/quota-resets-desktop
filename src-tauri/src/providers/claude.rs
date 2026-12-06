use std::path::Path;

use chrono::{Duration, Utc};
use serde_json::Value;

use crate::models::{AccountProfile, ProviderId, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
use super::{
    parse_json_lines_tail, round_one_decimal, sanitized_prompt, strip_ansi, CliInvocation,
    ProbeOutcome, ProbeSpec, ProbeTransport, ProviderAdapter,
};

pub struct ClaudeAdapter;

impl ClaudeAdapter {
    fn build_env(&self, account: &AccountProfile) -> Result<Vec<(String, String)>, String> {
        let mut env_vars = Vec::new();
        if let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? {
            env_vars.push((
                "CLAUDE_CONFIG_DIR".to_string(),
                dir.to_string_lossy().into_owned(),
            ));
        }
        Ok(env_vars)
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
                command: "/usage\r".to_string(),
            },
        }))
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        parse_claude_usage_screen(stdout)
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

        if next_reset_at.is_none() && (section != Some("weekly")) && lower.contains("reset") {
            next_reset_at = extract_reset_iso_hint(line);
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

    let exhausted = session_remaining.map(|p| p <= 0.1).unwrap_or(false);
    let summary = match (session_remaining, weekly_remaining) {
        (Some(s), Some(w)) => format!("5h 剩余 {s:.1}% · 周剩余 {w:.1}%"),
        (Some(s), None) => format!("5h 剩余 {s:.1}%"),
        (None, Some(w)) => format!("周剩余 {w:.1}%"),
        (None, None) => "已读取 Claude `/usage`".to_string(),
    };

    ProbeOutcome::UsageSnapshot {
        exhausted,
        remaining_percent: session_remaining,
        weekly_remaining_percent: weekly_remaining,
        next_reset_at,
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
        Some(round_one_decimal((100.0 - clamped).clamp(0.0, 100.0)))
    } else if after.starts_with("left")
        || after.starts_with("remaining")
        || lower.contains("left")
        || lower.contains("remaining")
    {
        Some(round_one_decimal(clamped))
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
    let idx = lower.find("in ")?;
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
        Some((Utc::now() + Duration::minutes(mins_total)).to_rfc3339())
    } else {
        None
    }
}
