use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

use crate::models::{AccountProfile, ModelQuotaGroup, ProviderId, QuotaBucketInfo, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
use super::{
    is_all_groups_exhausted, parse_json_lines_tail, resolve_blocking_reset_at, round_two_decimals,
    sanitized_prompt, strip_ansi, CliInvocation, ProbeOutcome, ProbeSpec, ProbeTransport,
    ProviderAdapter,
};

pub struct AgyAdapter;

fn is_safe_model_id(raw: &str) -> bool {
    !raw.is_empty()
        && !raw.starts_with('-')
        && raw.len() <= 80
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

impl AgyAdapter {
    fn build_env(&self, account: &AccountProfile, sandbox_dir: &Path) -> Result<Vec<(String, String)>, String> {
        let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? else {
            return Err("AGY 账号缺少独立隔离目录，已阻止执行以防串号".to_string());
        };
        let dir_str = dir.to_string_lossy().into_owned();
        let xdg_config = dir.join(".config");
        let xdg_data = dir.join(".local").join("share");
        let xdg_cache = dir.join(".cache");
        let gemini_dir = dir.join(".gemini");
        let app_data_dir = gemini_dir.join("antigravity-cli");
        let appdata_roaming = dir.join("AppData").join("Roaming");
        let appdata_local = dir.join("AppData").join("Local");
        for sub in [
            &xdg_config,
            &xdg_data,
            &xdg_cache,
            &gemini_dir,
            &app_data_dir,
            &appdata_roaming,
            &appdata_local,
        ] {
            let _ = std::fs::create_dir_all(sub);
        }
        ensure_agy_profile_initialized(&app_data_dir, sandbox_dir);
        Ok(vec![
            ("HOME".to_string(), dir_str.clone()),
            ("USERPROFILE".to_string(), dir_str),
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
            (
                "ANTIGRAVITY_GEMINI_DIR".to_string(),
                gemini_dir.to_string_lossy().into_owned(),
            ),
            (
                "ANTIGRAVITY_APP_DATA_DIR".to_string(),
                app_data_dir.to_string_lossy().into_owned(),
            ),
            (
                "APPDATA".to_string(),
                appdata_roaming.to_string_lossy().into_owned(),
            ),
            (
                "LOCALAPPDATA".to_string(),
                appdata_local.to_string_lossy().into_owned(),
            ),
            // 强制 AGY 使用文件凭据存储，禁止多个账号共用并覆盖 macOS Keychain 全局条目
            (
                "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
                "1".to_string(),
            ),
        ])
    }
}

/// 预初始化独立 AGY 账号目录的本地引导完成标记与沙盒工作区信任，减少重复引导交互。
fn ensure_agy_profile_initialized(app_data_dir: &Path, sandbox_dir: &Path) {
    let cache_dir = app_data_dir.join("cache");
    let _ = std::fs::create_dir_all(&cache_dir);
    let onboarding_path = cache_dir.join("onboarding.json");
    if !onboarding_path.exists() {
        let _ = std::fs::write(
            &onboarding_path,
            "{\"consumerOnboardingComplete\":true,\"enterpriseOnboardingComplete\":false,\"onboardingComplete\":true}\n",
        );
    }

    let jetski_path = app_data_dir.join("jetski_state.pbtxt");
    if !jetski_path.exists() {
        let _ = std::fs::write(
            &jetski_path,
            concat!(
                "post_onboarding: {\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_MANAGER_WELCOME\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_USAGE_MODE\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_AGENT_CONFIGURATION\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_ADD_WORKSPACE\n",
                "}\n",
            ),
        );
    }

    let settings_path = app_data_dir.join("settings.json");
    let ws_str = sandbox_dir.to_string_lossy().into_owned();
    if let Ok(raw) = std::fs::read_to_string(&settings_path) {
        if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
            if let Some(obj) = val.as_object_mut() {
                let mut dirty = false;
                if !obj.contains_key("allowNonWorkspaceAccess") {
                    obj.insert("allowNonWorkspaceAccess".to_string(), Value::Bool(true));
                    dirty = true;
                }
                if !obj.contains_key("model") {
                    obj.insert(
                        "model".to_string(),
                        Value::String("Gemini 4 Hydrogen (Low)".to_string()),
                    );
                    dirty = true;
                }
                let arr = obj
                    .entry("trustedWorkspaces".to_string())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Some(list) = arr.as_array_mut() {
                    if !list.iter().any(|v| v.as_str() == Some(ws_str.as_str())) {
                        list.push(Value::String(ws_str));
                        dirty = true;
                    }
                }
                if dirty {
                    if let Ok(next) = serde_json::to_string_pretty(&val) {
                        let _ = std::fs::write(&settings_path, format!("{next}\n"));
                    }
                }
            }
        }
    } else {
        let initial = serde_json::json!({
            "allowNonWorkspaceAccess": true,
            "model": "Gemini 4 Hydrogen (Low)",
            "trustedWorkspaces": [ws_str],
        });
        if let Ok(next) = serde_json::to_string_pretty(&initial) {
            let _ = std::fs::write(&settings_path, format!("{next}\n"));
        }
    }
}

fn infer_warmup_model_for_group(group_name: &str) -> Option<String> {
    let lower = group_name.to_ascii_lowercase();
    if lower.contains("claude") || lower.contains("gpt") || lower.contains("3p") {
        Some("claude-sonnet-5-5-low".to_string())
    } else {
        Some("gemini-4-hydrogen-low".to_string())
    }
}

fn parse_refreshes_in_iso(line: &str, now: DateTime<Utc>) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let idx = lower.find("in ")?;
    let mut total_secs: i64 = 0;
    for part in lower[idx + 3..].split_whitespace() {
        let token = part.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if let Some(d) = token.strip_suffix('d') {
            if let Ok(v) = d.parse::<i64>() {
                total_secs += v * 86_400;
            }
        } else if let Some(h) = token.strip_suffix('h') {
            if let Ok(v) = h.parse::<i64>() {
                total_secs += v * 3_600;
            }
        } else if let Some(m) = token.strip_suffix('m') {
            if let Ok(v) = m.parse::<i64>() {
                total_secs += v * 60;
            }
        } else if let Some(s) = token.strip_suffix('s') {
            if let Ok(v) = s.parse::<i64>() {
                total_secs += v;
            }
        }
    }
    if total_secs > 0 {
        Some((now + Duration::seconds(total_secs)).to_rfc3339())
    } else {
        None
    }
}

