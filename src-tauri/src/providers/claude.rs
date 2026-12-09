use std::path::Path;

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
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
    fn build_env(&self, account: &AccountProfile, sandbox_dir: &Path) -> Result<Vec<(String, String)>, String> {
        let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? else {
            return Err("Claude 账号缺少独立隔离目录，已阻止执行以防串号".to_string());
        };
        let dir_str = dir.to_string_lossy().into_owned();
        let xdg_config = dir.join(".config");
        let xdg_data = dir.join(".local").join("share");
        let xdg_cache = dir.join(".cache");
        let xdg_state = dir.join(".local").join("state");
        for sub in [&xdg_config, &xdg_data, &xdg_cache, &xdg_state] {
            std::fs::create_dir_all(sub)
                .map_err(|e| format!("create isolated claude dir '{}': {e}", sub.display()))?;
        }
        let _ = ensure_claude_sandbox_trusted(&dir, sandbox_dir)?;
        // 锁定 CLAUDE_CONFIG_DIR 与 CLAUDE_SECURESTORAGE_CONFIG_DIR，确保 .credentials.json/.claude.json
        // 与 macOS Keychain sha256 分桶（Claude Code-credentials-<hash>）在多账号间完全物理隔离
        Ok(vec![
            ("CLAUDE_CONFIG_DIR".to_string(), dir_str.clone()),
            ("CLAUDE_SECURESTORAGE_CONFIG_DIR".to_string(), dir_str),
            ("XDG_CONFIG_HOME".to_string(), xdg_config.to_string_lossy().into_owned()),
            ("XDG_DATA_HOME".to_string(), xdg_data.to_string_lossy().into_owned()),
            ("XDG_CACHE_HOME".to_string(), xdg_cache.to_string_lossy().into_owned()),
            ("XDG_STATE_HOME".to_string(), xdg_state.to_string_lossy().into_owned()),
        ])
    }
}

