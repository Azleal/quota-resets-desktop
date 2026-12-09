use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::models::{AccountProfile, ModelQuotaGroup, ProviderId, QuotaBucketInfo, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
use super::{
    parse_json_lines_tail, round_two_decimals, sanitized_prompt, strip_ansi, CliInvocation,
    ProbeOutcome, ProbeSpec, ProbeTransport, ProviderAdapter, FIVE_HOUR_EXHAUSTED_PCT,
    UNSTARTED_RESET_GRACE_SECS, WEEKLY_EXHAUSTED_PCT,
};

pub struct CodexAdapter;

impl CodexAdapter {
    fn build_env(&self, account: &AccountProfile) -> Result<Vec<(String, String)>, String> {
        let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? else {
            return Err("Codex 账号缺少独立隔离目录，已阻止执行以防串号".to_string());
        };
        // 强制将 Codex OAuth 凭据写入当前账号专属 `$CODEX_HOME/auth.json`，避免多账号共用系统 Keyring 发生覆盖串号
        ensure_codex_file_credentials_store(&dir)?;
        let xdg_config = dir.join(".config");
        let xdg_data = dir.join(".local").join("share");
        let xdg_cache = dir.join(".cache");
        let xdg_state = dir.join(".local").join("state");
        for sub in [&xdg_config, &xdg_data, &xdg_cache, &xdg_state] {
            std::fs::create_dir_all(sub)
                .map_err(|e| format!("create isolated codex dir '{}': {e}", sub.display()))?;
        }
        Ok(vec![
            ("CODEX_HOME".to_string(), dir.to_string_lossy().into_owned()),
            ("XDG_CONFIG_HOME".to_string(), xdg_config.to_string_lossy().into_owned()),
            ("XDG_DATA_HOME".to_string(), xdg_data.to_string_lossy().into_owned()),
            ("XDG_CACHE_HOME".to_string(), xdg_cache.to_string_lossy().into_owned()),
            ("XDG_STATE_HOME".to_string(), xdg_state.to_string_lossy().into_owned()),
        ])
    }
}

/// 在账号专属 `$CODEX_HOME/config.toml` 顶层作用域内（首个 `[section]` 之前）确保设置 `cli_auth_credentials_store = "file"`。
fn ensure_codex_file_credentials_store(codex_home: &Path) -> Result<(), String> {
    let config_path = codex_home.join("config.toml");
    let existing = match std::fs::read_to_string(&config_path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(format!(
                "read codex config '{}': {err}",
                config_path.display()
            ));
        }
    };
    let had_bom = existing.starts_with('\u{FEFF}');
    let body = existing.strip_prefix('\u{FEFF}').unwrap_or(&existing);
    let mut lines: Vec<String> = body.lines().map(ToString::to_string).collect();
    let mut updated = false;
    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            // 到达首个 [section] 后停止扫描，防止匹配到段落内部同名字段却未覆盖顶层配置
            break;
        }
        if !trimmed.starts_with('#') {
            if let Some((key, _)) = trimmed.split_once('=') {
                if key.trim() == "cli_auth_credentials_store" {
                    *line = "cli_auth_credentials_store = \"file\"".to_string();
                    updated = true;
                    break;
                }
            }
        }
    }
    if !updated {
        lines.insert(0, "cli_auth_credentials_store = \"file\"".to_string());
    }
    let prefix = if had_bom { "\u{FEFF}" } else { "" };
    let next = format!("{prefix}{}\n", lines.join("\n").trim_end_matches('\n'));
    let tmp_path = codex_home.join(format!(
        ".config.toml.tmp.{}",
        crate::providers::isolation::generate_random_dir_token()
    ));
    std::fs::write(&tmp_path, next)
        .map_err(|e| format!("write codex config temp '{}': {e}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, &config_path)
        .map_err(|e| format!("commit codex config '{}': {e}", config_path.display()))
}

impl ProviderAdapter for CodexAdapter {
    fn provider_id(&self) -> ProviderId {
        ProviderId::Codex
    }

    fn supports_auto_warmup(&self) -> bool {
        true
    }

    fn isolation_env_var(&self) -> Option<&'static str> {
        Some("CODEX_HOME")
    }

    fn build_warmup_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        let env_vars = self.build_env(account)?;
        let prompt = sanitized_prompt(&account.prompt_text);
        Ok(CliInvocation {
            program: "codex".to_string(),
            args: vec![
                "exec".to_string(),
                "--skip-git-repo-check".to_string(),
                "-c".to_string(),
                "model_reasoning_effort=\"low\"".to_string(),
                "--json".to_string(),
                "--".to_string(),
                prompt,
            ],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn parse_warmup_usage(&self, stdout: &str) -> TokenUsage {
        let cleaned = strip_ansi(stdout);
        let events = parse_json_lines_tail(&cleaned);
        let completed: Vec<&Value> = events
            .iter()
            .filter(|v| {
                v.get("type").and_then(Value::as_str) == Some("turn.completed")
                    && v.get("usage").is_some()
            })
            .collect();
        let chosen: Vec<&Value> = if !completed.is_empty() {
            completed
        } else {
            events
                .iter()
                .rev()
                .find(|v| v.get("usage").is_some())
                .into_iter()
                .collect()
        };
        if chosen.is_empty() {
            return TokenUsage::default();
        }
        let mut total_in = 0_u64;
        let mut total_out = 0_u64;
        let mut total_sum = 0_u64;
        let mut has_in = false;
        let mut has_out = false;
        let mut cost_sum = 0_f64;
        let mut has_cost = false;
        for root in chosen {
            let Some(u) = root.get("usage") else {
                continue;
            };
            let input = u.get("input_tokens").and_then(Value::as_u64);
            let output = u.get("output_tokens").and_then(Value::as_u64);
            if let Some(i) = input {
                total_in += i;
                has_in = true;
            }
            if let Some(o) = output {
                total_out += o;
                has_out = true;
            }
            // OpenAI Codex `input_tokens` 已包含 `cached_input_tokens`，缺 total_tokens 时只累加 input + output 避免重复统计
            if let Some(t) = u
                .get("total_tokens")
                .and_then(Value::as_u64)
                .or_else(|| Some(input.unwrap_or(0) + output.unwrap_or(0)))
            {
                total_sum += t;
            }
            if let Some(c) = root.get("cost_usd").and_then(Value::as_f64) {
                cost_sum += c;
                has_cost = true;
            }
        }
        TokenUsage {
            input_tokens: has_in.then_some(total_in),
            output_tokens: has_out.then_some(total_out),
            total_tokens: (has_in || has_out || total_sum > 0).then_some(total_sum),
            cost_usd: has_cost.then_some(cost_sum),
        }
    }

    fn build_auth_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        let env_vars = self.build_env(account)?;
        Ok(CliInvocation {
            program: "codex".to_string(),
            args: vec!["login".to_string()],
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
        let payload = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"quota_resets_desktop","version":"0.2.0"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read","params":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"account/read","params":{}}"#,
            "\n"
        )
        .to_string();

        Ok(Some(ProbeSpec {
            invocation: CliInvocation {
                program: "codex".to_string(),
                args: vec![
                    "app-server".to_string(),
                    "--listen".to_string(),
                    "stdio://".to_string(),
                ],
                env_vars,
                cwd: sandbox_dir.to_path_buf(),
            },
            transport: ProbeTransport::StdinJsonRpc { payload },
        }))
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        parse_codex_rate_limits_ndjson(stdout)
    }
}

fn format_codex_plan_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "plus" => "ChatGPT Plus".to_string(),
        "pro" => "ChatGPT Pro".to_string(),
        "team" => "ChatGPT Team".to_string(),
        "enterprise" => "ChatGPT Enterprise".to_string(),
        "edu" => "ChatGPT Edu".to_string(),
        "free" => "ChatGPT Free".to_string(),
        other => other.to_string(),
    }
}