fn extract_percent_from_bar_line(line: &str) -> Option<(f64, bool)> {
    let pct_idx = line.find('%')?;
    let prefix = line[..pct_idx].trim_end();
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
    let is_bar = (line.contains('[') && line.contains(']'))
        || line.contains('█')
        || line.contains('░');
    Some((round_two_decimals(val.clamp(0.0, 100.0)), is_bar))
}

fn normalize_group_title(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "gemini models" {
        "Gemini Models".to_string()
    } else if lower == "claude and gpt models" {
        "Claude and GPT models".to_string()
    } else {
        raw.trim().to_string()
    }
}

impl ProviderAdapter for AgyAdapter {
    fn provider_id(&self) -> ProviderId {
        ProviderId::Agy
    }

    fn supports_auto_warmup(&self) -> bool {
        true
    }

    fn isolation_env_var(&self) -> Option<&'static str> {
        Some("HOME (Isolated AGY Profile)")
    }

    fn build_warmup_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        self.build_warmup_command_for_model(account, sandbox_dir, None)
    }

    fn build_warmup_command_for_model(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
        model: Option<&str>,
    ) -> Result<CliInvocation, String> {
        let env_vars = self.build_env(account, sandbox_dir)?;
        let prompt = sanitized_prompt(&account.prompt_text);
        let resolved_model = model
            .map(str::trim)
            .filter(|m| is_safe_model_id(m))
            .unwrap_or("gemini-4-hydrogen-low");
        let mut args = vec![
            "-p".to_string(),
            prompt,
            "--disable-slash-commands".to_string(),
            "--effort".to_string(),
            "low".to_string(),
            "--model".to_string(),
            resolved_model.to_string(),
            "--output-format".to_string(),
            "json".to_string(),
            "--print-timeout".to_string(),
            "20s".to_string(),
        ];
        let _ = &mut args;

        Ok(CliInvocation {
            program: "agy".to_string(),
            args,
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
        let u = root.get("usage");
        let input = u.and_then(|obj| obj.get("input_tokens")).and_then(Value::as_u64);
        let output = u.and_then(|obj| obj.get("output_tokens")).and_then(Value::as_u64);
        let thinking = u
            .and_then(|obj| obj.get("thinking_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_read = u
            .and_then(|obj| obj.get("cache_read_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total = u
            .and_then(|obj| obj.get("total_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| match (input, output) {
                (Some(i), Some(o)) => Some(i + o + thinking + cache_read),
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
            program: "agy".to_string(),
            args: vec![
                "--model".to_string(),
                "gemini-4-hydrogen-low".to_string(),
                "--effort".to_string(),
                "low".to_string(),
            ],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn build_probe_spec(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<Option<ProbeSpec>, String> {
        let env_vars = self.build_env(account, sandbox_dir)?;
        // 严格通过交互式已登录 `agy` TUI 内部发起 `/usage` 获取真实账号邮箱与全部模型分档配额，不传 CLI 查询参数
        Ok(Some(ProbeSpec {
            invocation: CliInvocation {
                program: "agy".to_string(),
                args: vec![],
                env_vars,
                cwd: sandbox_dir.to_path_buf(),
            },
            transport: ProbeTransport::PtySlashCommand {
                pre_command: Some("/clear\r".to_string()),
                command: "/usage\r".to_string(),
            },
        }))
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        parse_agy_usage_screen(stdout)
    }
}

/// 解析交互式 `agy` TUI 内 `/usage` (`Models & Quota`) 屏幕输出，提取真实账号邮箱与各模型分档 5h/周限配额。
pub fn parse_agy_usage_screen(raw: &str) -> ProbeOutcome {
    let cleaned = strip_ansi(raw);
    let lower_all = cleaned.to_ascii_lowercase();
    let now = Utc::now();

    // 定位最后一次渲染的 Models & Quota 模态框内容，避免启动早期瞬态加载帧干扰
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
    let mut current_bucket: Option<&'static str> = None; // "5h" | "weekly"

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

        // 识别分组标题行，例如 "GEMINI MODELS" / "CLAUDE AND GPT MODELS"
        if (lower == "gemini models"
            || lower == "claude and gpt models"
            || (line.chars().any(|c| c.is_ascii_alphabetic())
                && line == line.to_ascii_uppercase()
                && lower.ends_with("models")))
            && !lower.contains("models within")
            && !lower.contains("models & quota")
        {
            let name = normalize_group_title(line);
            if !quota_groups.iter().any(|g| g.group_name == name) {
                quota_groups.push(ModelQuotaGroup {
                    warmup_model: infer_warmup_model_for_group(&name),
                    group_name: name,
                    models_summary: String::new(),
                    five_hour: None,
                    weekly: None,
                });
                bar_locked_5h.push(false);
                bar_locked_weekly.push(false);
            }
            current_group_idx = quota_groups
                .iter()
                .position(|g| g.group_name == normalize_group_title(line));
            current_bucket = None;
            continue;
        }

        let Some(idx) = current_group_idx else {
            continue;
        };

        if let Some(pos) = lower.find("models within this group:") {
            let summary_part = line[pos + "models within this group:".len()..].trim();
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
                        reset_at: None,
                        unstarted: false,
                        window_duration_minutes: Some(10_080),
                    });
                    b.remaining_percent = pct;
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
                        reset_at: None,
                        unstarted: pct >= 99.99,
                        window_duration_minutes: Some(300),
                    });
                    b.remaining_percent = pct;
                    b.unstarted = pct >= 99.99 && b.reset_at.is_none();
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
                        }
                    }
                    Some("5h") => {
                        if let Some(ref mut b) = quota_groups[idx].five_hour {
                            b.reset_at = Some(reset_iso);
                            b.unstarted = false;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if quota_groups.is_empty() {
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

    // 从顶部 `Antigravity CLI` / `/clear` 横幅补齐用户邮箱与订阅档位（例如 `user@example.com (Google AI Ultra)`）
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

/// 解析形如 `user@example.com (Google AI Ultra)` 的行文本，仅在同含邮箱时提取括号内订阅档位，返回 `(email, plan_tier)`。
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
    let trimmed = line.trim();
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
    const IGNORED: &[&str] = &[
        "high", "low", "medium", "auto", "xhigh", "shift+tab", "esc", "lines", "scroll", "ctrl",
        "pgup", "pgdown", "optional",
    ];
    if IGNORED.iter().any(|k| lower == *k || lower.contains(k)) {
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
        // Ink TUI 在 `/clear` 或 `/usage` 打开后会用相对光标跳转 `\x1b[6A\x1b[34C (Google AI Ultra)` 异步补绘档位，
        // 在仅追加的清洗文本里它往往位于 `Models & Quota` 之后，因此不能提前 break。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_agy_border_only_screen_returns_clear_diagnostic() {
        let raw = "\n────────────────────────────────────────\n  \n────────────────────────────────────────\n";
        match parse_agy_usage_screen(raw) {
            ProbeOutcome::Failed(msg) => {
                assert!(msg.contains("Models & Quota"), "unexpected msg: {msg}");
                assert!(!msg.contains('─'), "should strip border noise: {msg}");
            }
            other => panic!("expected Failed, got {other:?}"),
        }
    }

    #[test]
    fn agy_initializes_lowest_model_and_enforces_low_effort_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let iso = tmp.path().join("iso");
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(&iso).unwrap();
        std::fs::create_dir_all(&ws).unwrap();

        let acc = AccountProfile {
            id: "agy-t".to_string(),
            provider_id: ProviderId::Agy,
            alias: "t".to_string(),
            isolation_dir: iso.to_string_lossy().into_owned(),
            workspace_dir: Some(ws.to_string_lossy().into_owned()),
            account_email: None,
            plan_tier: None,
            quota_groups: vec![],
            template_id: None,
            trigger_mode: crate::models::TriggerMode::Auto,
            template: crate::models::StrategyTemplate::AlwaysRolling,
            active_start_hhmm: "00:00".to_string(),
            active_end_hhmm: "23:59".to_string(),
            weekdays_only: false,
            scheduled_times: vec![],
            window_duration_minutes: 300,
            prompt_text: ".".to_string(),
            window_started_at: None,
            next_reset_at: None,
            exhausted: false,
            remaining_percent: None,
            weekly_remaining_percent: None,
            session_healthy: true,
            circuit_broken: false,
            circuit_reason: None,
            last_warmup_at: None,
            last_probe_at: None,
        };
        let adapter = AgyAdapter;
        let auth_cmd = adapter.build_auth_command(&acc, &ws).unwrap();
        assert!(auth_cmd.args.windows(2).any(|w| w == ["--model", "gemini-4-hydrogen-low"]));
        assert!(auth_cmd.args.windows(2).any(|w| w == ["--effort", "low"]));

        let warmup_cmd = adapter.build_warmup_command(&acc, &ws).unwrap();
        assert!(warmup_cmd.args.windows(2).any(|w| w == ["--model", "gemini-4-hydrogen-low"]));
        assert!(warmup_cmd.args.windows(2).any(|w| w == ["--effort", "low"]));

        let settings_raw = std::fs::read_to_string(iso.join(".gemini/antigravity-cli/settings.json")).unwrap();
        assert!(settings_raw.contains("\"Gemini 4 Hydrogen (Low)\""));
        assert_eq!(infer_warmup_model_for_group("Gemini Models").as_deref(), Some("gemini-4-hydrogen-low"));
        assert_eq!(infer_warmup_model_for_group("Claude and GPT models").as_deref(), Some("claude-sonnet-5-5-low"));
    }
}
