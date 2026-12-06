use std::path::Path;

use crate::models::{AccountProfile, ProviderId};

use super::isolation::ensure_profile_dir_exists;
use super::{sanitized_prompt, CliInvocation, ProviderAdapter};

pub struct ClaudeAdapter;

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
        let mut env_vars = Vec::new();
        if let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? {
            env_vars.push(("CLAUDE_CONFIG_DIR".to_string(), dir.to_string_lossy().into_owned()));
        }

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
}
