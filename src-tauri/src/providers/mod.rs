pub mod agy;
pub mod claude;
pub mod codex;
pub mod grok;
pub mod isolation;

use std::path::{Path, PathBuf};

use crate::models::{AccountProfile, ProviderId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliInvocation {
    pub program: String,
    pub args: Vec<String>,
    pub env_vars: Vec<(String, String)>,
    pub cwd: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    UsageJson { exhausted: bool, summary: String },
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
    fn isolation_env_var(&self) -> Option<&'static str>;
    fn build_warmup_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<CliInvocation, String>;
    fn build_probe_command(
        &self,
        _account: &AccountProfile,
        _sandbox_dir: &Path,
    ) -> Result<Option<CliInvocation>, String> {
        Ok(None)
    }
    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        if stdout.trim().is_empty() {
            ProbeOutcome::Unsupported
        } else {
            ProbeOutcome::UsageJson {
                exhausted: false,
                summary: stdout.trim().chars().take(160).collect(),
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
        || combined.contains("authentication")
        || combined.contains("login required")
        || combined.contains("401")
        || combined.contains("403")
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
