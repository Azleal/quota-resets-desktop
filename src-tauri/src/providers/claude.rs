use std::path::Path;

use serde_json::Value;

use crate::models::{AccountProfile, ProviderId, TokenUsage};

use super::isolation::ensure_profile_dir_exists;
pub use super::claude_parser::parse_claude_usage_screen;
use super::claude_parser::format_subscription_label;
use super::{
    parse_json_lines_tail, sanitized_prompt, CliInvocation, ProbeOutcome, ProbeSpec,
    ProbeTransport, ProviderAdapter,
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
        ensure_claude_sandbox_trusted(&dir, sandbox_dir)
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