/// 解析 `codex app-server --listen stdio://` 返回的 `account/rateLimits/read` 与 `account/read` NDJSON 结果。
pub fn parse_codex_rate_limits_ndjson(stdout: &str) -> ProbeOutcome {
    let items = parse_json_lines_tail(stdout);
    let target = items
        .iter()
        .rev()
        .find(|v| v.get("id").and_then(Value::as_i64) == Some(2))
        .or_else(|| {
            items
                .iter()
                .rev()
                .find(|v| v.pointer("/result/rateLimits").is_some())
        });

    let account_msg = items
        .iter()
        .rev()
        .find(|v| v.get("id").and_then(Value::as_i64) == Some(3))
        .or_else(|| {
            items
                .iter()
                .rev()
                .find(|v| v.pointer("/result/account").is_some())
        });

    let account_email = account_msg
        .and_then(|m| m.pointer("/result/account/email"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let mut plan_tier = account_msg
        .and_then(|m| m.pointer("/result/account/planType"))
        .and_then(Value::as_str)
        .map(format_codex_plan_label);

    if account_msg
        .and_then(|m| m.pointer("/result/requiresOpenaiAuth"))
        .and_then(Value::as_bool)
        == Some(true)
        && account_email.is_none()
    {
        return ProbeOutcome::AuthRequired("Codex CLI 需要先完成登录授权".to_string());
    }

    let Some(msg) = target else {
        if super::classify_cli_failure(None, stdout, "") == super::FailureClass::AuthRequired {
            return ProbeOutcome::AuthRequired("Codex CLI 需要先完成登录授权".to_string());
        }
        return ProbeOutcome::Failed("Codex app-server 未返回 account/rateLimits/read 响应".to_string());
    };

    if let Some(err) = msg.get("error") {
        let err_msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Codex RPC error")
            .to_string();
        let lower = err_msg.to_ascii_lowercase();
        if lower.contains("unauthorized")
            || lower.contains("not logged in")
            || lower.contains("login required")
            || lower.contains("authentication required")
            || lower.contains("authentication failed")
        {
            return ProbeOutcome::AuthRequired(err_msg);
        }
        return ProbeOutcome::Failed(err_msg);
    }

    let Some(limits) = msg
        .pointer("/result/rateLimits")
        .or_else(|| msg.get("rateLimits"))
    else {
        return ProbeOutcome::Failed("Codex RPC 响应缺少 rateLimits 字段".to_string());
    };

    if plan_tier.is_none() {
        plan_tier = limits
            .get("planType")
            .and_then(Value::as_str)
            .map(format_codex_plan_label);
    }

    let primary = limits.get("primary");
    let secondary = limits.get("secondary");

    let primary_rem = primary.and_then(extract_codex_window_remaining);
    let secondary_rem = secondary.and_then(extract_codex_window_remaining);
    let next_reset_at = primary.and_then(extract_codex_reset_iso);
    let secondary_reset_at = secondary.and_then(extract_codex_reset_iso);

    let primary_window_mins = primary
        .and_then(extract_codex_window_duration_mins)
        .unwrap_or(300);
    let secondary_window_mins = secondary
        .and_then(extract_codex_window_duration_mins)
        .unwrap_or(10_080);
    let now = Utc::now();
    parse_codex_payload_with_now(
        primary_rem,
        secondary_rem,
        next_reset_at,
        secondary_reset_at,
        primary_window_mins,
        secondary_window_mins,
        account_email,
        plan_tier,
        now,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_codex_snapshot_at(
    primary_rem: Option<f64>,
    secondary_rem: Option<f64>,
    next_reset_at: Option<String>,
    secondary_reset_at: Option<String>,
    primary_window_mins: u32,
    secondary_window_mins: u32,
    account_email: Option<String>,
    plan_tier: Option<String>,
    now: DateTime<Utc>,
) -> ProbeOutcome {
    parse_codex_payload_with_now(
        primary_rem,
        secondary_rem,
        next_reset_at,
        secondary_reset_at,
        primary_window_mins,
        secondary_window_mins,
        account_email,
        plan_tier,
        now,
    )
}

/// 判断 Codex 主限流池是否处于未开窗状态：
/// OpenAI `account/rateLimits/read` 在 0% 已用时往往返回动态顺延的 `resetsAt ≈ now + windowDurationMins`；
/// 判定 Codex 桶是否仍处于“未开窗/待激活”状态：
/// - `reset_at` 为空、或距当前时间在 `UNSTARTED_RESET_GRACE_SECS`（30s）以内；
/// - 或剩余时间贴近完整周期（`now + windowDurationMins` 的 ±30s 内，覆盖 Codex Free 滑动 `resetsAt`）且未消耗。
pub fn is_codex_bucket_unstarted(
    remaining_percent: f64,
    reset_at: Option<&str>,
    window_mins: u32,
    now: DateTime<Utc>,
) -> bool {
    if remaining_percent < 99.99 {
        return false;
    }
    let Some(iso) = reset_at else {
        return true;
    };
    let Some(reset_dt) = DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
    else {
        return false;
    };
    let window_secs = i64::from(window_mins.max(1)) * 60;
    let remaining_secs = (reset_dt - now).num_seconds();
    if remaining_secs <= UNSTARTED_RESET_GRACE_SECS
        || (window_secs - UNSTARTED_RESET_GRACE_SECS..=window_secs + UNSTARTED_RESET_GRACE_SECS)
            .contains(&remaining_secs)
    {
        return true;
    }
    // 兼容按自然月长度（28/29/31 天）动态下发的月度 Free 周期
    if window_mins >= 28 * 1440 {
        for days in [28_i64, 29, 30, 31] {
            let span = days * 86_400;
            if (span - UNSTARTED_RESET_GRACE_SECS..=span + UNSTARTED_RESET_GRACE_SECS)
                .contains(&remaining_secs)
            {
                return true;
            }
        }
    }
    false
}

fn format_window_summary_label(mins: u32) -> String {
    if mins >= 28 * 1440 {
        "30d".to_string()
    } else if mins >= 1440 {
        format!("{}d", (mins + 720) / 1440)
    } else {
        format!("{}h", (mins + 30) / 60)
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_codex_payload_with_now(
    primary_rem: Option<f64>,
    secondary_rem: Option<f64>,
    next_reset_at: Option<String>,
    secondary_reset_at: Option<String>,
    primary_window_mins: u32,
    secondary_window_mins: u32,
    account_email: Option<String>,
    plan_tier: Option<String>,
    now: DateTime<Utc>,
) -> ProbeOutcome {
    let weekly_depleted = secondary_rem.is_some_and(|w| w <= WEEKLY_EXHAUSTED_PCT);
    let primary_depleted = primary_rem.is_some_and(|p| p <= FIVE_HOUR_EXHAUSTED_PCT);
    let exhausted = primary_depleted || weekly_depleted;
    let blocking_reset = if weekly_depleted {
        secondary_reset_at.clone().or_else(|| next_reset_at.clone())
    } else {
        next_reset_at.clone()
    };
    let primary_tag = format_window_summary_label(primary_window_mins);
    let primary_unstarted = primary_rem.is_some_and(|rem| {
        is_codex_bucket_unstarted(rem, next_reset_at.as_deref(), primary_window_mins, now)
    });
    let summary = match (primary_rem, secondary_rem) {
        (Some(p), Some(s)) if primary_unstarted => {
            format!("{primary_tag} 剩余 {p:.2}%(未开窗) · 周剩余 {s:.2}%")
        }
        (Some(p), Some(s)) => format!("{primary_tag} 剩余 {p:.2}% · 周剩余 {s:.2}%"),
        (Some(p), None) if primary_unstarted => format!("{primary_tag} 剩余 {p:.2}%(未开窗)"),
        (Some(p), None) => format!("{primary_tag} 剩余 {p:.2}%"),
        (None, Some(s)) => format!("周剩余 {s:.2}%"),
        (None, None) => "已读取 Codex rateLimits".to_string(),
    };

    let group = ModelQuotaGroup {
        group_name: "Codex Models".to_string(),
        models_summary: "GPT Codex Series".to_string(),
        warmup_model: None,
        five_hour: primary_rem.map(|rem| QuotaBucketInfo {
            id: "codex-5h".to_string(),
            label: primary_tag.clone(),
            remaining_percent: rem,
            reset_at: next_reset_at.clone(),
            unstarted: primary_unstarted,
            window_duration_minutes: Some(primary_window_mins),
        }),
        weekly: secondary_rem.map(|rem| QuotaBucketInfo {
            id: "codex-weekly".to_string(),
            label: "weekly".to_string(),
            remaining_percent: rem,
            reset_at: secondary_reset_at.clone(),
            unstarted: is_codex_bucket_unstarted(
                rem,
                secondary_reset_at.as_deref(),
                secondary_window_mins,
                now,
            ),
            window_duration_minutes: Some(secondary_window_mins),
        }),
    };

    ProbeOutcome::UsageSnapshot {
        exhausted,
        remaining_percent: primary_rem,
        weekly_remaining_percent: secondary_rem,
        next_reset_at: blocking_reset,
        account_email,
        plan_tier,
        quota_groups: vec![group],
        summary,
    }
}

fn extract_codex_window_duration_mins(window: &Value) -> Option<u32> {
    window
        .get("windowDurationMins")
        .or_else(|| window.get("window_duration_mins"))
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v > 0)
}

fn extract_codex_window_remaining(window: &Value) -> Option<f64> {
    if let Some(rem) = window
        .get("remainingPercent")
        .or_else(|| window.get("remaining_percent"))
        .and_then(Value::as_f64)
    {
        return Some(round_two_decimals(rem.clamp(0.0, 100.0)));
    }
    window
        .get("usedPercent")
        .or_else(|| window.get("used_percent"))
        .and_then(Value::as_f64)
        .map(|used| round_two_decimals((100.0 - used.clamp(0.0, 100.0)).clamp(0.0, 100.0)))
}

fn extract_codex_reset_iso(window: &Value) -> Option<String> {
    let raw = window
        .get("resetsAt")
        .or_else(|| window.get("resets_at"))?;
    if let Some(s) = raw.as_str() {
        return DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.with_timezone(&Utc).to_rfc3339());
    }
    let ts = raw.as_i64()?;
    let secs = if ts > 10_000_000_000 { ts / 1000 } else { ts };
    if secs <= 86_400 {
        return None;
    }
    DateTime::from_timestamp(secs, 0).map(|dt| dt.to_rfc3339())
}
