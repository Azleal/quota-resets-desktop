pub mod agy;
pub mod claude;
pub mod codex;
pub mod grok;
pub mod isolation;

use std::path::{Path, PathBuf};

use crate::models::{AccountProfile, ModelQuotaGroup, ProviderId, TokenUsage};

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
    if cleaned.starts_with('-') {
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
        || combined.contains("quota")
        || combined.contains("usage limit")
        || combined.contains("429")
        || combined.contains("exhausted")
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

pub fn round_one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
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