/// 在账号专属 `CLAUDE_CONFIG_DIR/.claude.json` 中预先信任隔离沙盒工作区，避免 CLI 提示未信任目录而卡住。
pub fn ensure_claude_sandbox_trusted(claude_dir: &Path, sandbox_dir: &Path) -> Result<bool, String> {
    let claude_json = claude_dir.join(".claude.json");
    let mut root = match std::fs::read_to_string(&claude_json) {
        Ok(raw) => serde_json::from_str::<Value>(&raw)
            .ok()
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({})),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(err) => {
            return Err(format!("read isolated claude config '{}': {err}", claude_json.display()));
        }
    };

    let mut changed = !claude_json.exists();
    let Some(root_obj) = root.as_object_mut() else {
        return Ok(false);
    };
    if root_obj.get("hasCompletedOnboarding").and_then(Value::as_bool) != Some(true) {
        root_obj.insert("hasCompletedOnboarding".to_string(), Value::Bool(true));
        changed = true;
    }

    let mut candidate_paths = vec![sandbox_dir.to_string_lossy().into_owned()];
    if let Ok(canon) = std::fs::canonicalize(sandbox_dir) {
        let canon_str = canon.to_string_lossy().into_owned();
        if !candidate_paths.contains(&canon_str) {
            candidate_paths.push(canon_str);
        }
    }

    let projects_val = root_obj
        .entry("projects".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !projects_val.is_object() {
        *projects_val = serde_json::json!({});
        changed = true;
    }
    if let Some(projects_obj) = projects_val.as_object_mut() {
        for path_key in candidate_paths {
            let entry = projects_obj
                .entry(path_key)
                .or_insert_with(|| serde_json::json!({}));
            if !entry.is_object() {
                *entry = serde_json::json!({});
                changed = true;
            }
            if let Some(entry_obj) = entry.as_object_mut() {
                if entry_obj.get("hasTrustDialogAccepted").and_then(Value::as_bool) != Some(true) {
                    entry_obj.insert("hasTrustDialogAccepted".to_string(), Value::Bool(true));
                    changed = true;
                }
            }
        }
    }

    if changed {
        let next = serde_json::to_string_pretty(&root)
            .map_err(|e| format!("serialize isolated claude config: {e}"))?;
        let tmp_path = claude_dir.join(format!(
            ".claude.json.tmp.{}",
            crate::providers::isolation::generate_random_dir_token()
        ));
        std::fs::write(&tmp_path, format!("{next}\n"))
            .map_err(|e| format!("write claude config temp '{}': {e}", tmp_path.display()))?;
        std::fs::rename(&tmp_path, &claude_json)
            .map_err(|e| format!("commit isolated claude config '{}': {e}", claude_json.display()))?;
    }
    Ok(changed)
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
        let env_vars = self.build_env(account, sandbox_dir)?;
        let prompt = sanitized_prompt(&account.prompt_text);
        Ok(CliInvocation {
            program: "claude".to_string(),
            args: vec![
                "-p".to_string(),
                prompt,
                "--model".to_string(),
                "haiku".to_string(),
                "--effort".to_string(),
                "low".to_string(),
                "--output-format".to_string(),
                "json".to_string(),
                "--no-session-persistence".to_string(),
            ],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn try_self_heal(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
        _detail: &str,
    ) -> Result<bool, String> {
        let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? else {
            return Ok(false);
        };
        let modified = ensure_claude_sandbox_trusted(&dir, sandbox_dir)?;
        Ok(modified || true)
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
        let env_vars = self.build_env(account, sandbox_dir)?;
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
        let env_vars = self.build_env(account, sandbox_dir)?;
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
        let env_vars = self.build_env(account, sandbox_dir)?;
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
                Some("session") | None if session_remaining.is_none() => {
                    session_remaining = Some(pct)
                }
                _ => {}
            }
        }

        if lower.contains("reset") {
            if section == Some("weekly") && weekly_reset_at.is_none() {
                weekly_reset_at = extract_reset_iso_hint(line);
            } else if matches!(section, Some("session") | None) && next_reset_at.is_none() {
                next_reset_at = extract_reset_iso_hint(line);
            }
        }
    }

    if session_remaining.is_none() && weekly_remaining.is_none() {
        if lower_full.contains("not logged in")
            || lower_full.contains("please run /login")
            || lower_full.contains("please log in")
            || lower_full.contains("authentication required")
            || lower_full.contains("invalid api key")
        {
            return ProbeOutcome::AuthRequired("Claude CLI 需要先完成登录授权".to_string());
        }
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
            reset_at: weekly_reset_at.clone(),
            unstarted: rem >= 99.99 && weekly_reset_at.is_none(),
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
    let mut rev_digits = Vec::new();
    let mut saw_dot = false;
    for ch in prefix.chars().rev() {
        if ch.is_ascii_digit() {
            rev_digits.push(ch);
        } else if ch == '.' && !saw_dot && rev_digits.iter().any(|c| c.is_ascii_digit()) {
            saw_dot = true;
            rev_digits.push(ch);
        } else {
            break;
        }
    }
    while rev_digits.last() == Some(&'.') {
        rev_digits.pop();
    }
    let num_str: String = rev_digits.into_iter().rev().collect();
    if num_str.is_empty() {
        return None;
    }
    let val: f64 = num_str.parse().ok()?;
    let clamped = val.clamp(0.0, 100.0);
    let after = lower[pct_idx + 1..].trim_start();
    if after.starts_with("left") || after.starts_with("remaining") {
        Some(round_two_decimals(clamped))
    } else if after.starts_with("used") {
        Some(round_two_decimals((100.0 - clamped).clamp(0.0, 100.0)))
    } else if lower.contains("left") || lower.contains("remaining") {
        Some(round_two_decimals(clamped))
    } else if lower.contains("used") {
        Some(round_two_decimals((100.0 - clamped).clamp(0.0, 100.0)))
    } else {
        None
    }
}

fn resolve_local_datetime_dst_safe(naive: chrono::NaiveDateTime, now_local: chrono::DateTime<Local>) -> Option<chrono::DateTime<Local>> {
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => Some(dt),
        chrono::LocalResult::Ambiguous(earlier, later) => {
            if earlier > now_local {
                Some(earlier)
            } else {
                Some(later)
            }
        }
        chrono::LocalResult::None => {
            let nudged = naive + Duration::hours(1);
            Local
                .from_local_datetime(&nudged)
                .earliest()
                .or_else(|| Local.from_local_datetime(&nudged).latest())
        }
    }
}

