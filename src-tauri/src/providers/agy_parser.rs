use chrono::{DateTime, Duration, Utc};

use crate::models::{ModelQuotaGroup, QuotaBucketInfo};

use super::agy::infer_warmup_model_for_group;
use super::{
    is_all_groups_exhausted, is_full_cycle_unstarted, resolve_blocking_reset_at,
    round_two_decimals, strip_ansi, ProbeOutcome,
};

/// AGY `Refreshes in` 按整分钟向下取整，完整未开窗周期通常显示 `6d 23h 59m` / `4h 59m`（较满额少 ≤60s）。
const AGY_UNSTARTED_TOP_GRACE_SECS: i64 = 60;

pub fn parse_refreshes_in_iso(line: &str, now: DateTime<Utc>) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let idx = lower.find("in ")?;
    let mut total_secs: i64 = 0;
    let mut saw_unit = false;

    for raw_part in lower[idx + 3..].split_whitespace() {
        let cleaned = raw_part.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if cleaned.is_empty() {
            continue;
        }
        // 支持紧连格式如 "1h30m" / "2d5h" 以及空格分隔格式 "1h 30m"
        let mut num_buf = String::new();
        for ch in cleaned.chars() {
            if ch.is_ascii_digit() {
                num_buf.push(ch);
                continue;
            }
            if num_buf.is_empty() {
                break;
            }
            let Ok(v) = num_buf.parse::<i64>() else {
                num_buf.clear();
                break;
            };
            num_buf.clear();
            match ch {
                'd' => {
                    total_secs += v * 86_400;
                    saw_unit = true;
                }
                'h' => {
                    total_secs += v * 3_600;
                    saw_unit = true;
                }
                'm' => {
                    total_secs += v * 60;
                    saw_unit = true;
                }
                's' => {
                    total_secs += v;
                    saw_unit = true;
                }
                _ => {}
            }
        }
    }

    saw_unit.then(|| (now + Duration::seconds(total_secs)).to_rfc3339())
}

