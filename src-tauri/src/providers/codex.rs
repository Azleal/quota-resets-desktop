use std::path::Path;

use crate::models::{AccountProfile, ProviderId};

use super::isolation::ensure_profile_dir_exists;
use super::{sanitized_prompt, CliInvocation, ProviderAdapter};

pub struct CodexAdapter;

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
        let mut env_vars = Vec::new();
        if let Some(dir) = ensure_profile_dir_exists(&account.isolation_dir)? {
            env_vars.push(("CODEX_HOME".to_string(), dir.to_string_lossy().into_owned()));
        }

        let prompt = sanitized_prompt(&account.prompt_text);
        Ok(CliInvocation {
            program: "codex".to_string(),
            args: vec![
                "exec".to_string(),
                "--skip-git-repo-check".to_string(),
                "--".to_string(),
                prompt,
            ],
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }
}
