use std::path::Path;

use crate::models::{AccountProfile, ProviderId};

use super::{CliInvocation, ProviderAdapter};

pub struct GrokAdapter;

impl ProviderAdapter for GrokAdapter {
    fn provider_id(&self) -> ProviderId {
        ProviderId::Grok
    }

    fn supports_auto_warmup(&self) -> bool {
        false
    }

    fn supports_auth_shell(&self) -> bool {
        false
    }

    fn isolation_env_var(&self) -> Option<&'static str> {
        None
    }

    fn build_warmup_command(
        &self,
        _account: &AccountProfile,
        _sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        Err("xAI Grok uses a fixed weekly reset pool and does not require prompt warmup.".to_string())
    }

    fn build_auth_command(
        &self,
        _account: &AccountProfile,
        _sandbox_dir: &Path,
    ) -> Result<CliInvocation, String> {
        Err("xAI Grok does not require a local CLI login session.".to_string())
    }
}