pub fn extract_percent_from_bar_line(line: &str) -> Option<(f64, bool)> {
    let pct_idx = line.find('%')?;
    let prefix = line[..pct_idx].trim_end();
    let mut rev_digits = Vec::new();
    let mut saw_dot = false;
    for ch in prefix.chars().rev() {
        if ch.is_ascii_digit() {
            rev_digits.push(ch);
        } else if ch == '.' && !saw_dot && rev_digits.iter().any(|c| c.is_ascii_digit()) {
            // 仅接受数字内部的单个小数点，阻止 "...69.46%" 等省略号前导点干扰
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
    let after = line[pct_idx + 1..].trim_start().to_ascii_lowercase();
    let remaining = if after.starts_with("used") {
        (100.0 - val).clamp(0.0, 100.0)
    } else {
        val.clamp(0.0, 100.0)
    };
    let is_bar = (line.contains('[') && line.contains(']'))
        || line.contains('█')
        || line.contains('░');
    Some((round_two_decimals(remaining), is_bar))
}

fn strip_box_edges(raw: &str) -> &str {
    raw.trim()
        .trim_matches(|c: char| matches!(c, '│' | '|' | '┃' | '║' | '─' | '━' | ' '))
        .trim()
}

fn normalize_group_title(raw: &str) -> String {
    let cleaned = strip_box_edges(raw);
    let lower = cleaned.to_ascii_lowercase();
    if lower == "gemini models" {
        "Gemini Models".to_string()
    } else if lower == "claude and gpt models" {
        "Claude and GPT models".to_string()
    } else {
        cleaned.to_string()
    }
}

/// 解析交互式 `agy` TUI 内 `/usage` (`Models & Quota`) 屏幕输出，提取真实账号邮箱与各模型分档 5h/周限配额。
pub fn parse_agy_usage_screen(raw: &str) -> ProbeOutcome {
    let cleaned = strip_ansi(raw);
    let lower_all = cleaned.to_ascii_lowercase();
    let now = Utc::now();

    let section = match lower_all.rfind("models & quota") {
        Some(byte_idx) if cleaned.is_char_boundary(byte_idx) => &cleaned[byte_idx..],
        _ => cleaned.as_str(),
    };
    let lower_sec = section.to_ascii_lowercase();

    let tail_lower: String = cleaned
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(35)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase();

    let saw_interactive = lower_sec.contains("models & quota")
        || lower_all.contains("auto mode:")
        || lower_all.contains("? for shortcuts")
        || lower_all.contains("type your message");

    if !saw_interactive
        && (tail_lower.contains("not signed in")
            || tail_lower.contains("please sign in")
            || tail_lower.contains("launch the cli without arguments to sign in")
            || tail_lower.contains("not logged in"))
    {
        return ProbeOutcome::AuthRequired("AGY CLI 需要先完成登录授权".to_string());
    }

    let mut account_email: Option<String> = None;
    let mut plan_tier: Option<String> = None;
    let mut quota_groups: Vec<ModelQuotaGroup> = Vec::new();
    let mut bar_locked_5h: Vec<bool> = Vec::new();
    let mut bar_locked_weekly: Vec<bool> = Vec::new();
    let mut current_group_idx: Option<usize> = None;
    let mut current_bucket: Option<&'static str> = None;
    let mut pending_reset_5h: Option<String> = None;
    let mut pending_reset_weekly: Option<String> = None;

    for raw_line in section.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();

        if account_email.is_none() {
            if let Some(pos) = lower.find("account:") {
                let candidate = line[pos + "account:".len()..].trim();
                let (e, t) = parse_email_and_tier_segment(candidate);
                if e.is_some() {
                    account_email = e;
                }
                if plan_tier.is_none() && t.is_some() {
                    plan_tier = t;
                }
            }
        }

        let inner_header = strip_box_edges(line);
        let inner_lower = inner_header.to_ascii_lowercase();
        if (inner_lower == "gemini models"
            || inner_lower == "claude and gpt models"
            || (inner_header.chars().any(|c| c.is_ascii_alphabetic())
                && inner_header == inner_header.to_ascii_uppercase()
                && inner_lower.ends_with("models")))
            && !inner_lower.contains("models within")
            && !inner_lower.contains("models & quota")
        {
            let name = normalize_group_title(inner_header);
            if !quota_groups.iter().any(|g| g.group_name == name) {
                quota_groups.push(ModelQuotaGroup {
                    warmup_model: infer_warmup_model_for_group(&name),
                    group_name: name.clone(),
                    models_summary: String::new(),
                    five_hour: None,
                    weekly: None,
                });
                bar_locked_5h.push(false);
                bar_locked_weekly.push(false);
            }
            current_group_idx = quota_groups.iter().position(|g| g.group_name == name);
            current_bucket = None;
            pending_reset_5h = None;
            pending_reset_weekly = None;
            continue;
        }

        let Some(idx) = current_group_idx else {
            continue;
        };

        if let Some(pos) = lower.find("models within this group:") {
            let summary_part = strip_box_edges(&line[pos + "models within this group:".len()..]);
            if !summary_part.is_empty() {
                quota_groups[idx].models_summary = summary_part.to_string();
            }
            continue;
        }

        if lower.contains("weekly limit remaining") {
            current_bucket = Some("weekly");
            continue;
        }
        if lower.contains("five hour limit remaining") || lower.contains("5-hour limit remaining") {
            current_bucket = Some("5h");
            continue;
        }

        if let Some((pct, is_bar)) = extract_percent_from_bar_line(line) {
            match current_bucket {
                Some("weekly") => {
                    if bar_locked_weekly[idx] && !is_bar {
                        continue;
                    }
                    let b = quota_groups[idx].weekly.get_or_insert_with(|| QuotaBucketInfo {
                        id: format!("{}-weekly", idx),
                        label: "weekly".to_string(),
                        remaining_percent: pct,
                        reset_at: pending_reset_weekly.take(),
                        unstarted: pct >= 99.99,
                        window_duration_minutes: Some(10_080),
                    });
                    b.remaining_percent = pct;
                    b.unstarted = is_full_cycle_unstarted(
                        pct,
                        b.reset_at.as_deref(),
                        b.window_duration_minutes.unwrap_or(10_080),
                        now,
                        AGY_UNSTARTED_TOP_GRACE_SECS,
                    );
                    if is_bar {
                        bar_locked_weekly[idx] = true;
                    }
                }
                Some("5h") => {
                    if bar_locked_5h[idx] && !is_bar {
                        continue;
                    }
                    let b = quota_groups[idx].five_hour.get_or_insert_with(|| QuotaBucketInfo {
                        id: format!("{}-5h", idx),
                        label: "5h".to_string(),
                        remaining_percent: pct,
                        reset_at: pending_reset_5h.take(),
                        unstarted: pct >= 99.99,
                        window_duration_minutes: Some(300),
                    });
                    b.remaining_percent = pct;
                    b.unstarted = is_full_cycle_unstarted(
                        pct,
                        b.reset_at.as_deref(),
                        b.window_duration_minutes.unwrap_or(300),
                        now,
                        AGY_UNSTARTED_TOP_GRACE_SECS,
                    );
                    if is_bar {
                        bar_locked_5h[idx] = true;
                    }
                }
                _ => {}
            }
            continue;
        }

        if lower.contains("refreshes") || lower.contains("reset") {
            if let Some(reset_iso) = parse_refreshes_in_iso(line, now) {
                match current_bucket {
                    Some("weekly") => {
                        if let Some(ref mut b) = quota_groups[idx].weekly {
                            b.reset_at = Some(reset_iso);
                            b.unstarted = is_full_cycle_unstarted(
                                b.remaining_percent,
                                b.reset_at.as_deref(),
                                b.window_duration_minutes.unwrap_or(10_080),
                                now,
                                AGY_UNSTARTED_TOP_GRACE_SECS,
                            );
                        } else {
                            pending_reset_weekly = Some(reset_iso);
                        }
                    }
                    Some("5h") => {
                        if let Some(ref mut b) = quota_groups[idx].five_hour {
                            b.reset_at = Some(reset_iso);
                            b.unstarted = is_full_cycle_unstarted(
                                b.remaining_percent,
                                b.reset_at.as_deref(),
                                b.window_duration_minutes.unwrap_or(300),
                                now,
                                AGY_UNSTARTED_TOP_GRACE_SECS,
                            );
                        } else {
                            pending_reset_5h = Some(reset_iso);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let has_any_bucket = quota_groups
        .iter()
        .any(|g| g.five_hour.is_some() || g.weekly.is_some());
    if quota_groups.is_empty() || !has_any_bucket {
        let tail: String = cleaned
            .lines()
            .rev()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !is_box_border_line(l))
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return ProbeOutcome::Failed(if tail.is_empty() {
            "AGY `/usage` 探测超时或弹窗未渲染完成（未捕获到 Models & Quota 面板，已保留上次有效配额）".to_string()
        } else {
            tail.chars().take(160).collect()
        });
    }

    let (banner_email, banner_tier) = extract_agy_banner_identity(&cleaned);
    if account_email.is_none() {
        account_email = banner_email;
    }
    if plan_tier.is_none() {
        plan_tier = banner_tier;
    }

    let min_5h = quota_groups
        .iter()
        .filter_map(|g| g.five_hour.as_ref().map(|b| b.remaining_percent))
        .reduce(f64::min);
    let min_weekly = quota_groups
        .iter()
        .filter_map(|g| g.weekly.as_ref().map(|b| b.remaining_percent))
        .reduce(f64::min);

    let exhausted = is_all_groups_exhausted(&quota_groups);
    let blocking_reset_at = resolve_blocking_reset_at(&quota_groups, exhausted, now);

    let summary = quota_groups
        .iter()
        .map(|g| {
            let p5 = g
                .five_hour
                .as_ref()
                .map(|b| {
                    if b.unstarted {
                        format!("{:.2}%(未开窗)", b.remaining_percent)
                    } else {
                        format!("{:.2}%", b.remaining_percent)
                    }
                })
                .unwrap_or_else(|| "--".to_string());
            let pw = g
                .weekly
                .as_ref()
                .map(|b| format!("{:.2}%", b.remaining_percent))
                .unwrap_or_else(|| "--".to_string());
            format!("{}: 5h {} / 周 {}", g.group_name, p5, pw)
        })
        .collect::<Vec<_>>()
        .join(" | ");

    ProbeOutcome::UsageSnapshot {
        exhausted,
        remaining_percent: min_5h,
        weekly_remaining_percent: min_weekly,
        next_reset_at: blocking_reset_at,
        account_email,
        plan_tier,
        quota_groups,
        summary,
    }
}

fn parse_email_and_tier_segment(text: &str) -> (Option<String>, Option<String>) {
    let mut email = None;
    for tok in text.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_ascii_graphic() || c == ',');
        if clean.contains('@') && clean.contains('.') {
            email = Some(clean.to_string());
            break;
        }
    }
    let tier = email.as_deref().and_then(|em| {
        let after_email = text.find(em).map(|idx| &text[idx + em.len()..]).unwrap_or("");
        let open = after_email.find('(')?;
        let close_rel = after_email[open + 1..].find(')')?;
        let inner = after_email[open + 1..open + 1 + close_rel].trim();
        (!inner.is_empty()).then(|| inner.to_string())
    });
    (email, tier)
}

fn parse_standalone_tier_line(line: &str) -> Option<String> {
    let trimmed = strip_box_edges(line);
    if !(trimmed.starts_with('(') && trimmed.ends_with(')') && trimmed.len() >= 4) {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty()
        || inner.len() > 40
        || inner.starts_with(|c: char| c.is_ascii_digit())
        || !inner.chars().any(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let lower = inner.to_ascii_lowercase();
    const PLAN_KEYWORDS: &[&str] = &[
        "google ai",
        "ultra",
        "pro",
        "free",
        "plus",
        "team",
        "enterprise",
        "standard",
        "plan",
        "tier",
    ];
    if !PLAN_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return None;
    }
    Some(inner.to_string())
}

fn extract_agy_banner_identity(cleaned: &str) -> (Option<String>, Option<String>) {
    let lines: Vec<&str> = cleaned.lines().collect();
    let mut best_email = None;
    let mut best_tier = None;
    let mut saw_banner = false;
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("antigravity cli") {
            saw_banner = true;
            for candidate_line in lines.iter().skip(i).take(5) {
                let (e, t) = parse_email_and_tier_segment(candidate_line);
                if e.is_some() {
                    best_email = e;
                }
                if t.is_some() {
                    best_tier = t;
                }
            }
        }
        if saw_banner {
            if let Some(t) = parse_standalone_tier_line(line) {
                best_tier = Some(t);
            }
        }
    }
    (best_email, best_tier)
}

fn is_box_border_line(line: &str) -> bool {
    !line.is_empty()
        && line.chars().all(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '─' | '━' | '═' | '-' | '_' | '|' | '│' | '┌' | '┐' | '└' | '┘' | '├'
                        | '┤' | '┬' | '┴' | '┼' | '╭' | '╮' | '╰' | '╯'
                )
        })
}