fn parse_month_name(raw: &str) -> Option<u32> {
    match raw.trim_end_matches('.') {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_weekday_name(raw: &str) -> Option<Weekday> {
    match raw.trim_end_matches([',', '.']) {
        "mon" | "monday" => Some(Weekday::Mon),
        "tue" | "tues" | "tuesday" => Some(Weekday::Tue),
        "wed" | "wednesday" => Some(Weekday::Wed),
        "thu" | "thur" | "thurs" | "thursday" => Some(Weekday::Thu),
        "fri" | "friday" => Some(Weekday::Fri),
        "sat" | "saturday" => Some(Weekday::Sat),
        "sun" | "sunday" => Some(Weekday::Sun),
        _ => None,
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
        if let Some(iso) = super::agy_parser::parse_refreshes_in_iso(&lower[idx..], Utc::now()) {
            return Some(iso);
        }
    }

    let tokens: Vec<String> = lower
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':').to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let now_local = Local::now();
    let today = now_local.date_naive();

    let clock = tokens.iter().find_map(|tok| parse_human_clock(tok));

    // 解析周限带月日写法（如 "Resets Dec 14 at 10am" / "Oct 15 18:00"）
    for pair in tokens.windows(2) {
        if let (Some(month), Ok(day)) = (parse_month_name(&pair[0]), pair[1].parse::<u32>()) {
            let mut year = today.year();
            let time = clock.unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
            if let Some(mut date) = NaiveDate::from_ymd_opt(year, month, day) {
                if date < today || (date == today && now_local.time() >= time) {
                    year += 1;
                    date = NaiveDate::from_ymd_opt(year, month, day)?;
                }
                let resolved = resolve_local_datetime_dst_safe(date.and_time(time), now_local)?;
                return Some(resolved.with_timezone(&Utc).to_rfc3339());
            }
        }
    }

    // 解析带星期写法（如 "Resets Thu 6pm"）
    if let Some(wd) = tokens.iter().find_map(|t| parse_weekday_name(t)) {
        let time = clock.unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
        let today_num = today.weekday().num_days_from_monday() as i64;
        let target_num = wd.num_days_from_monday() as i64;
        let mut delta = (target_num - today_num + 7) % 7;
        let candidate_date = today + Duration::days(delta);
        if candidate_date == today && now_local.time() >= time {
            delta = 7;
        }
        let target_date = today + Duration::days(delta);
        let resolved = resolve_local_datetime_dst_safe(target_date.and_time(time), now_local)?;
        return Some(resolved.with_timezone(&Utc).to_rfc3339());
    }

    // 兼容 Claude `/usage` 纯时刻提示（如 "Resets 6pm"、"Resets 11:30pm"、"Resets 18:00"）
    if let Some(naive_time) = clock {
        let candidate_naive = today.and_time(naive_time);
        let resolved_today = resolve_local_datetime_dst_safe(candidate_naive, now_local);
        let target_local = match resolved_today {
            Some(dt) if dt > now_local => dt,
            _ => {
                let tomorrow = today + Duration::days(1);
                resolve_local_datetime_dst_safe(tomorrow.and_time(naive_time), now_local)?
            }
        };
        return Some(target_local.with_timezone(&Utc).to_rfc3339());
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
