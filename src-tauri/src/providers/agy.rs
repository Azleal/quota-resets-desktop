use std::path::Path;

use serde_json::Value;

use crate::models::{AccountProfile, ProviderId};

use super::isolation::ensure_profile_dir_exists;
use super::{sanitized_prompt, CliInvocation, ProbeOutcome, ProviderAdapter};

pub struct AgyAdapter;

impl AgyAdapter {
    fn build_env_and_args(&self, account: &AccountProfile) -> Result<(Vec<(String, String)>, Vec<String>), String> {
        let mut env_vars = Vec::new();
        if let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? {
            // 为 AGY 跨平台（macOS + Windows）注入隔离主目录环境变量，避免不同账号覆盖默认凭证目录
            let dir_str = dir.to_string_lossy().into_owned();
            env_vars.push(("HOME".to_string(), dir_str.clone()));
            env_vars.push(("USERPROFILE".to_string(), dir_str));
            let appdata_roaming = dir.join("AppData").join("Roaming");
            let appdata_local = dir.join("AppData").join("Local");
            let _ = std::fs::create_dir_all(&appdata_roaming);
            let _ = std::fs::create_dir_all(&appdata_local);
            env_vars.push(("APPDATA".to_string(), appdata_roaming.to_string_lossy().into_owned()));
            env_vars.push(("LOCALAPPDATA".to_string(), appdata_local.to_string_lossy().into_owned()));
        }
        let mut extra_args = Vec::new();
        if let Some(ws) = account.workspace_dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(valid_ws) = ensure_profile_dir_exists(ws)? {
                extra_args.push("--add-dir".to_string());
                extra_args.push(valid_ws.to_string_lossy().into_owned());
            }
        }
        Ok((env_vars, extra_args))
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
        let (env_vars, mut extra_args) = self.build_env_and_args(account)?;
        let prompt = sanitized_prompt(&account.prompt_text);
        let mut args = vec![
            "-p".to_string(),
            prompt,
            "--disable-slash-commands".to_string(),
            "--effort".to_string(),
            "low".to_string(),
            "--output-format".to_string(),
            "json".to_string(),
            "--print-timeout".to_string(),
            "20s".to_string(),
        ];
        args.append(&mut extra_args);

        Ok(CliInvocation {
            program: "agy".to_string(),
            args,
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn build_probe_command(
        &self,
        account: &AccountProfile,
        sandbox_dir: &Path,
    ) -> Result<Option<CliInvocation>, String> {
        let (env_vars, _) = self.build_env_and_args(account)?;
        Ok(Some(CliInvocation {
            program: "agy".to_string(),
            args: vec!["usage".to_string(), "--json".to_string()],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        }))
    }

    fn parse_probe_stdout(&self, stdout: &str) -> ProbeOutcome {
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            return ProbeOutcome::Unsupported;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            return ProbeOutcome::UsageJson {
                exhausted: trimmed.to_ascii_lowercase().contains("limit reached"),
                summary: trimmed.chars().take(160).collect(),
            };
        };
        let lower = trimmed.to_ascii_lowercase();
        let exhausted = val
            .get("exhausted")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| lower.contains("\"remaining\":0") || lower.contains("limit_reached"));
        ProbeOutcome::UsageJson {
            exhausted,
            summary: trimmed.chars().take(160).collect(),
        }
    }
}
