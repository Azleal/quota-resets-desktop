use std::path::Path;

use serde_json::Value;

use crate::models::{AccountProfile, ProviderId, TokenUsage};

use super::agy_parser::parse_agy_usage_screen;
use super::isolation::ensure_profile_dir_exists;
use super::{
    parse_json_lines_tail, sanitized_prompt, CliInvocation, ProbeOutcome, ProbeSpec,
    ProbeTransport, ProviderAdapter,
};

pub struct AgyAdapter;

pub fn is_safe_model_id(raw: &str) -> bool {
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
        let xdg_state = dir.join(".local").join("state");
        let gemini_dir = dir.join(".gemini");
        let app_data_dir = gemini_dir.join("antigravity-cli");
        let appdata_roaming = dir.join("AppData").join("Roaming");
        let appdata_local = dir.join("AppData").join("Local");
        for sub in [
            &xdg_config,
            &xdg_data,
            &xdg_cache,
            &xdg_state,
            &gemini_dir,
            &app_data_dir,
            &appdata_roaming,
            &appdata_local,
        ] {
            std::fs::create_dir_all(sub)
                .map_err(|e| format!("create isolated agy dir '{}': {e}", sub.display()))?;
        }
        ensure_agy_profile_initialized(&app_data_dir, sandbox_dir)?;
        Ok(vec![
            ("HOME".to_string(), dir_str.clone()),
            ("USERPROFILE".to_string(), dir_str),
            ("XDG_CONFIG_HOME".to_string(), xdg_config.to_string_lossy().into_owned()),
            ("XDG_DATA_HOME".to_string(), xdg_data.to_string_lossy().into_owned()),
            ("XDG_CACHE_HOME".to_string(), xdg_cache.to_string_lossy().into_owned()),
            ("XDG_STATE_HOME".to_string(), xdg_state.to_string_lossy().into_owned()),
            ("ANTIGRAVITY_GEMINI_DIR".to_string(), gemini_dir.to_string_lossy().into_owned()),
            ("ANTIGRAVITY_APP_DATA_DIR".to_string(), app_data_dir.to_string_lossy().into_owned()),
            ("APPDATA".to_string(), appdata_roaming.to_string_lossy().into_owned()),
            ("LOCALAPPDATA".to_string(), appdata_local.to_string_lossy().into_owned()),
            // 强制 AGY 使用文件凭据存储，禁止多个账号共用并覆盖 macOS Keychain 全局条目
            ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(), "1".to_string()),
        ])
    }
}

/// 预初始化独立 AGY 账号目录的本地引导完成标记与沙盒工作区信任，减少重复引导交互。
fn ensure_agy_profile_initialized(app_data_dir: &Path, sandbox_dir: &Path) -> Result<(), String> {
    let cache_dir = app_data_dir.join("cache");
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("create agy cache dir '{}': {e}", cache_dir.display()))?;
    let onboarding_path = cache_dir.join("onboarding.json");
    if !onboarding_path.exists() {
        std::fs::write(
            &onboarding_path,
            "{\"consumerOnboardingComplete\":true,\"enterpriseOnboardingComplete\":false,\"onboardingComplete\":true}\n",
        )
        .map_err(|e| format!("write agy onboarding '{}': {e}", onboarding_path.display()))?;
    }

    let jetski_path = app_data_dir.join("jetski_state.pbtxt");
    if !jetski_path.exists() {
        std::fs::write(
            &jetski_path,
            concat!(
                "post_onboarding: {\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_MANAGER_WELCOME\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_USAGE_MODE\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_AGENT_CONFIGURATION\n",
                "  completed_steps: POST_ONBOARDING_STEP_TYPE_ADD_WORKSPACE\n",
                "}\n",
            ),
        )
        .map_err(|e| format!("write agy jetski state '{}': {e}", jetski_path.display()))?;
    }

    let settings_path = app_data_dir.join("settings.json");
    let ws_str = sandbox_dir.to_string_lossy().into_owned();
    if let Ok(raw) = std::fs::read_to_string(&settings_path) {
        if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
            if let Some(obj) = val.as_object_mut() {
                let mut dirty = false;
                if !obj.contains_key("allowNonWorkspaceAccess") {
                    obj.insert("allowNonWorkspaceAccess".to_string(), Value::Bool(false));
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
                    let next = serde_json::to_string_pretty(&val)
                        .map_err(|e| format!("serialize agy settings: {e}"))?;
                    std::fs::write(&settings_path, format!("{next}\n"))
                        .map_err(|e| format!("write agy settings '{}': {e}", settings_path.display()))?;
                }
            }
        }
    } else {
        let initial = serde_json::json!({
            "allowNonWorkspaceAccess": false,
            "model": "Gemini 4 Hydrogen (Low)",
            "trustedWorkspaces": [ws_str],
        });
        let next = serde_json::to_string_pretty(&initial)
            .map_err(|e| format!("serialize initial agy settings: {e}"))?;
        std::fs::write(&settings_path, format!("{next}\n"))
            .map_err(|e| format!("write initial agy settings '{}': {e}", settings_path.display()))?;
    }
    Ok(())
}

pub fn infer_warmup_model_for_group(group_name: &str) -> Option<String> {
    let lower = group_name.to_ascii_lowercase();
    if lower.contains("claude") || lower.contains("gpt") || lower.contains("3p") {
        Some("claude-sonnet-5-5-low".to_string())
    } else if lower.contains("gemini") {
        Some("gemini-4-hydrogen-low".to_string())
    } else {
        None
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
        let args = vec![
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

        Ok(CliInvocation {
            program: "agy".to_string(),
            args,
            env_vars,
            cwd: sandbox_dir.to_path_buf(),
        })
    }

    fn resolve_target_group_slug(
        &self,
        account: &AccountProfile,
        model: Option<&str>,
    ) -> Option<String> {
        let resolved = model
            .map(str::trim)
            .filter(|m| is_safe_model_id(m))
            .unwrap_or("gemini-4-hydrogen-low");
        if let Some(matched) = account.quota_groups.iter().find(|g| {
            g.warmup_model.as_deref() == Some(resolved)
                || infer_warmup_model_for_group(&g.group_name).as_deref() == Some(resolved)
        }) {
            return Some(crate::scheduler::slugify_group(&matched.group_name));
        }
        let lower = resolved.to_ascii_lowercase();
        if lower.contains("claude") || lower.contains("gpt") {
            Some("claude-and-gpt-models".to_string())
        } else if lower.contains("gemini") {
            Some("gemini-models".to_string())
        } else {
            None
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{StrategyTemplate, TriggerMode};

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
            trigger_mode: TriggerMode::Auto,
            template: StrategyTemplate::AlwaysRolling,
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
        assert_eq!(infer_warmup_model_for_group("Experimental Audio").as_deref(), None);
    }
}
