pub mod agy;
pub mod agy_parser;
pub mod claude;
pub mod codex;
pub mod grok;
pub mod isolation;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::models::{AccountProfile, ModelQuotaGroup, ProviderId, QuotaBucketInfo, TokenUsage};

pub const FIVE_HOUR_EXHAUSTED_PCT: f64 = 0.1;
pub const WEEKLY_EXHAUSTED_PCT: f64 = 0.5;
/// 距离重置时间不足此阈值（或与完整周期偏差在此范围内）且满额时，视为未开窗/待激活
pub const UNSTARTED_RESET_GRACE_SECS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliInvocation {
    pub program: String,
    pub args: Vec<String>,
    pub env_vars: Vec<(String, String)>,
    pub cwd: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeTransport {
    Argv,
    StdinJsonRpc {
        payload: String,
    },
    PtySlashCommand {
        pre_command: Option<String>,
        command: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeSpec {
    pub invocation: CliInvocation,
    pub transport: ProbeTransport,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProbeOutcome {
    UsageSnapshot {
        exhausted: bool,
        remaining_percent: Option<f64>,
        weekly_remaining_percent: Option<f64>,
        next_reset_at: Option<String>,
        account_email: Option<String>,
        plan_tier: Option<String>,
        quota_groups: Vec<ModelQuotaGroup>,
        summary: String,
    },
    Unsupported,
    AuthRequired(String),
    RateLimited(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureClass {
    AuthRequired,
    RateLimited,
    Transient,
}

pub trait ProviderAdapter: Send + Sync {
    fn provider_id(&self) -> ProviderId;
    fn supports_auto_warmup(&self) -> bool;
    fn supports_auth_shell(&self) -> bool {
        true
    }
    fn isolation_env_var(&self) -> Option<&'static str>;

    fn build_warmup_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String>;

    fn build_warmup_command_for_model(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
        _model: Option<&str>,
    ) -> Result<CliInvocation, String> {
        self.build_warmup_command(account, sandbox_dir)
    }

    fn parse_warmup_usage(&self, _stdout: &str) -> TokenUsage {
        TokenUsage::default()
    }

    fn build_auth_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String>;

    fn build_identity_command(
        &self,
        _account: &AccountProfile,
        _sandbox_dir: &Path,
    ) -> Result<Option<CliInvocation>, String> {
        Ok(None)
    }

    fn parse_identity_stdout(&self, _stdout: &str) -> (Option<String>, Option<String>) {
        (None, None)
    }

    fn build_probe_spec(
        &self,
        _account: &AccountProfile,
        _sandbox_dir: &Path,
    ) -> Result<Option<ProbeSpec>, String> {
        Ok(None)
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        let cleaned = strip_ansi(stdout);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            ProbeOutcome::Unsupported
        } else {
            ProbeOutcome::UsageSnapshot {
                exhausted: false,
                remaining_percent: None,
                weekly_remaining_percent: None,
                next_reset_at: None,
                account_email: None,
                plan_tier: None,
                quota_groups: Vec::new(),
                summary: trimmed.chars().take(160).collect(),
            }
        }
    }
}

pub fn get_adapter(id: ProviderId) -> Box<dyn ProviderAdapter> {
    match id {
        ProviderId::Claude => Box::new(claude::ClaudeAdapter),
        ProviderId::Codex => Box::new(codex::CodexAdapter),
        ProviderId::Agy => Box::new(agy::AgyAdapter),
        ProviderId::Grok => Box::new(grok::GrokAdapter),
    }
}

pub fn sanitized_prompt(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect();
    if cleaned.is_empty() {
        return ".".to_string();
    }
    if cleaned.starts_with('-') || cleaned.starts_with('/') {
        return format!("ok: {cleaned}");
    }
    cleaned
}

pub fn classify_cli_failure(exit_code: Option<i32>, stdout: &str, stderr: &str) -> FailureClass {
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if combined.contains("not logged in")
        || combined.contains("unauthorized")
        || combined.contains("authentication required")
        || combined.contains("authentication failed")
        || combined.contains("invalid authentication")
        || combined.contains("login required")
        || combined.contains("please run /login")
        || combined.contains("please log in")
        || combined.contains("http 401")
        || combined.contains("status 401")
        || combined.contains("status: 401")
        || combined.contains("401 unauthorized")
        || combined.contains("http 403")
        || combined.contains("status 403")
        || combined.contains("403 forbidden")
        || combined.contains("expired token")
    {
        return FailureClass::AuthRequired;
    }
    if combined.contains("rate limit")
        || combined.contains("rate_limit")
        || combined.contains("usage limit")
        || combined.contains("quota exceeded")
        || combined.contains("quota exhausted")
        || combined.contains("out of quota")
        || combined.contains("quota limit")
        || combined.contains("insufficient quota")
        || combined.contains("too many requests")
        || combined.contains("http 429")
        || combined.contains("status 429")
        || combined.contains("status: 429")
        || combined.contains("429 too many")
        || combined.contains("exhausted")
        || exit_code == Some(429)
    {
        return FailureClass::RateLimited;
    }
    if exit_code == Some(401) || exit_code == Some(403) {
        return FailureClass::AuthRequired;
    }
    FailureClass::Transient
}

/// 剥离终端 ANSI/OSC/VT 控制转义序列并规整换行，供 `/usage` 屏幕文本与 CLI 输出解析使用。
pub fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    let mut final_cmd = None;
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            final_cmd = Some(c);
                            break;
                        }
                    }
                    match final_cmd {
                        Some('C') | Some('G') => out.push(' '),
                        Some('H') | Some('f') if !out.ends_with('\n') => out.push('\n'),
                        _ => {}
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some('(' | ')') => {
                    chars.next();
                    chars.next();
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch == '\r' {
            if chars.peek() != Some(&'\n') {
                out.push('\n');
            }
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

pub fn round_two_decimals(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn is_group_quota_exhausted(
    five_hour: Option<&QuotaBucketInfo>,
    weekly: Option<&QuotaBucketInfo>,
) -> bool {
    five_hour.is_some_and(|b| b.remaining_percent <= FIVE_HOUR_EXHAUSTED_PCT)
        || weekly.is_some_and(|b| b.remaining_percent <= WEEKLY_EXHAUSTED_PCT)
}

pub fn is_all_groups_exhausted(groups: &[ModelQuotaGroup]) -> bool {
    let mut with_buckets = groups
        .iter()
        .filter(|g| g.five_hour.is_some() || g.weekly.is_some())
        .peekable();
    with_buckets.peek().is_some()
        && with_buckets.all(|g| is_group_quota_exhausted(g.five_hour.as_ref(), g.weekly.as_ref()))
}

/// 当账号全部模型组均已耗尽时，优先按真正的阻塞配额（周限用尽则取 weekly reset，否则取 5h reset）推导恢复时刻。
pub fn resolve_blocking_reset_at(
    groups: &[ModelQuotaGroup],
    all_exhausted: bool,
    now: DateTime<Utc>,
) -> Option<String> {
    let parse_future = |iso: Option<&str>| {
        iso.and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .filter(|dt| *dt > now)
    };

    if all_exhausted {
        let blocking = groups
            .iter()
            .filter_map(|g| {
                let w_depleted = g
                    .weekly
                    .as_ref()
                    .is_some_and(|w| w.remaining_percent <= WEEKLY_EXHAUSTED_PCT);
                let iso = if w_depleted {
                    g.weekly
                        .as_ref()
                        .and_then(|w| w.reset_at.as_deref())
                        .or_else(|| g.five_hour.as_ref().and_then(|f| f.reset_at.as_deref()))
                } else {
                    g.five_hour.as_ref().and_then(|f| f.reset_at.as_deref())
                };
                parse_future(iso)
            })
            .min();
        if let Some(dt) = blocking {
            return Some(dt.to_rfc3339());
        }
    }

    groups
        .iter()
        .filter(|g| {
            !g.weekly
                .as_ref()
                .is_some_and(|w| w.remaining_percent <= WEEKLY_EXHAUSTED_PCT)
        })
        .filter_map(|g| parse_future(g.five_hour.as_ref()?.reset_at.as_deref()))
        .min()
        .or_else(|| {
            groups
                .iter()
                .filter_map(|g| parse_future(g.five_hour.as_ref()?.reset_at.as_deref()))
                .min()
        })
        .map(|dt| dt.to_rfc3339())
}

pub fn parse_json_lines_tail(raw: &str) -> Vec<serde_json::Value> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                serde_json::from_str::<serde_json::Value>(trimmed).ok()
            } else {
                None
            }
        })
        .collect()
}
